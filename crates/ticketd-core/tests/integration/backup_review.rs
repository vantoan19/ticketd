use rusqlite::Connection;
use ticketd_core::FORMAT_VERSION;
use ticketd_core::{
    BackupCheck, ChatAttachmentContent, ChatInputChange, ChatLink, ChatLinkKind, DocumentPatch,
    Error, EvidenceInput, EvidenceKind, NewChat, SafetyBackupKind, Workspace, WorkspaceSummary,
};

use crate::support::old_workspace;

// Clippy only exempts #[test] functions from the unwrap lint, not their helpers.
#[allow(clippy::unwrap_used)]
fn populated(path: &std::path::Path) -> Workspace {
    let mut workspace = Workspace::open(path).unwrap();
    let first = workspace.create_ticket("First").unwrap();
    let second = workspace.create_ticket("Second").unwrap();
    workspace.create_ticket("Trashed").unwrap();
    workspace.set_trashed("T-KQ3", true, None).unwrap();
    workspace
        .add_activity(&first.reference, "A note", None)
        .unwrap();
    workspace
        .add_activity(&second.reference, "Another", None)
        .unwrap();
    workspace
        .add_evidence(
            &first.reference,
            EvidenceInput {
                kind: EvidenceKind::Verification,
                name: "Tests".into(),
                value: "passed".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    workspace
        .create_project("App", path.parent().unwrap().to_str().unwrap())
        .unwrap();
    workspace.create_plan("Release").unwrap();
    workspace.create_plan("Cleanup").unwrap();
    workspace
}

#[test]
fn a_valid_backup_is_summarized_beside_the_workspace_without_changing_either() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    workspace.backup(&backup).unwrap();
    workspace.create_ticket("After the backup").unwrap();
    let before = std::fs::read(&backup).unwrap();
    let inspection = workspace.inspect_backup(&backup).unwrap();
    let BackupCheck::Valid {
        format_version,
        summary,
    } = inspection.check
    else {
        panic!("expected a valid backup, got {:?}", inspection.check);
    };
    assert_eq!(i64::from(format_version), FORMAT_VERSION);
    assert_eq!(
        (
            summary.tickets,
            summary.activities,
            summary.evidence,
            summary.projects,
            summary.plans
        ),
        (2, 2, 1, 1, 2)
    );
    assert!(summary.last_change.is_some());
    assert_eq!(inspection.current.tickets, 3);
    assert_eq!(inspection.path, backup.display().to_string());
    assert_eq!(std::fs::read(&backup).unwrap(), before);
    assert_eq!(workspace.list_tickets().unwrap().len(), 3);
}

#[test]
fn document_counts_and_changes_are_visible_in_backup_review() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    workspace
        .create_document(Some("Before"), "Context")
        .unwrap();
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    workspace
        .create_document(Some("After"), "More context")
        .unwrap();
    let inspection = workspace.inspect_backup(&backup).unwrap();
    let BackupCheck::Valid { summary, .. } = inspection.check else {
        panic!("valid backup")
    };
    assert_eq!(summary.documents, 1);
    assert_eq!(inspection.current.documents, 2);
    assert!(summary.last_change.is_some());
    assert_eq!(workspace.workspace_info().unwrap().documents, 2);
}

#[test]
fn attachment_preview_backups_inspect_and_restore_with_their_chat_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let document = workspace
        .create_document(Some("Context"), "Kept body")
        .unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.path().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let change = ChatInputChange::Link(vec![ChatLink {
        kind: ChatLinkKind::Document,
        id: document.id.clone(),
    }]);
    let file = ChatAttachmentContent::from_data_url(
        "snapshot.bin",
        "data:application/octet-stream;base64,AAH/",
        100,
    )
    .unwrap();
    let (queued, _) = workspace
        .save_chat_input_with_change(None, &chat.id, "Queued", &[file], Some(&change))
        .unwrap();
    let held = workspace
        .save_chat_input(None, &chat.id, "Held input")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &held.id, "hold")
        .unwrap();
    let source = dir.path().join("full-backup.sqlite3");
    assert!(workspace.backup(&source).unwrap());

    for version in 101..=103 {
        let backup = dir.path().join(format!("preview-{version}.sqlite3"));
        std::fs::copy(&source, &backup).unwrap();
        let fixture = Connection::open(&backup).unwrap();
        fixture
            .execute_batch(
                "DROP TABLE workspace_migrations;
                 DROP VIEW synced_review_decisions;
                 DROP TABLE today_planning_actions;
                 DROP TABLE today_planning_messages;
                 DROP TABLE today_chat_suggestions;
                 DROP TABLE today_suggestions;
                 DROP TABLE today_planning_turns;
                 DROP TABLE today_planning_chats;
                 DROP TABLE today_planning_settings;
                 DROP TABLE today_write_turns;
                 DROP TABLE today_chat_starts;
                 DROP TABLE today_reminder_order;
                 DROP TABLE today_ticks;
                 DROP TABLE today_todos;
                 DROP TABLE today_clock;
                 ALTER TABLE record_origins DROP COLUMN today_day;
                 DROP INDEX inbox_current_review_history;
                 DROP TABLE inbox_review_resumptions;
                 DROP TABLE inbox_review_reads;
                 DROP TABLE inbox_review_decisions;
                 DROP TABLE inbox_review_settings;
                 ALTER TABLE chats DROP COLUMN attention_dismissed_through;
                 DROP TABLE note_links;
                 DROP TABLE note_chat_origins;
                 DROP TABLE note_tags;
                 DROP TABLE chat_input_notes;
                 DROP TABLE chat_boards;
                 DROP TABLE notes;
                 DROP TABLE boards;
                 DROP TABLE ticket_field_values;
                 DROP TABLE ticket_field_options;
                 DROP TABLE project_fields;
                 DROP TABLE ticket_fields;
                 DROP TABLE chat_artifact_versions;
                 DROP TABLE chat_ticket_starts;
                 DROP TABLE artifact_favorites;
                 DROP TABLE artifact_attempt_parts;
                 DROP TABLE artifact_attempt_files;
                 DROP TABLE artifact_attempts;
                 DROP TABLE artifact_releases;
                 DROP TABLE artifact_awaited_payloads;
                 DROP TABLE artifact_acceptances;
                 DROP TABLE artifact_choices;
                 DROP TABLE artifact_kept_aside;
                 DROP TABLE artifact_contenders;
                 DROP TABLE artifact_references;
                 DROP TABLE artifact_grouping_undos;
                 DROP TABLE artifact_grouping_keeps;
                 DROP TABLE artifact_retired;
                 DROP TABLE artifact_grouping_items;
                 DROP TABLE artifact_groupings;
                 DROP TABLE artifact_tags;
                 DROP TABLE artifact_members;
                 DROP TABLE artifact_versions;
                 DROP TABLE artifacts;
                 ALTER TABLE source_connection_status DROP COLUMN retry_attempt_at;
                 DROP VIEW active_attachment_merges;
                 DROP TABLE attachment_merges;
                 DROP TABLE attachment_revisions;
                 ALTER TABLE evidence DROP COLUMN versions;
                 ALTER TABLE plan_evidence DROP COLUMN versions;
                 DROP TABLE chat_observation_receipts;
                 DROP TABLE chat_workspace_generation;
                 DROP VIEW visible_ticket_history;
                 DROP VIEW portable_record_origins;
                 DROP INDEX history_by_origin;
                 DROP TABLE record_origins;
                 DROP TABLE ticket_work_attempts;
                 ALTER TABLE ticket_history DROP COLUMN sync_snapshot;
                 ALTER TABLE ticket_history DROP COLUMN origin_id;
                 ALTER TABLE chat_record_writes DROP COLUMN explicit_work;",
            )
            .unwrap();
        old_workspace::remove_ticket_tag_group_schema(&fixture).unwrap();
        old_workspace::remove_chat_custom_title(&fixture).unwrap();
        old_workspace::remove_github_integration(&fixture);
        old_workspace::remove_workspace_instructions(&fixture).unwrap();
        fixture
            .execute_batch(
                "DROP TRIGGER backlink_passages_activity_delete;
                 DROP TABLE backlink_passages;
                 DROP TABLE attachment_pdf_pages;
                 DROP TABLE attachment_opens;
                 ALTER TABLE documents DROP COLUMN summary;",
            )
            .unwrap();
        if version < 103 {
            fixture
                .execute_batch("ALTER TABLE chat_messages DROP COLUMN requires_link_context")
                .unwrap();
        }
        if version < 102 {
            fixture
                .execute_batch("ALTER TABLE chat_messages DROP COLUMN editing")
                .unwrap();
        }
        fixture
            .pragma_update(None, "user_version", version)
            .unwrap();
        drop(fixture);

        let inspection = workspace.inspect_backup(&backup).unwrap();
        assert!(
            matches!(
                inspection.check,
                BackupCheck::Valid { format_version, .. } if i64::from(format_version) == version
            ),
            "{version}: {:?}",
            inspection.check
        );
        let target = dir.path().join(format!("restored-{version}.sqlite3"));
        Workspace::restore(&target, &backup).unwrap();
        let mut restored = Workspace::open(&target).unwrap();
        assert!(restored.chat(&chat.id).unwrap().queue_paused);
        let queue = restored.chat_queue(&chat.id).unwrap();
        assert_eq!(
            queue
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            [queued.id.as_str(), held.id.as_str()]
        );
        assert!(!queue[0].editing);
        assert_eq!(queue[0].requires_link_context, version >= 103);
        assert_eq!(queue[1].editing, version >= 102);
        let file = restored
            .chat_message_attachment_contents(&chat.id, &queued.id)
            .unwrap();
        assert_eq!(file[0].bytes(), &[0, 1, 255]);
        let recovered = restored.show_document(&document.id).unwrap();
        assert_eq!(recovered.body, document.body);
        assert_eq!(recovered.summary, None);
        let updated = restored
            .change_document(
                &document.id,
                DocumentPatch {
                    summary: Some(Some("Restored summary".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.summary.as_deref(), Some("Restored summary"));
    }
}

#[test]
fn a_canonical_backup_missing_its_document_summary_is_not_an_attachment_preview() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    for version in 101..=104 {
        let backup = dir
            .path()
            .join(format!("missing-summary-{version}.sqlite3"));
        ticketd_core::create_workspace_at_format_version(&backup, version).unwrap();
        Connection::open(&backup)
            .unwrap()
            .execute_batch("ALTER TABLE documents DROP COLUMN summary")
            .unwrap();
        let inspection = workspace.inspect_backup(&backup).unwrap();
        assert_eq!(
            inspection.check,
            BackupCheck::MissingTables {
                tables: vec!["documents.summary".into()]
            },
            "format {version}",
        );
        let target = dir.path().join(format!("refused-{version}.sqlite3"));
        assert!(Workspace::restore(&target, &backup).is_err());
        assert!(!target.exists());
    }
}

#[test]
fn a_pre_document_backup_reports_zero_documents() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let backup = dir.path().join("old.sqlite3");
    ticketd_core::create_workspace_at_format_version(&backup, 1).unwrap();
    let BackupCheck::Valid { summary, .. } = workspace.inspect_backup(&backup).unwrap().check
    else {
        panic!("expected a valid old backup")
    };
    assert_eq!(summary.documents, 0);
}

#[test]
fn an_empty_workspace_has_no_last_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace.backup(&backup).unwrap();
    let inspection = workspace.inspect_backup(&backup).unwrap();
    let expected = WorkspaceSummary {
        last_change: None,
        tickets: 0,
        activities: 0,
        documents: 0,
        evidence: 0,
        projects: 0,
        plans: 0,
    };
    assert_eq!(inspection.current, expected);
    assert_eq!(
        inspection.check,
        BackupCheck::Valid {
            format_version: FORMAT_VERSION as u32,
            summary: expected
        }
    );
}

#[test]
fn a_newer_format_names_both_versions() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let newer = dir.path().join("newer.sqlite3");
    let connection = Connection::open(&newer).unwrap();
    connection
        .execute_batch(&format!(
            "CREATE TABLE tickets (number INTEGER PRIMARY KEY); PRAGMA user_version = {};",
            FORMAT_VERSION + 1
        ))
        .unwrap();
    drop(connection);
    assert_eq!(
        workspace.inspect_backup(&newer).unwrap().check,
        BackupCheck::NewerFormat {
            backup_version: (FORMAT_VERSION + 1) as u32,
            supported_version: FORMAT_VERSION as u32
        }
    );
}

#[test]
fn files_that_are_not_ticketd_backups_are_named_as_such() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let text = dir.path().join("notes.sqlite3");
    std::fs::write(&text, b"this is not a database at all, just text").unwrap();
    let unrelated = dir.path().join("other.sqlite3");
    let connection = Connection::open(&unrelated).unwrap();
    connection
        .execute_batch("CREATE TABLE photos (id INTEGER); PRAGMA user_version = 20;")
        .unwrap();
    drop(connection);
    // An unrelated database from a newer program is not "a newer ticketd".
    let unrelated_newer = dir.path().join("unrelated-newer.sqlite3");
    Connection::open(&unrelated_newer)
        .unwrap()
        .execute_batch("CREATE TABLE photos (id INTEGER); PRAGMA user_version = 30;")
        .unwrap();
    let blank = dir.path().join("blank.sqlite3");
    Connection::open(&blank)
        .unwrap()
        .execute_batch("PRAGMA user_version = 0; CREATE TABLE t (x);")
        .unwrap();
    for file in [&text, &unrelated, &unrelated_newer, &blank] {
        assert_eq!(
            workspace.inspect_backup(file).unwrap().check,
            BackupCheck::NotTicketd,
            "{}",
            file.display()
        );
    }
}

#[test]
fn a_backup_missing_tables_lists_them() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let damaged = dir.path().join("damaged.sqlite3");
    let connection = Connection::open(&damaged).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE tickets (number INTEGER PRIMARY KEY, id TEXT, title TEXT, status TEXT); PRAGMA user_version = 5;",
        )
        .unwrap();
    drop(connection);
    let BackupCheck::MissingTables { tables } = workspace.inspect_backup(&damaged).unwrap().check
    else {
        panic!("expected missing tables");
    };
    assert!(tables.contains(&"ticket_history".to_owned()));
    assert!(tables.contains(&"notes".to_owned()));
}

#[test]
fn the_current_workspace_file_cannot_be_restored_over_itself() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let workspace = populated(&path);
    assert_eq!(
        workspace.inspect_backup(&path).unwrap().check,
        BackupCheck::CurrentWorkspace
    );
}

#[test]
fn a_missing_file_is_an_error_and_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let missing = dir.path().join("missing.sqlite3");
    assert!(workspace.inspect_backup(&missing).is_err());
    assert!(!missing.exists());
}

#[test]
fn safety_backups_list_restore_and_migration_copies_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    assert!(workspace.safety_backups().unwrap().is_empty());
    workspace.backup(&backup).unwrap();
    drop(workspace);
    let safety = Workspace::restore(&path, &backup).unwrap().unwrap();
    std::fs::write(dir.path().join("workspace.sqlite3.lock.bak"), b"x").unwrap();
    let migration = dir
        .path()
        .join("workspace.sqlite3.pre-migration-abc.sqlite3");
    std::fs::copy(&backup, &migration).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&migration)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let workspace = Workspace::open(&path).unwrap();
    let listed = workspace.safety_backups().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].kind, SafetyBackupKind::Safety);
    assert_eq!(
        std::fs::canonicalize(&listed[0].path).unwrap(),
        std::fs::canonicalize(&safety).unwrap()
    );
    assert_eq!(listed[1].kind, SafetyBackupKind::PreMigration);
    assert!(listed[0].saved_at > listed[1].saved_at);
    assert!(listed[0].size_bytes > 0);
    assert!(listed[0].saved_at.ends_with('Z'));
}

#[test]
fn a_truncated_backup_is_never_called_valid_or_newer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    workspace.backup(&backup).unwrap();
    let bytes = std::fs::read(&backup).unwrap();
    let truncated = dir.path().join("truncated.sqlite3");
    std::fs::write(&truncated, &bytes[..bytes.len() / 3]).unwrap();
    let check = workspace.inspect_backup(&truncated).unwrap().check;
    assert!(
        matches!(check, BackupCheck::Damaged { .. } | BackupCheck::NotTicketd),
        "{check:?}"
    );
}

#[test]
fn a_backup_whose_full_text_index_cannot_load_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    workspace.backup(&backup).unwrap();
    // The FTS5 module refuses to load an index whose shadow config lost its version.
    Connection::open(&backup)
        .unwrap()
        .execute_batch("DELETE FROM ticket_search_fts_config")
        .unwrap();
    let BackupCheck::Damaged { reason } = workspace.inspect_backup(&backup).unwrap().check else {
        panic!("expected a damaged backup");
    };
    assert!(reason.contains("fts5"), "{reason}");
}

#[test]
fn restore_accepts_what_inspection_calls_valid_and_refuses_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let unrelated = dir.path().join("other.sqlite3");
    Connection::open(&unrelated)
        .unwrap()
        .execute_batch("CREATE TABLE photos (id INTEGER); PRAGMA user_version = 30;")
        .unwrap();
    let workspace = populated(&path);
    assert_eq!(
        workspace.inspect_backup(&unrelated).unwrap().check,
        BackupCheck::NotTicketd
    );
    drop(workspace);
    let error = Workspace::restore(&path, &unrelated).unwrap_err();
    assert!(error.to_string().contains("not a ticketd"), "{error}");
}

#[test]
fn backup_inspection_rejects_missing_context_index() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let connection = Connection::open(&backup).unwrap();
    connection
        .execute_batch("DROP TABLE context_mentions")
        .unwrap();
    drop(connection);
    let BackupCheck::MissingTables { tables } = workspace.inspect_backup(&backup).unwrap().check
    else {
        panic!("expected missing tables")
    };
    assert!(tables.contains(&"context_mentions".to_owned()));
}

#[test]
fn incomplete_context_schema_cannot_replace_healthy_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = populated(&path);
    for table in [
        "document_tags",
        "document_pins",
        "activity_mentions",
        "document_fts",
        "ticket_graph_fts",
        "plan_graph_fts",
    ] {
        let backup = dir.path().join(format!("{table}.sqlite3"));
        workspace.backup(&backup).unwrap();
        Connection::open(&backup)
            .unwrap()
            .execute_batch(&format!("DROP TABLE {table}"))
            .unwrap();
        let BackupCheck::MissingTables { tables } =
            workspace.inspect_backup(&backup).unwrap().check
        else {
            panic!("missing {table} accepted")
        };
        assert!(tables.contains(&table.to_owned()));
        assert!(Workspace::restore(&path, &backup).is_err());
        assert_eq!(workspace.list_tickets().unwrap().len(), 2);
    }
}

/// Data safety comes first: a Workspace that earlier builds left without a schema object
/// of its format version can still be backed up. Inspecting or restoring that backup
/// still names what is missing, which protects the Workspace a restore would replace.
#[test]
fn a_workspace_missing_a_schema_object_can_still_be_backed_up_but_not_restored_from() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    Connection::open(&path)
        .unwrap()
        .execute_batch("ALTER TABLE inbox_entries DROP COLUMN editing_agent")
        .unwrap();

    workspace.backup(&backup).unwrap();

    let BackupCheck::MissingTables { tables } = workspace.inspect_backup(&backup).unwrap().check
    else {
        panic!("a backup missing a column was called valid")
    };
    assert_eq!(tables, ["inbox_entries.editing_agent"]);
    assert!(Workspace::restore(&path, &backup).is_err());
    assert_eq!(workspace.list_tickets().unwrap().len(), 2);
}

#[test]
fn backup_missing_search_maintenance_trigger_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    Connection::open(&backup)
        .unwrap()
        .execute_batch("DROP TRIGGER document_fts_update")
        .unwrap();
    let BackupCheck::MissingTables { tables } = workspace.inspect_backup(&backup).unwrap().check
    else {
        panic!("missing trigger accepted")
    };
    assert!(tables.contains(&"document_fts_update".to_owned()));
}

#[test]
fn missing_context_maintenance_triggers_cannot_replace_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = populated(&path);
    for trigger in [
        "ticket_entity_insert",
        "plan_entity_insert",
        "numeric_mentions_activity_delete",
        "activity_graph_numbers_insert",
        "activity_graph_numbers_delete",
        "activity_graph_targets_insert",
        "activity_graph_targets_delete",
        "document_heading_insert",
        "document_heading_update",
    ] {
        let backup = dir.path().join(format!("{trigger}.sqlite3"));
        workspace.backup(&backup).unwrap();
        Connection::open(&backup)
            .unwrap()
            .execute_batch(&format!("DROP TRIGGER {trigger}"))
            .unwrap();
        let BackupCheck::MissingTables { tables } =
            workspace.inspect_backup(&backup).unwrap().check
        else {
            panic!("missing {trigger} accepted")
        };
        assert!(tables.contains(&trigger.to_owned()));
        assert!(Workspace::restore(&path, &backup).is_err());
        assert_eq!(workspace.list_tickets().unwrap().len(), 2);
    }
}

#[test]
fn restore_names_a_missing_backup_and_creates_a_missing_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    populated(&source).backup(&backup).unwrap();
    let target = dir.path().join("new-computer.sqlite3");
    let missing = dir.path().join("nope.sqlite3");
    let error = Workspace::restore(&target, &missing).unwrap_err();
    assert!(error.to_string().contains("nope.sqlite3"), "{error}");
    let first = Workspace::restore(&target, &backup).unwrap();
    assert_eq!(first, None);
    let restored = Workspace::open(&target).unwrap();
    assert!(restored.show_ticket("T-KQ1").is_ok());
    assert!(restored.safety_backups().unwrap().is_empty());
    drop(restored);

    let second = Workspace::restore(&target, &backup).unwrap();
    let safety = second.expect("replacing an existing workspace writes a safety copy");
    assert!(safety.is_file());
    assert_eq!(
        Workspace::open(&target)
            .unwrap()
            .safety_backups()
            .unwrap()
            .len(),
        1
    );

    let without_safety = Error::RestoreInstalled {
        safety: None,
        source: Box::new(Error::Backup("disk error".into())),
    };
    assert!(!without_safety.to_string().contains("Safety backup"));
    assert!(without_safety.to_string().ends_with('.'));

    let restore_err = Error::Restore {
        safety: None,
        source: Box::new(Error::Backup("disk error".into())),
    };
    assert!(!restore_err.to_string().contains("safety backup"));

    let unavailable = Error::InstalledWorkspaceUnavailable {
        safety: None,
        sync_warning: Some("Sync warning.".into()),
        source: Box::new(Error::Backup("open error".into())),
    };
    let text = unavailable.to_string();
    assert!(!text.contains("Safety backup"), "{text}");
    assert!(text.contains("Sync warning."), "{text}");
}

/// Automations and their agents synchronize from format version 76, so their tables
/// have no capture triggers in a Workspace saved at 70–75. A backup in one of those
/// formats, such as the copy saved before such a Workspace is migrated, restores.
#[test]
fn backups_from_before_automations_synchronize_are_valid_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = populated(&dir.path().join("workspace.sqlite3"));
    for version in [72, 75] {
        // A Workspace as that format version left it, built by the real migration ladder.
        let backup = dir.path().join(format!("v{version}.sqlite3"));
        ticketd_core::create_workspace_at_format_version(&backup, version).unwrap();
        Connection::open(&backup)
            .unwrap()
            .execute_batch(
                "INSERT INTO tickets (id, reference, title, status) VALUES ('t1', 'T-KQ1', 'First', 'Todo'), ('t2', 'T-KQ2', 'Second', 'Todo');",
            )
            .unwrap();

        let check = workspace.inspect_backup(&backup).unwrap().check;
        let BackupCheck::Valid { format_version, .. } = check else {
            panic!("expected a valid backup at format version {version}, got {check:?}");
        };
        assert_eq!(i64::from(format_version), version);
        // It restores as it is, and opening it migrates it to the current format.
        let restored = dir.path().join(format!("restored-v{version}.sqlite3"));
        Workspace::restore(&restored, &backup).unwrap();
        assert_eq!(
            Workspace::open(&restored)
                .unwrap()
                .list_tickets()
                .unwrap()
                .len(),
            2
        );
        let migrated: i64 = Connection::open(&restored)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(migrated, FORMAT_VERSION);
    }
}

/// A Workspace without a sync capture trigger would silently stop uploading edits to
/// that table once restored, so a backup missing one is refused even at the current
/// format version.
#[test]
fn a_current_backup_missing_one_sync_capture_trigger_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = populated(&path);
    for trigger in [
        "sync_capture_tickets_update",
        "sync_capture_documents_insert",
        "sync_capture_automation_agents_delete",
    ] {
        let backup = dir.path().join(format!("{trigger}.sqlite3"));
        workspace.backup(&backup).unwrap();
        Connection::open(&backup)
            .unwrap()
            .execute_batch(&format!("DROP TRIGGER {trigger}"))
            .unwrap();
        let BackupCheck::MissingTables { tables } =
            workspace.inspect_backup(&backup).unwrap().check
        else {
            panic!("a backup without {trigger} was accepted")
        };
        assert_eq!(tables, [trigger]);
        assert!(Workspace::restore(&path, &backup).is_err());
        assert_eq!(workspace.list_tickets().unwrap().len(), 2);
    }
}

#[test]
fn a_backup_file_made_on_another_computer_is_checked_and_restored_here() {
    // "Another computer": its own folder, its own Workspace and device code.
    let there = tempfile::tempdir().unwrap();
    let mut elsewhere = populated(&there.path().join("workspace.sqlite3"));
    let made_there = there.path().join("ticketd-backup.sqlite3");
    elsewhere.backup(&made_there).unwrap();
    let code_there = elsewhere.device_code().unwrap();
    // The file travels (a drive, a message) to where it is restored.
    let here = tempfile::tempdir().unwrap();
    let arrived = here.path().join("from-the-other-mac.sqlite3");
    std::fs::copy(&made_there, &arrived).unwrap();
    let path = here.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace.create_ticket("Only here").unwrap();

    let inspection = workspace.inspect_backup(&arrived).unwrap();
    let BackupCheck::Valid { summary, .. } = inspection.check else {
        panic!(
            "a file made elsewhere is a valid backup: {:?}",
            inspection.check
        );
    };
    assert_eq!((summary.tickets, inspection.current.tickets), (2, 1));
    drop(workspace);

    Workspace::restore(&path, &arrived).unwrap();
    let restored = Workspace::open(&path).unwrap();
    assert_eq!(restored.list_tickets().unwrap().len(), 2);
    // It issues references under a code of its own, never the other computer's.
    assert_ne!(restored.device_code().unwrap(), code_there);
}

#[test]
fn a_backup_missing_fts_docsize_table_is_damaged_and_refused_by_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    workspace.backup(&backup).unwrap();

    // Dropping an FTS shadow table leaves PRAGMA integrity_check reporting "ok", so
    // only an explicit FTS integrity check detects the damage.
    let backup_conn = Connection::open(&backup).unwrap();
    backup_conn
        .execute_batch("DROP TABLE ticket_search_fts_docsize;")
        .unwrap();
    let integrity: String = backup_conn
        .pragma_query_value(None, "integrity_check", |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    drop(backup_conn);

    let BackupCheck::Damaged { reason } = workspace.inspect_backup(&backup).unwrap().check else {
        panic!("expected backup without ticket_search_fts_docsize to be Damaged");
    };
    assert!(reason.contains("fts5"), "{reason}");
    assert!(reason.contains("ticket_search_fts"), "{reason}");

    drop(workspace);
    let error = Workspace::restore(&path, &backup).unwrap_err();
    assert!(error.to_string().contains("fts5"), "{error}");
    // Refused before replacing the Workspace, so the write that failed after such a restore works.
    Workspace::open(&path)
        .unwrap()
        .create_ticket("After the refused restore")
        .unwrap();
}

#[test]
fn a_backup_with_corrupted_fts_docsize_rows_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    workspace.backup(&backup).unwrap();

    Connection::open(&backup)
        .unwrap()
        .execute_batch("DELETE FROM ticket_search_fts_docsize;")
        .unwrap();

    let BackupCheck::Damaged { reason } = workspace.inspect_backup(&backup).unwrap().check else {
        panic!("expected backup with missing docsize rows to be Damaged");
    };
    assert!(reason.contains("fts5"), "{reason}");
    assert!(reason.contains("ticket_search_fts"), "{reason}");
}

#[test]
fn a_backup_with_out_of_sync_fts_content_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    workspace.backup(&backup).unwrap();

    // Remove FTS index data entries while keeping schema triggers intact.
    Connection::open(&backup)
        .unwrap()
        .execute_batch("DELETE FROM ticket_search_fts_data WHERE id > 10;")
        .unwrap();

    let BackupCheck::Damaged { reason } = workspace.inspect_backup(&backup).unwrap().check else {
        panic!("expected backup with damaged FTS data to be Damaged");
    };
    assert!(reason.to_ascii_lowercase().contains("fts5"), "{reason}");
    assert!(reason.contains("ticket_search_fts"), "{reason}");
}

#[test]
fn a_backup_with_stale_content_mismatch_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    workspace.backup(&backup).unwrap();

    // Clear FTS entries in ticket_search_fts without updating tickets.
    Connection::open(&backup)
        .unwrap()
        .execute_batch("INSERT INTO ticket_search_fts(ticket_search_fts) VALUES('delete-all');")
        .unwrap();

    let BackupCheck::Damaged { reason } = workspace.inspect_backup(&backup).unwrap().check else {
        panic!("expected out-of-sync FTS content to be Damaged");
    };
    assert!(reason.contains("fts5"), "{reason}");
}

#[test]
fn a_backup_with_document_rowid_gaps_stays_valid_and_detects_missing_fts_docsize_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = populated(&path);
    let first = workspace
        .create_document(Some("First"), "First body")
        .unwrap();
    let _second = workspace
        .create_document(Some("Second"), "Second body")
        .unwrap();
    workspace.backup(&backup).unwrap();
    let backup_conn = Connection::open(&backup).unwrap();
    backup_conn
        .execute(
            "DELETE FROM document_opens WHERE document_id = ?1",
            [&first.id],
        )
        .unwrap();
    backup_conn
        .execute("DELETE FROM documents WHERE id = ?1", [&first.id])
        .unwrap();
    drop(backup_conn);

    assert!(matches!(
        workspace.inspect_backup(&backup).unwrap().check,
        BackupCheck::Valid { .. }
    ));

    Connection::open(&backup)
        .unwrap()
        .execute_batch("DELETE FROM document_fts_docsize;")
        .unwrap();

    let BackupCheck::Damaged { reason } = workspace.inspect_backup(&backup).unwrap().check else {
        panic!("expected backup with missing document_fts docsize rows to be Damaged");
    };
    assert!(reason.to_ascii_lowercase().contains("fts5"), "{reason}");
    assert!(reason.contains("document_fts"), "{reason}");
}

#[cfg(unix)]
#[test]
fn a_read_only_healthy_backup_still_inspects_valid_with_fts_checks() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("readonly.sqlite3");
    let mut workspace = populated(&path);
    workspace
        .create_document(Some("Spec"), "Body text")
        .unwrap();
    let plan = workspace.create_plan("Release").unwrap();
    workspace
        .change_plan(&plan.id, Some("Release plan"), None)
        .unwrap();
    workspace.backup(&backup).unwrap();

    let mut perms = std::fs::metadata(&backup).unwrap().permissions();
    perms.set_mode(0o444);
    std::fs::set_permissions(&backup, perms).unwrap();

    let check = workspace.inspect_backup(&backup).unwrap().check;
    assert!(matches!(check, BackupCheck::Valid { .. }), "{check:?}");
}
