use std::{path::Path, process::Command};

#[allow(clippy::unwrap_used)]
fn run(dir: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_merge_keeps_old_bytes_and_leaves_target_current() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old_path = root.join("banner (v2).txt");
    let new_path = root.join("banner.txt");
    std::fs::write(&old_path, b"old exact bytes").unwrap();
    std::fs::write(&new_path, b"target current bytes").unwrap();
    let old = run(root, &["attachment", "add", old_path.to_str().unwrap()]);
    let new = run(root, &["attachment", "add", new_path.to_str().unwrap()]);
    let old_id = old["id"].as_str().unwrap();
    let new_id = new["id"].as_str().unwrap();
    run(root, &["attachment", "tag", old_id, "earlier-review"]);
    run(root, &["attachment", "tag", new_id, "submitted"]);
    let old_uri = run(root, &["attachment", "uri", old_id]);
    let new_uri = run(root, &["attachment", "uri", new_id]);

    let existing = run(
        root,
        &["attachment", "keep", new_id, "--label", "Already pinned"],
    );
    let existing_revision = existing["id"].as_str().unwrap();
    let existing_pin = run(
        root,
        &["attachment", "uri", new_id, "--version", existing_revision],
    );
    let command = [
        "attachment",
        "merge",
        old_id,
        "--into",
        new_id,
        "--request-id",
        existing_revision,
    ];
    let merge = run(root, &command);
    assert_eq!(run(root, &command), merge);
    let revision = merge["revision_id"].as_str().unwrap();
    let history = run(root, &["attachment", "history", new_id]);
    let kept = history
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == revision)
        .unwrap();
    assert_eq!(kept["merged_source"]["id"], old_id);
    assert_eq!(
        kept["merged_source"]["tags"],
        serde_json::json!(["earlier-review"])
    );
    assert_eq!(kept["merged_source"]["uploaded_at"], old["added_at"]);
    assert_ne!(revision, existing_revision);
    let kept_uri = run(root, &["attachment", "uri", new_id, "--version", revision]);
    for (uri, name, bytes) in [
        (
            &existing_pin,
            "existing-export.txt",
            b"target current bytes".as_slice(),
        ),
        (&old_uri, "old-export.txt", b"old exact bytes".as_slice()),
        (
            &new_uri,
            "new-export.txt",
            b"target current bytes".as_slice(),
        ),
        (&kept_uri, "kept-export.txt", b"old exact bytes".as_slice()),
    ] {
        let export = root.join(name);
        run(
            root,
            &[
                "attachment",
                "export",
                uri.as_str().unwrap(),
                export.to_str().unwrap(),
            ],
        );
        assert_eq!(std::fs::read(export).unwrap(), bytes);
    }
}

#[test]
fn update_and_history_keep_the_file_uri_and_export_the_current_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("review.txt");
    std::fs::write(&source, b"first").unwrap();
    let file = run(root, &["attachment", "add", source.to_str().unwrap()]);
    let id = file["id"].as_str().unwrap();
    let uri = run(root, &["attachment", "uri", id]);
    std::fs::write(&source, b"second").unwrap();
    let update = run(
        root,
        &[
            "attachment",
            "update",
            id,
            "--file",
            source.to_str().unwrap(),
            "--agent",
            "codex",
        ],
    );
    assert_eq!(update["changed"], true);
    assert_eq!(run(root, &["attachment", "uri", id]), uri);
    let history = run(root, &["attachment", "history", id]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["author"], "codex");
    assert_eq!(
        run(root, &["attachment", "usage", id])["retained_revision_bytes"],
        5
    );
    assert_eq!(
        run(root, &["attachment", "cleanup-review", id])["usage"]["retained_revision_bytes"],
        5
    );
    let search = run(root, &["attachment", "search", "review.txt"]);
    assert_eq!(search[0]["attachment"]["id"], id);
    assert_eq!(search[0]["usage"]["retained_revision_bytes"], 5);
    let dest = root.join("exported.txt");
    run(root, &["attachment", "export", id, dest.to_str().unwrap()]);
    assert_eq!(std::fs::read(dest).unwrap(), b"second");
}

#[test]
fn cli_history_reclaims_overdue_bytes_and_keeps_the_timeline() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes("initial", "review.txt", b"old", |_, _| true)
        .unwrap();
    let previous = workspace.attachment_open_path(&file.id).unwrap();
    let kept = workspace
        .keep_attachment_version(&file.id, None, "Keep old", None, None)
        .unwrap();
    let kept_path = workspace
        .attachment_revision_path(&file.id, &kept.id)
        .unwrap();
    let source = root.join("replacement.txt");
    std::fs::write(&source, b"current").unwrap();
    let replacement_time = chrono::Utc::now() - chrono::Duration::days(31);
    workspace
        .update_attachment_content_at(&file.id, &source, None, replacement_time)
        .unwrap();
    let current = workspace.attachment_open_path(&file.id).unwrap();
    let other = workspace
        .import_attachment_bytes("other", "other.txt", b"another old file", |_, _| true)
        .unwrap();
    let other_previous = workspace.attachment_open_path(&other.id).unwrap();
    workspace
        .update_attachment_content_at(&other.id, &source, None, replacement_time)
        .unwrap();
    drop(workspace);
    assert!(previous.is_file());

    let history = run(root, &["attachment", "history", &file.id]);
    let old = history
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == file.id)
        .unwrap();
    assert!(old["expired_at"].is_string());
    assert!(!previous.exists());
    assert_eq!(std::fs::read(current).unwrap(), b"current");
    assert_eq!(std::fs::read(kept_path).unwrap(), b"old");
    assert_eq!(
        run(root, &["attachment", "usage", &file.id])["retained_revision_bytes"],
        3
    );
    assert!(other_previous.is_file());
    run(root, &["attachment", "cleanup-review"]);
    assert!(!other_previous.exists());
}

#[test]
fn update_with_identical_bytes_still_keeps_an_explicit_named_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let original = root.join("original.txt");
    let replacement = root.join("same.txt");
    std::fs::write(&original, b"published contents").unwrap();
    std::fs::write(&replacement, b"published contents").unwrap();
    let file = run(root, &["attachment", "add", original.to_str().unwrap()]);
    let id = file["id"].as_str().unwrap();

    let update = run(
        root,
        &[
            "attachment",
            "update",
            id,
            "--file",
            replacement.to_str().unwrap(),
            "--keep",
            "Published",
        ],
    );
    assert_eq!(update["changed"], false);
    let history = run(root, &["attachment", "history", id]);
    let history = history.as_array().unwrap();
    assert_eq!(history.len(), 2);
    let current = history
        .iter()
        .find(|entry| entry["current"] == true)
        .unwrap();
    assert_eq!(current["id"], id);
    assert_eq!(current["filename"], "original.txt");
    let kept = history
        .iter()
        .find(|entry| entry["label"] == "Published")
        .unwrap();
    assert_eq!(kept["current"], false);
    assert_eq!(kept["filename"], "original.txt");
    let uri = run(
        root,
        &[
            "attachment",
            "uri",
            id,
            "--version",
            kept["id"].as_str().unwrap(),
        ],
    );
    let exact = root.join("pinned.txt");
    run(
        root,
        &[
            "attachment",
            "export",
            uri.as_str().unwrap(),
            exact.to_str().unwrap(),
        ],
    );
    assert_eq!(std::fs::read(exact).unwrap(), b"published contents");
}

#[test]
fn cli_keeps_pins_and_restores_a_file_with_its_later_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("review.txt");
    let source_arg = source.to_str().unwrap();
    std::fs::write(&source, b"original").unwrap();
    let file = run(root, &["attachment", "add", source_arg]);
    let id = file["id"].as_str().unwrap();
    run(root, &["attachment", "tag", id, "review"]);

    std::fs::write(&source, b"publish these bytes").unwrap();
    run(
        root,
        &[
            "attachment",
            "update",
            id,
            "--file",
            source_arg,
            "--keep",
            "Approved",
        ],
    );
    let history = run(root, &["attachment", "history", id]);
    assert_eq!(history[0]["label"], "Approved");
    let kept_id = history[0]["id"].as_str().unwrap();
    let link = run(root, &["attachment", "uri", id, "--version", kept_id]);
    let saved_initial = run(
        root,
        &[
            "attachment",
            "keep",
            id,
            "--revision",
            history[1]["id"].as_str().unwrap(),
            "--label",
            "Starting point",
        ],
    );
    assert_eq!(saved_initial["label"], "Starting point");

    std::fs::write(&source, b"later draft").unwrap();
    run(root, &["attachment", "update", id, "--file", source_arg]);
    let exact = root.join("pinned.txt");
    run(
        root,
        &[
            "attachment",
            "export",
            link.as_str().unwrap(),
            exact.to_str().unwrap(),
        ],
    );
    assert_eq!(std::fs::read(exact).unwrap(), b"publish these bytes");
    run(root, &["attachment", "restore", id, "--revision", kept_id]);
    let after = run(root, &["attachment", "history", id]);
    assert_eq!(after.as_array().unwrap().len(), 5);
    assert_ne!(after[0]["id"], kept_id);
    assert_eq!(
        run(root, &["attachment", "tags", id]),
        serde_json::json!(["review"])
    );
    let current = root.join("current.txt");
    run(
        root,
        &["attachment", "export", id, current.to_str().unwrap()],
    );
    assert_eq!(std::fs::read(current).unwrap(), b"publish these bytes");
}

#[test]
fn cli_tags_the_attachment_identity_and_repeating_an_edit_is_safe() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("review.txt");
    std::fs::write(&source, b"review").unwrap();
    let file = run(root, &["attachment", "add", source.to_str().unwrap()]);
    let id = file["id"].as_str().unwrap();
    let ticket = run(root, &["create", "Review"]);
    let reference = ticket["reference"].as_str().unwrap();

    assert_eq!(
        run(root, &["attachment", "tags", id]),
        serde_json::json!([])
    );
    for _ in 0..2 {
        assert_eq!(
            run(root, &["attachment", "tag", id, " REVIEW "]),
            serde_json::json!({"ok": true})
        );
    }
    run(root, &["attachment", "link", id, reference]);
    run(root, &["attachment", "detach", id, reference]);
    assert_eq!(
        run(root, &["attachment", "tags", id]),
        serde_json::json!(["review"])
    );
    for _ in 0..2 {
        run(root, &["attachment", "tag", id, " Review ", "--remove"]);
    }
    assert_eq!(
        run(root, &["attachment", "tags", id]),
        serde_json::json!([])
    );
}

#[test]
fn cli_removes_only_unused_remote_records_and_returns_remaining_drive_guidance() {
    struct Selected;
    impl ticketd_core::drive::AttachmentProvider for Selected {
        fn metadata(
            &self,
            id: &str,
            _: Option<&str>,
        ) -> Result<ticketd_core::drive::DriveMetadata, ticketd_core::drive::DriveError> {
            Ok(ticketd_core::drive::DriveMetadata {
                id: id.into(),
                name: "Runbook".into(),
                mime_type: "application/vnd.google-apps.document".into(),
                size_bytes: None,
                web_url: format!("https://docs.google.com/document/d/{id}/edit"),
                resource_key: None,
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut workspace =
        ticketd_core::Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .reference_drive_file(
            "81aa7bfb-05c3-4934-a4e7-5c84e2cb83ec",
            "plan",
            None,
            &Selected,
        )
        .unwrap();
    let ticket = run(dir.path(), &["create", "Retain plan"]);
    let reference = ticket["reference"].as_str().unwrap();
    run(dir.path(), &["attachment", "link", &file.id, reference]);
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args(["attachment", "remove-from-ticketd", &file.id])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Protected"));
    run(dir.path(), &["attachment", "detach", &file.id, reference]);
    let args = [
        "attachment",
        "remove-from-ticketd",
        &file.id,
        "--request-id",
        "remove-plan",
    ];
    let result = run(dir.path(), &args);
    assert_eq!(
        result["open_url"],
        "https://docs.google.com/document/d/plan/edit"
    );
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("remains in Drive")
    );
    assert_eq!(run(dir.path(), &args), result);
    assert_eq!(
        run(dir.path(), &["attachment", "list"]),
        serde_json::json!([])
    );
}

#[test]
fn cli_upload_destination_persists_and_local_retries_keep_their_original_choice() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        run(dir.path(), &["attachment", "destination"])["kind"],
        "local"
    );
    let source = dir.path().join("trace.txt");
    std::fs::write(&source, b"original").unwrap();
    let file = run(
        dir.path(),
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--request-id",
            "original",
        ],
    );
    let invalid = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args([
            "attachment",
            "destination",
            "--drive",
            "--connection",
            "invalid",
            "--folder",
            "folder",
        ])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert_eq!(
        run(dir.path(), &["attachment", "destination"])["kind"],
        "local"
    );
    std::fs::remove_file(&source).unwrap();
    assert_eq!(
        run(
            dir.path(),
            &[
                "attachment",
                "add",
                source.to_str().unwrap(),
                "--request-id",
                "original"
            ]
        ),
        file
    );
    assert_eq!(
        run(dir.path(), &["attachment", "destination", "--local"])["kind"],
        "local"
    );
}

#[test]
fn cli_drive_default_never_falls_back_and_earlier_local_receipts_stay_local() {
    use ticketd_core::{Workspace, drive::*};
    struct WritableFolder;
    impl DriveUploadProvider for WritableFolder {
        fn folder(&self, id: &str, _: Option<&str>) -> Result<DriveFolder, DriveError> {
            Ok(DriveFolder {
                id: id.into(),
                name: "Team files".into(),
                can_add_children: true,
            })
        }
        fn reserve_file_id(&self) -> Result<String, DriveError> {
            Err(DriveError::new(
                DriveErrorKind::Unsupported,
                "fixture cannot upload",
            ))
        }
        fn uploaded_file(&self, _: &str) -> Result<Option<DriveUploadedFile>, DriveError> {
            Err(DriveError::new(
                DriveErrorKind::Unsupported,
                "fixture cannot read",
            ))
        }
        fn upload_blob(
            &self,
            _: &DriveUploadOperation,
            _: &mut dyn std::io::Read,
            _: &mut dyn FnMut(u64, u64) -> bool,
        ) -> Result<(), DriveError> {
            Err(DriveError::new(
                DriveErrorKind::Unsupported,
                "fixture cannot upload",
            ))
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let source = dir.path().join("trace.txt");
    std::fs::write(&source, b"original").unwrap();
    let original = run(
        dir.path(),
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--request-id",
            "earlier-local",
        ],
    );
    let mut workspace = Workspace::open(&path).unwrap();
    let destination = DriveUploadDestination {
        connection_id: uuid::Uuid::new_v4().to_string(),
        folder_id: "folder".into(),
        resource_key: None,
    };
    workspace
        .set_drive_upload_destination(&destination, &WritableFolder)
        .unwrap();
    assert_eq!(
        run(dir.path(), &["attachment", "destination"])["folder_name"],
        "Team files"
    );
    std::fs::remove_file(&source).unwrap();
    assert_eq!(
        run(
            dir.path(),
            &[
                "attachment",
                "add",
                source.to_str().unwrap(),
                "--request-id",
                "earlier-local"
            ]
        ),
        original
    );
    std::fs::write(&source, b"original").unwrap();
    let failed = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env("TICKETD_TEST_WORKSPACE", &path)
        .env_remove("TICKETD_GOOGLE_OAUTH_CLIENT_FILE")
        .args([
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--request-id",
            "drive-failed",
        ])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("--request-id drive-failed"));
    assert_eq!(
        run(dir.path(), &["attachment", "list"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        run(dir.path(), &["attachment", "destination"])["kind"],
        "google_drive"
    );
    run(dir.path(), &["attachment", "destination", "--local"]);
    assert!(matches!(
        workspace
            .begin_attachment_upload("drive-failed", None)
            .unwrap(),
        ticketd_core::AttachmentUploadDestination::GoogleDrive { .. }
    ));
    let local = run(
        dir.path(),
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--local",
            "--request-id",
            "explicit-local",
        ],
    );
    assert_eq!(local["kind"], "local_snapshot");
}

#[test]
fn cli_reviews_quarantines_restores_and_replays_without_a_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("trace.txt");
    std::fs::write(&source, b"CLI recovery").unwrap();
    let file = run(dir.path(), &["attachment", "add", source.to_str().unwrap()]);
    let id = file["id"].as_str().unwrap();
    let review = run(dir.path(), &["attachment", "cleanup-review", id]);
    assert_eq!(review["eligible"], true);
    let quarantined = run(
        dir.path(),
        &["attachment", "quarantine", id, "--request-id", "cleanup"],
    );
    assert_eq!(quarantined["quarantined"], true);
    let results = run(
        dir.path(),
        &["attachment", "search", "", "--state", "quarantined"],
    );
    assert_eq!(results[0]["attachment"]["id"], id);
    let restored = run(
        dir.path(),
        &["attachment", "restore", id, "--request-id", "restore"],
    );
    assert_eq!(restored["quarantined"], false);
    // Lost-response replay returns its original outcome without moving bytes again.
    assert_eq!(
        run(
            dir.path(),
            &["attachment", "quarantine", id, "--request-id", "cleanup"]
        ),
        quarantined
    );
    assert_eq!(
        run(dir.path(), &["attachment", "inspect", id])["quarantined"],
        false
    );
    let output = dir.path().join("out.txt");
    run(
        dir.path(),
        &["attachment", "export", id, output.to_str().unwrap()],
    );
    assert_eq!(std::fs::read(output).unwrap(), b"CLI recovery");
}

#[test]
fn cli_permanent_purge_requires_confirmation_and_reports_unavailable_identity() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("trace.txt");
    std::fs::write(&source, b"explicit CLI purge").unwrap();
    let file = run(
        dir.path(),
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--request-id",
            "upload",
        ],
    );
    let id = file["id"].as_str().unwrap();
    run(dir.path(), &["attachment", "quarantine", id]);
    let unconfirmed = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args(["attachment", "purge", id])
        .output()
        .unwrap();
    assert!(!unconfirmed.status.success());
    assert!(String::from_utf8_lossy(&unconfirmed.stderr).contains("--confirm"));
    assert_eq!(
        run(dir.path(), &["attachment", "inspect", id])["purge_state"],
        "retained"
    );
    assert_eq!(
        run(dir.path(), &["attachment", "purge", id, "--confirm"])["purge_state"],
        "purged"
    );
    assert_eq!(
        run(dir.path(), &["attachment", "purge", id, "--confirm"])["purge_state"],
        "purged"
    );
    assert_eq!(
        run(
            dir.path(),
            &[
                "attachment",
                "add",
                source.to_str().unwrap(),
                "--request-id",
                "upload"
            ]
        )["purge_state"],
        "purged"
    );
    let restore = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args(["attachment", "restore", id])
        .output()
        .unwrap();
    assert!(!restore.status.success());
    let error = String::from_utf8_lossy(&restore.stderr);
    assert!(
        error.contains("purged") && error.contains("backup"),
        "{error}"
    );
}

#[test]
fn portable_markdown_exports_ticket_document_and_selected_input_without_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("trace.log");
    std::fs::write(&source, b"portable evidence").unwrap();
    let ticket = run(dir.path(), &["create", "Share evidence"]);
    let file = run(
        dir.path(),
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--ticket",
            ticket["reference"].as_str().unwrap(),
        ],
    );
    let result = run(
        dir.path(),
        &[
            "export-markdown",
            "--ticket",
            "T-KQ1",
            "--output",
            dir.path().to_str().unwrap(),
        ],
    );
    assert_eq!(result["status"], "complete");
    assert_eq!(result["attachments"][0]["attachment_id"], file["id"]);
    let folder = Path::new(result["directory"].as_str().unwrap());
    assert_eq!(
        std::fs::read(folder.join(result["attachments"][0]["path"].as_str().unwrap())).unwrap(),
        b"portable evidence"
    );
    let uri = run(
        dir.path(),
        &["attachment", "uri", file["id"].as_str().unwrap()],
    );
    let markdown = format!("[Selected]({})", uri.as_str().unwrap());
    let document = run(dir.path(), &["document", "create", "--body", &markdown]);
    let result = run(
        dir.path(),
        &[
            "export-markdown",
            "--document",
            document["id"].as_str().unwrap(),
            "--output",
            dir.path().to_str().unwrap(),
        ],
    );
    assert_eq!(result["status"], "complete");
    std::fs::write(&source, "[Missing](ticketd://attachment/foreign/absent)").unwrap();
    let result = run(
        dir.path(),
        &[
            "export-markdown",
            "--markdown-file",
            source.to_str().unwrap(),
            "--output",
            dir.path().to_str().unwrap(),
        ],
    );
    assert_eq!(result["status"], "partial");
    assert!(result["attachments"][0]["omission"].is_string());
}

#[test]
fn cli_searches_usage_and_renames_without_changing_inline_labels_or_reuploading() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.txt");
    std::fs::write(&path, b"stored bytes").unwrap();
    let file = run(dir.path(), &["attachment", "add", path.to_str().unwrap()]);
    let id = file["id"].as_str().unwrap();
    let renamed = run(
        dir.path(),
        &[
            "attachment",
            "rename",
            id,
            "Readable name",
            "--request-id",
            "rename-cli",
        ],
    );
    assert_eq!(renamed["original_filename"], "original.txt");
    assert_eq!(renamed["id"], id);
    let search = [
        "attachment",
        "search",
        "readable",
        "--state",
        "unused",
        "--limit",
        "1",
    ];
    let results = run(dir.path(), &search);
    assert_eq!(results[0]["attachment"], renamed);
    assert_eq!(results[0]["usage"]["protections"], serde_json::json!([]));
    assert_eq!(
        results[0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["attachment", "usage", "related", "missing"]
    );
    {
        let mut workspace =
            ticketd_core::Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let workspace_id = workspace.attachment_workspace_id().unwrap();
        workspace.record_attachment_open(&workspace_id, id).unwrap();
    }
    assert_eq!(run(dir.path(), &search), results);
    assert_eq!(
        run(
            dir.path(),
            &["attachment", "search", "readable", "--offset", "1"]
        ),
        serde_json::json!([])
    );
    let ticket = run(dir.path(), &["create", "Reuse"]);
    let reference = ticket["reference"].as_str().unwrap();
    run(dir.path(), &["attachment", "link", id, reference]);
    assert_eq!(
        run(
            dir.path(),
            &["attachment", "search", "original", "--state", "in-use"]
        )[0]["usage"]["protections"][0]["kind"],
        "ticket_attachment"
    );
    assert_eq!(
        run(
            dir.path(),
            &["attachment", "list", "--ticket", reference, "--limit", "0"]
        ),
        serde_json::json!([])
    );
}

#[test]
fn cli_explains_and_changes_the_shared_workspace_upload_limit() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        run(dir.path(), &["attachment", "limit"])["limit_bytes"],
        104857600
    );
    assert_eq!(
        run(dir.path(), &["attachment", "limit", "--bytes", "4"])["limit_bytes"],
        4
    );
    let source = dir.path().join("large.bin");
    std::fs::write(&source, b"12345").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args(["attachment", "add", source.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("4 bytes"), "{error}");
    assert!(error.contains("attachment limit --bytes"), "{error}");
    assert!(error.contains("choose a smaller file"), "{error}");
    assert!(!error.contains("Settings"), "{error}");
    assert_eq!(
        run(dir.path(), &["attachment", "list"]),
        serde_json::json!([])
    );
}

#[test]
fn cli_exposes_upload_recovery_without_desktop_or_credentials() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        run(dir.path(), &["attachment", "drive-uploads"]),
        serde_json::json!([])
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args(["attachment", "drive-upload-status", "unknown"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("operation not found"));
    let help = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["attachment", "drive-upload", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("--folder"));
    assert!(text.contains("--request-id"));
}

#[test]
fn cli_replays_a_completed_drive_upload_with_the_source_and_desktop_absent() {
    use ticketd_core::drive::*;
    struct Provider(std::sync::Mutex<Option<DriveUploadedFile>>);
    #[allow(clippy::unwrap_used)] // Deterministic external provider fixture.
    impl DriveUploadProvider for Provider {
        fn folder(&self, id: &str, _: Option<&str>) -> Result<DriveFolder, DriveError> {
            Ok(DriveFolder {
                id: id.into(),
                name: "Uploads".into(),
                can_add_children: true,
            })
        }
        fn reserve_file_id(&self) -> Result<String, DriveError> {
            Ok("blob-id".into())
        }
        fn uploaded_file(&self, _: &str) -> Result<Option<DriveUploadedFile>, DriveError> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn upload_blob(
            &self,
            operation: &DriveUploadOperation,
            _: &mut dyn std::io::Read,
            _: &mut dyn FnMut(u64, u64) -> bool,
        ) -> Result<(), DriveError> {
            *self.0.lock().unwrap() = Some(DriveUploadedFile {
                metadata: DriveMetadata {
                    id: "blob-id".into(),
                    name: "trace.log".into(),
                    mime_type: "application/octet-stream".into(),
                    size_bytes: Some(14),
                    web_url: "https://drive.google.com/file/d/blob-id/view".into(),
                    resource_key: None,
                },
                sha256_checksum: Some(
                    "52c3935626c104b2cbc9031291a1c4d56614c38f52072a361d658a58a9c48698".into(),
                ),
                version: Some("7".into()),
                operation_id: Some(operation.attachment_id.clone()),
                parent_ids: vec!["folder".into()],
            });
            Ok(())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = ticketd_core::Workspace::open(&path).unwrap();
    let destination = DriveUploadDestination {
        connection_id: "81aa7bfb-05c3-4934-a4e7-5c84e2cb83ec".into(),
        folder_id: "folder".into(),
        resource_key: None,
    };
    let file = workspace
        .upload_drive_bytes(
            "completed",
            "trace.log",
            b"original bytes",
            &destination,
            &Provider(Default::default()),
            |_, _| true,
        )
        .unwrap();
    drop(workspace);
    assert_eq!(
        run(
            dir.path(),
            &[
                "attachment",
                "drive-upload",
                dir.path().join("trace.log").to_str().unwrap(),
                "--connection",
                &destination.connection_id,
                "--folder",
                "folder",
                "--request-id",
                "completed"
            ]
        ),
        serde_json::to_value(&file).unwrap()
    );
    assert_eq!(
        run(
            dir.path(),
            &["attachment", "drive-upload-status", "completed", "--check"]
        )["state"],
        "completed"
    );
    assert_eq!(
        run(dir.path(), &["attachment", "drive-uploads"])[0]["attachment_id"],
        file.id
    );
    let status = run(dir.path(), &["attachment", "drive-copy-status", &file.id]);
    assert_eq!(status["status"], "unavailable");
    assert_eq!(status["last_known"]["name"], "trace.log");
    assert!(status["message"].as_str().unwrap().contains("secure store"));
    let replacement = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env("TICKETD_TEST_WORKSPACE", &path)
        .args([
            "attachment",
            "update",
            &file.id,
            "--file",
            "missing-replacement.log",
        ])
        .output()
        .unwrap();
    assert!(!replacement.status.success());
    assert!(
        String::from_utf8_lossy(&replacement.stderr)
            .contains("Content is read-only in ticketd. Open it in Drive to edit.")
    );
    let ticket = run(dir.path(), &["create", "Export unavailable copy"]);
    run(
        dir.path(),
        &[
            "attachment",
            "link",
            &file.id,
            ticket["reference"].as_str().unwrap(),
        ],
    );
    let exported = run(
        dir.path(),
        &[
            "export-markdown",
            "--ticket",
            ticket["reference"].as_str().unwrap(),
            "--output",
            dir.path().to_str().unwrap(),
        ],
    );
    assert_eq!(exported["status"], "partial");
    assert_eq!(exported["attachments"][0]["kind"], "uploaded_copy");
    assert_eq!(exported["attachments"][0]["copy_status"], "unavailable");
    assert!(exported["attachments"][0]["path"].is_null());
}

#[test]
fn independent_cli_processes_add_inspect_reuse_export_and_detach_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let ticket = run(dir.path(), &["create", "Investigate"]);
    let reference = ticket["reference"].as_str().unwrap();
    let source = dir.path().join("trace.bin");
    std::fs::write(&source, [0, 255, 10, 13]).unwrap();
    let file = run(
        dir.path(),
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--ticket",
            reference,
            "--request-id",
            "cli-upload",
        ],
    );
    let id = file["id"].as_str().unwrap();
    std::fs::remove_file(&source).unwrap();
    assert_eq!(run(dir.path(), &["attachment", "inspect", id]), file);
    assert_eq!(
        run(
            dir.path(),
            &[
                "attachment",
                "add",
                source.to_str().unwrap(),
                "--ticket",
                reference,
                "--request-id",
                "cli-upload"
            ]
        ),
        file
    );
    assert_eq!(
        run(dir.path(), &["attachment", "list", "--ticket", reference]),
        serde_json::json!([file.clone()])
    );
    run(dir.path(), &["attachment", "detach", id, reference]);
    assert_eq!(
        run(dir.path(), &["attachment", "list", "--ticket", reference]),
        serde_json::json!([])
    );
    run(dir.path(), &["attachment", "link", id, reference]);
    let output = dir.path().join("output.bin");
    run(
        dir.path(),
        &["attachment", "export", id, output.to_str().unwrap()],
    );
    assert_eq!(std::fs::read(output).unwrap(), [0, 255, 10, 13]);
    assert_eq!(
        run(dir.path(), &["attachment", "list"]),
        serde_json::json!([file])
    );
}

#[test]
fn cli_authored_markdown_tracks_workspace_scoped_inline_references() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("trace.txt");
    std::fs::write(&source, b"trace").unwrap();
    let file = run(dir.path(), &["attachment", "add", source.to_str().unwrap()]);
    let id = file["id"].as_str().unwrap();
    let uri = run(dir.path(), &["attachment", "uri", id]);
    let uri = uri.as_str().unwrap();
    assert!(uri.starts_with("ticketd://attachment/"));
    assert!(!uri.contains("trace.txt"));
    let body = format!("Keep [My authored label]({uri}) here.");
    let document = run(dir.path(), &["document", "create", "--body", &body]);
    let document_id = document["id"].as_str().unwrap();
    let workspace = ticketd_core::Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(workspace.show_document(document_id).unwrap().body, body);
    assert_eq!(
        workspace.embedded_attachments(document_id).unwrap()[0].id,
        id
    );
}

#[test]
fn independent_cli_reuses_authorized_drive_identity_without_desktop_or_snapshot_bytes() {
    use ticketd_core::drive::{AttachmentProvider, DriveError, DriveMetadata};
    struct Provider;
    impl AttachmentProvider for Provider {
        fn metadata(&self, id: &str, _: Option<&str>) -> Result<DriveMetadata, DriveError> {
            Ok(DriveMetadata {
                id: id.into(),
                name: "Current sheet".into(),
                mime_type: "application/vnd.google-apps.spreadsheet".into(),
                size_bytes: None,
                web_url: format!("https://docs.google.com/spreadsheets/d/{id}/edit"),
                resource_key: None,
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut workspace =
        ticketd_core::Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let connection = "a6172e56-e552-4002-af87-ac647ea703d9";
    let file = workspace
        .reference_drive_file(connection, "sheet-123", None, &Provider)
        .unwrap();
    let local = workspace
        .import_attachment_bytes("local", "trace.log", b"retained bytes", |_, _| true)
        .unwrap();
    drop(workspace);
    let ticket = run(dir.path(), &["create", "Reuse current content"]);
    let reference = ticket["reference"].as_str().unwrap();
    run(dir.path(), &["attachment", "link", &file.id, reference]);
    run(dir.path(), &["attachment", "link", &local.id, reference]);
    assert_eq!(
        run(dir.path(), &["attachment", "drive-info", &file.id])["metadata"]["mime_type"],
        "application/vnd.google-apps.spreadsheet"
    );
    let status = run(dir.path(), &["attachment", "drive-status", &file.id]);
    assert_eq!(status["reference"]["metadata"]["id"], "sheet-123");
    assert_eq!(status["failure"]["kind"], "reauthorize");
    let failure = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args(["attachment", "drive-resolve", &file.id])
        .output()
        .unwrap();
    assert!(!failure.status.success());
    let message = String::from_utf8_lossy(&failure.stderr);
    assert!(message.contains("reauthorize"));
    assert!(message.contains(&format!("drive-authorize {}", file.id)));
    assert!(message.contains("https://docs.google.com/spreadsheets/d/sheet-123/edit"));
    let authorize = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .env(
            "TICKETD_GOOGLE_OAUTH_CLIENT_FILE",
            dir.path().join("missing-desktop-client.json"),
        )
        .args(["attachment", "drive-authorize", &file.id])
        .output()
        .unwrap();
    assert!(!authorize.status.success());
    assert!(
        String::from_utf8_lossy(&authorize.stderr).contains("TICKETD_GOOGLE_OAUTH_CLIENT_FILE")
    );
    assert_eq!(
        run(dir.path(), &["attachment", "inspect", &file.id])["kind"],
        "external_reference"
    );
    assert_eq!(
        run(dir.path(), &["attachment", "list", "--ticket", reference])
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == file.id)
            .unwrap()["id"],
        file.id,
    );
    assert!(
        run(dir.path(), &["attachment", "uri", &file.id])
            .as_str()
            .unwrap()
            .starts_with("ticketd://attachment/")
    );
    let exported = run(
        dir.path(),
        &[
            "export-markdown",
            "--ticket",
            reference,
            "--output",
            dir.path().to_str().unwrap(),
        ],
    );
    assert_eq!(exported["status"], "complete");
    let external = exported["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["attachment_id"] == file.id)
        .unwrap();
    assert_eq!(external["kind"], "external_reference");
    assert_eq!(
        external["external_url"],
        "https://docs.google.com/spreadsheets/d/sheet-123/edit"
    );
    assert!(external["path"].is_null());
    let backup = dir.path().join("backup.sqlite3");
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env(
            "TICKETD_TEST_WORKSPACE",
            dir.path().join("workspace.sqlite3"),
        )
        .args(["backup", backup.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let inspection = run(dir.path(), &["inspect-backup", backup.to_str().unwrap()]);
    assert_eq!(inspection["check"]["status"], "valid");
    assert_eq!(inspection["attachment_content"]["local_snapshots"], 1);
    assert_eq!(inspection["attachment_content"]["remote_references"], 1);
    assert_eq!(
        inspection["attachment_content"]["remote_bytes_included"],
        false
    );
    assert_eq!(
        inspection["attachment_content"]["remote_access_verified"],
        false
    );
    run(dir.path(), &["attachment", "detach", &file.id, reference]);
    assert_eq!(
        run(dir.path(), &["attachment", "inspect", &file.id])["id"],
        file.id
    );
}

#[test]
fn cli_reports_protected_unpublished_drafts_without_a_desktop_process() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("draft.txt");
    std::fs::write(&source, b"unpublished").unwrap();
    let file = run(dir.path(), &["attachment", "add", source.to_str().unwrap()]);
    let id = file["id"].as_str().unwrap();
    let mut workspace =
        ticketd_core::Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let body = format!("[Draft]({})", workspace.attachment_uri(id).unwrap());
    workspace
        .retain_draft(&ticketd_core::DraftRetention {
            owner: "activity:T-KQ1".into(),
            kind: "draft".into(),
            revision: 0,
            payload: Some(serde_json::json!({"brief": body})),
            markdown: vec![body],
        })
        .unwrap();
    drop(workspace);
    let usage = run(dir.path(), &["attachment", "usage", id]);
    assert_eq!(usage["eligible"], false);
    assert_eq!(usage["protections"][0]["owner"], "activity:T-KQ1");
    assert_eq!(usage["protections"][0]["kind"], "draft");
    let recovery = run(dir.path(), &["attachment", "recovery-drafts"]);
    assert_eq!(recovery[0]["owner"], "activity:T-KQ1");
    assert!(
        recovery[0]["payload"]["brief"]
            .as_str()
            .unwrap()
            .contains("ticketd://attachment/")
    );
    let completed = run(
        dir.path(),
        &[
            "attachment",
            "complete-draft-migration",
            "--all-profiles-reviewed",
        ],
    );
    assert_eq!(completed["legacy_drafts_pending"], false);
    // Acknowledgement never releases an actual protected draft.
    assert_eq!(
        run(dir.path(), &["attachment", "usage", id])["eligible"],
        false
    );
    run(
        dir.path(),
        &[
            "attachment",
            "release-recovery",
            "activity:T-KQ1",
            "--revision",
            "1",
            "--discard-recovery",
        ],
    );
    assert_eq!(
        run(dir.path(), &["attachment", "usage", id])["eligible"],
        true
    );
    let exported = dir.path().join("reviewed.txt");
    run(
        dir.path(),
        &["attachment", "export", id, exported.to_str().unwrap()],
    );
    assert_eq!(std::fs::read(exported).unwrap(), b"unpublished");
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_picture_of_an_agents_browser_is_kept_only_by_asking() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = dir.path().join("agent-browsers/job-1/pictures");
    std::fs::create_dir_all(&pictures).unwrap();
    std::fs::write(pictures.join("1.png"), b"picture").unwrap();
    let request = serde_json::json!({ "operation": "import_attachment", "source": "1.png" });
    std::fs::write(dir.path().join("request.json"), request.to_string()).unwrap();
    std::fs::write(dir.path().join("own.png"), b"own").unwrap();
    let ticketd = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .env(
                "TICKETD_TEST_WORKSPACE",
                dir.path().join("workspace.sqlite3"),
            )
            .current_dir(&pictures)
            .args(args)
            .output()
            .unwrap()
    };
    let files = || ticketd(&["attachment", "list"]).stdout;
    let own = ticketd(&["attachment", "add", "../../../own.png"]);
    assert!(own.status.success());
    let own: serde_json::Value = serde_json::from_slice(&own.stdout).unwrap();
    let own = own["id"].as_str().unwrap();
    let before = files();

    let account = uuid::Uuid::new_v4().to_string();
    #[rustfmt::skip]
    let ways: [&[&str]; 7] = [
        &["attachment", "add", "1.png"],
        &["attachment", "add", "1.png", "--local"],
        &["attachment", "update", own, "--file", "1.png"],
        &["attachment", "drive-upload", "1.png", "--connection", &account, "--folder", "folder", "--request-id", "up"],
        &["artifact", "save", "--title", "Check", "--member", "screenshot=1.png"],
        &["artifact", "save", "--title", "Check", "--member", "screenshot=../pictures/1.png"],
        &["write", "../../../request.json"],
    ];
    for way in ways {
        let output = ticketd(way);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{way:?}");
        assert!(said.contains("ticketd browser keep"), "{way:?}: {said}");
    }
    assert_eq!(files(), before);
}
