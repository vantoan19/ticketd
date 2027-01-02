//! Backups saved by the code that shipped older format versions, kept as files.
//!
//! The fixtures hold what that code really wrote, so they catch an edit to an old
//! migration step or to the backup check that the current ladder alone would not
//! show. `scripts/regenerate-format-fixtures` makes them through each commit's own
//! CLI: v55 (#214), v65 (#284), v72 (#375) and v89 (#568).

use std::{
    fs,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use ticketd_core::{BackupCheck, FORMAT_VERSION, Workspace};

fn fixture(version: i64) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/format")
        .join(format!("v{version}.sqlite3"))
}

/// A copy in a fresh folder, so no test touches the checked-in file.
#[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
fn copy_of(version: i64, dir: &Path) -> PathBuf {
    let copy = dir.join(format!("backup-v{version}.sqlite3"));
    std::fs::copy(fixture(version), &copy).unwrap();
    copy
}

#[test]
fn a_backup_saved_by_older_code_validates_restores_and_migrates_to_the_current_version() {
    for version in [55, 65, 72, 89] {
        let dir = tempfile::tempdir().unwrap();
        let backup = copy_of(version, dir.path());
        let stored: i64 = Connection::open(&backup)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(stored, version, "the fixture is a v{version} Workspace");

        let current = Workspace::open(dir.path().join("current.sqlite3")).unwrap();
        let check = current.inspect_backup(&backup).unwrap().check;
        let BackupCheck::Valid {
            format_version,
            summary,
        } = check
        else {
            panic!("v{version} fixture should validate as a backup, got {check:?}");
        };
        assert_eq!(i64::from(format_version), version);
        // Two tickets outside Trash, two Activities, and the Documents made on the way.
        assert_eq!((summary.tickets, summary.activities), (2, 2), "v{version}");
        assert!(summary.documents >= 1, "v{version}");
        drop(current);

        let restored = dir.path().join("restored.sqlite3");
        Workspace::restore(&restored, &backup).unwrap();
        let workspace = Workspace::open(&restored).unwrap();
        assert_eq!(workspace.list_tickets().unwrap().len(), 2, "v{version}");
        let projects = workspace.list_projects().unwrap();
        assert_eq!(projects.len(), 1, "v{version} kept its Project");
        assert!(!projects[0].archived, "v{version} Project starts active");
        drop(workspace);
        let migrated: i64 = Connection::open(&restored)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(migrated, FORMAT_VERSION, "v{version} migrates to current");
    }
}

#[test]
fn upgrading_a_format_25_reader_restores_its_saved_workflow_outcomes() {
    use std::io::{Cursor, Read};
    use ticketd_core::{
        SyncRecord, TakeWorkflowOutcome, WorkflowOutcomeTarget, WriteRequest, WriteResult,
        sync::RecordKind,
    };

    // The synthetic reader was written by afdc31009, which retained format-25
    // outcomes in its sync copies. It renamed a Ticket and Step and held an
    // Automation rename because it could not read the newer definition.
    let fixture = include_bytes!("../fixtures/format/workflow-reader-25.zip");
    let mut archive = zip::ZipArchive::new(Cursor::new(fixture)).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    std::io::copy(
        &mut archive.by_name("workspace.sqlite3").unwrap(),
        &mut fs::File::create(&path).unwrap(),
    )
    .unwrap();

    let mut workspace = Workspace::open_existing(&path).unwrap();
    let dirty = workspace.dirty_records().unwrap();
    assert_eq!(dirty.len(), 1, "only the reader's held edit awaits sync");
    assert_eq!(dirty[0].kind, RecordKind::Automation);

    // Sync can now apply the waiting Ticket after reading its type. The
    // already-synced origin and Step files do not need to arrive again.
    for name in ["ticket-type.md", "waiting-ticket.md"] {
        let mut file = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut file)
            .unwrap();
        let record = SyncRecord::parse(&file).unwrap();
        assert!(workspace.apply_sync_record(&record).unwrap().is_empty());
    }

    let attention = workspace.inbox_attention().unwrap();
    assert_eq!(attention.needs_info.len(), 1);
    let waiting = &attention.needs_info[0];
    assert_eq!(
        waiting.question.as_deref(),
        Some("Which synthetic URL failed?")
    );
    assert_eq!(waiting.title, "QA reader typed title");
    let place = workspace
        .show_ticket(&waiting.reference)
        .unwrap()
        .place
        .unwrap();
    assert_eq!(place.step.name, "Needs info");
    assert_eq!(place.ticket_type.unwrap().name, "QA Bug");
    let returns_to = place.returns_to.unwrap();
    assert_eq!(returns_to.name, "QA Reader fixing");
    let setup = workspace.workflow_setup().unwrap();
    let step = setup
        .workflows
        .iter()
        .flat_map(|workflow| &workflow.steps)
        .find(|step| step.id == returns_to.id)
        .unwrap();
    assert_eq!(step.outcomes.len(), 1);
    assert_eq!(step.outcomes[0].name, "One question");
    assert_eq!(step.outcomes[0].to, WorkflowOutcomeTarget::NeedsInfo);
    assert_eq!(
        workspace
            .automation("5dc01677-7cf8-4174-9658-f721adf0e5ba")
            .unwrap()
            .definition
            .name,
        "QA reader Automation name"
    );
    let decision = WriteRequest::DecideStep {
        reference: waiting.reference.clone(),
        duplicate: None,
        decision: TakeWorkflowOutcome {
            visit: place.visit.map(|visit| visit.id),
            outcome: None,
            words: Some("The settings link.".into()),
            basis: place.decision_basis,
        },
    };
    let WriteResult::WorkflowDecision(answered) =
        workspace.write(Some("answer"), decision).unwrap()
    else {
        panic!("expected the answered Ticket");
    };
    assert_eq!(answered.ticket.place.unwrap().step.id, returns_to.id);
    assert_eq!(answered.activity.unwrap().brief, "The settings link.");
    assert!(workspace.inbox_attention().unwrap().needs_info.is_empty());
    assert!(
        workspace
            .activities(&waiting.reference, 20, 0)
            .unwrap()
            .iter()
            .any(|activity| activity.brief == "Which synthetic URL failed?")
    );
}

#[test]
fn restoring_older_github_workspaces_keeps_rules_and_publication_recovery() {
    use ticketd_core::source::{ActionKind, AttemptState, Engine};

    const DEVICE_REFERENCE: &str = "73f84c02-9d14-41d9-930f-bb8504b08a92";
    for version in [94, 95] {
        let directory = tempfile::tempdir().unwrap();
        let current = directory.path().join("workspace.sqlite3");
        let backup = directory.path().join("backup.sqlite3");
        ticketd_core::create_workspace_at_format_version(&current, version).unwrap();
        let database = Connection::open(&current).unwrap();
        database.execute_batch(
            "INSERT INTO tickets (id, reference, title, status)
                VALUES ('legacy-publication', 'T-QZ92', 'Legacy publication', 'Todo');
             INSERT INTO source_connections
                (id, name, provider, site, configuration, account, account_key,
                 contract_version, saved_at, revision)
                VALUES ('github', 'Saved on this device', 'github', '', '{\"repositories\":[\"owner/repo\"]}',
                        'device-account', 'device-account', 2, '2026-01-01T00:00:00Z', 'old-revision');
             INSERT INTO publication_attempts
                (id, ticket_id, provider, destination, destination_host, title, body, status, started_at, lease_expires_at, updated_at,
                 external_id, locator, display, url)
                VALUES ('legacy-attempt', 'legacy-publication', 'github', 'owner/repo', 'github.com',
                        'Legacy publication', 'Exact payload', 'unresolved',
                        '2026-01-01T00:01:00Z', '2026-01-01T00:03:00Z', '2026-01-01T00:01:05Z',
                        '42', 'owner/repo#7', 'owner/repo#7', 'https://github.com/owner/repo/issues/7');
             INSERT INTO publication_connections (attempt_id, connection_id)
                VALUES ('legacy-attempt', 'github');",
        ).unwrap();
        if version == 95 {
            // The old format holds a vault pointer. The test does not access the keychain.
            database.execute(
                "INSERT INTO source_secret_references (connection_id, field, reference) VALUES ('github', 'fixture_secret', ?1)",
                ["59f9bc6a-6094-4443-986a-989d61f46f1c"],
            ).unwrap();
        }
        drop(database);
        std::fs::copy(&current, &backup).unwrap();

        let database = Connection::open(&current).unwrap();
        database
            .execute("UPDATE tickets SET title = 'Title before restore'", [])
            .unwrap();
        if version == 95 {
            database
                .execute(
                    "UPDATE source_secret_references SET reference = ?1 WHERE field = 'fixture_secret'",
                    [DEVICE_REFERENCE],
                )
                .unwrap();
        }
        drop(database);

        Workspace::restore(&current, &backup).unwrap();
        let restored = Workspace::open(&current).unwrap();
        assert_eq!(
            restored.show_ticket("T-QZ92").unwrap().title,
            "Legacy publication"
        );
        assert!(restored.saved_sources().unwrap().is_empty());
        assert_eq!(
            restored.github_repositories().unwrap()[0].rule.repository,
            "github.com/owner/repo"
        );
        let export = restored.export().unwrap();
        assert_eq!(
            export["github_publication_context"][0]["login"],
            "device-account"
        );
        let review = restored
            .review_publication(&Engine::builtin(), "T-QZ92", false)
            .unwrap();
        assert_eq!(review.attempt.id, "legacy-attempt");
        assert_eq!(review.attempt.state, AttemptState::Unresolved);
        assert_eq!(review.attempt.body, "Exact payload");
        assert!(
            review
                .actions
                .iter()
                .any(|action| action.kind == ActionKind::Attach && action.available)
        );
    }
}

#[test]
fn opening_a_format_89_workspace_keeps_github_provenance_and_local_routing() {
    use ticketd_core::source::{Ownership, StateCategory};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 89).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "INSERT INTO projects (id, name, path, remote)
                VALUES ('project-id', 'Site', '/checkout', 'git.example.test/acme/site');
             INSERT INTO tickets (id, reference, title, status, project_id)
                VALUES ('issue-id', 'T-KQ1', 'Imported issue', 'In progress', 'project-id'),
                       ('pending-id', 'T-KQ2', 'Attempted publication', 'Todo', 'project-id');
             INSERT INTO source_configurations (provider, configuration, account, contract_version, saved_at)
                VALUES ('github', '{\"repositories\":[\"acme/site\"]}', 'engineering', 1, '2026-01-01T00:00:00Z');
             INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin, repository)
                VALUES ('issue-id', 'github', '@git.example.test:42', 'acme/site#42', 'acme/site#42',
                        'https://git.example.test/acme/site/issues/42', 'imported', 'git.example.test/acme/site');
             INSERT INTO external_ownership (ticket_id, authority) VALUES ('issue-id', 'local');
             INSERT INTO source_sync (ticket_id, external_state)
                VALUES ('issue-id', 'open');
             INSERT INTO publication_attempts
                (id, ticket_id, provider, destination, destination_host, title, body, status, started_at, lease_expires_at, updated_at)
                VALUES ('pending-attempt', 'pending-id', 'github', 'acme/site', 'git.example.test',
                        'Attempted publication', 'Pending payload', 'unresolved',
                        '2026-01-02T00:00:00Z', '2026-01-02T00:02:00Z', '2026-01-02T00:01:00Z');",
        )
        .unwrap();
    drop(connection);

    let workspace = Workspace::open(path).unwrap();
    let ticket = workspace.show_ticket("T-KQ1").unwrap();
    assert_eq!(ticket.status, ticketd_core::Status::InProgress);
    assert_eq!(ticket.project_id.as_deref(), Some("project-id"));
    let source = ticket.source.unwrap();
    assert_eq!(source.id, "@git.example.test:42");
    assert_eq!(source.ownership, Ownership::Local);
    assert_eq!(source.state.category, StateCategory::Open);
    assert_eq!(source.state.name.as_deref(), Some("Open"));
    let exported = workspace.export().unwrap();
    assert_eq!(
        exported["projects"][0]["remote"],
        "git.example.test/acme/site"
    );
    let identity = &exported["external_identities"][0];
    assert_eq!(identity["repository"], "git.example.test/acme/site");
    assert_eq!(identity["partition"], "@git.example.test/acme/site");
    let attempt = &exported["publication_attempts"][0];
    assert_eq!(attempt["destination_host"], "git.example.test");
    assert_eq!(attempt["status"], "unresolved");
    assert_eq!(
        workspace.github_repositories().unwrap()[0].rule.repository,
        "git.example.test/acme/site"
    );
}

#[test]
fn opening_a_legacy_workspace_identifies_github_repositories_without_refreshing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 86).unwrap();
    let connection = Connection::open(&path).unwrap();
    for (index, (provider, locator, url, _)) in LEGACY_ISSUES.iter().enumerate() {
        let id = format!("legacy-{index}");
        let reference = format!("T-KQ{}", index + 1);
        connection.execute("INSERT INTO tickets (id, reference, title, status) VALUES (?1, ?2, 'Legacy issue', 'Todo')", rusqlite::params![id, reference]).unwrap();
        connection.execute("INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin) VALUES (?1, ?2, ?3, ?4, ?4, ?5, 'imported')", rusqlite::params![id, provider, (index + 1).to_string(), locator, url]).unwrap();
        connection
            .execute(
                "INSERT INTO external_ownership (ticket_id, authority) VALUES (?1, 'external')",
                [&id],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO source_sync (ticket_id, external_state) VALUES (?1, 'open')",
                [&id],
            )
            .unwrap();
    }
    connection
        .execute(
            "UPDATE tickets SET status = 'Duplicate' WHERE id = 'legacy-1'",
            [],
        )
        .unwrap();
    connection.execute("INSERT INTO external_duplicate_targets (ticket_id, provider, external_id, locator, display, url) VALUES ('legacy-1', 'github', '8', 'acme/site#43', 'acme/site#43', 'https://git.example.test:8443/acme/site/issues/43')", []).unwrap();
    drop(connection);

    let workspace = Workspace::open(&path).unwrap();
    let exported = workspace.export().unwrap();
    let identities = exported["external_identities"].as_array().unwrap();
    assert_eq!(identities.len(), LEGACY_ISSUES.len());
    for (identity, (_, locator, url, expected)) in identities.iter().zip(LEGACY_ISSUES) {
        assert_eq!(identity["locator"], locator);
        assert_eq!(identity["url"], url);
        assert_eq!(identity["repository"], serde_json::json!(expected), "{url}");
    }
    let ids: Vec<_> = identities
        .iter()
        .map(|identity| identity["external_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "1",
            "@git.example.test:8443:2",
            "@:3",
            "@:4",
            "@:5",
            "@:6",
            "7",
            "@git.example.test:8443:8"
        ]
    );
    let duplicate = workspace.show_ticket("T-KQ2").unwrap();
    assert!(matches!(duplicate.source.unwrap().duplicate_target,
        Some(ticketd_core::source::DuplicateTarget::External { ticket: Some(reference), .. }) if reference == "T-KQ8"
    ));
    assert!(
        workspace
            .list_tickets()
            .unwrap()
            .iter()
            .all(|ticket| ticket.project_id.is_none())
    );
}

const LEGACY_ISSUES: [(&str, &str, &str, Option<&str>); 8] = [
    (
        "github",
        "Owner/Site#42",
        "https://GitHub.com/owner/Site/issues/42",
        Some("github.com/owner/Site"),
    ),
    (
        "github",
        "acme/site#42",
        "https://Git.Example.test:8443/acme/site/issues/42",
        Some("git.example.test/acme/site"),
    ),
    (
        "github",
        "acme/site#42",
        "https://github.com/other/site/issues/42",
        None,
    ),
    (
        "github",
        "acme/site#42",
        "https://github.com/acme/site/issues/43",
        None,
    ),
    ("github", "acme/site#42", "", None),
    (
        "github",
        "acme/site#42",
        "https://github.com/other/../acme/site/issues/42",
        None,
    ),
    (
        "different",
        "acme/site#42",
        "https://github.com/acme/site/issues/42",
        None,
    ),
    (
        "github",
        "acme/site#43",
        "https://git.example.test:8443/acme/site/issues/43",
        Some("git.example.test/acme/site"),
    ),
];

/// Documents written before the summary column existed read as having none, and take one.
#[test]
fn documents_in_an_older_workspace_file_have_no_summary_and_can_take_one() {
    let dir = tempfile::tempdir().unwrap();
    let backup = copy_of(89, dir.path());
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let mut workspace = Workspace::open(&restored).unwrap();

    let documents = workspace.all_documents_page(100, 0, true).unwrap();
    assert!(!documents.is_empty());
    assert!(documents.iter().all(|document| document.summary.is_none()));
    let id = &documents[0].id;
    assert_eq!(workspace.show_document(id).unwrap().summary, None);
    let changed = workspace
        .change_document(
            id,
            ticketd_core::DocumentPatch {
                summary: Some(Some("Read before the column existed.".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        changed.summary.as_deref(),
        Some("Read before the column existed.")
    );
}

#[test]
fn migrating_from_format_122_initializes_project_instructions_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v122.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 122).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "INSERT INTO projects (id, name, path) VALUES ('proj-1', 'Alpha', '/alpha');
             INSERT INTO project_checkouts (project_id, path) VALUES ('proj-1', '/alpha');
             INSERT INTO entities (id, kind) VALUES ('guide-1', 'document'), ('topic-1', 'document');
             INSERT INTO documents (id, title, body, role)
                VALUES ('guide-1', 'Workspace guide', 'Guide body', 'workflow_guide'),
                       ('topic-1', 'Instructions for tickets', 'Topic body', 'tickets');
             UPDATE workspace_instructions SET active_guide_id = 'guide-1';",
        )
        .unwrap();
    drop(connection);

    let workspace = Workspace::open(&path).unwrap();
    let migrated: i64 = Connection::open(&path)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(migrated, FORMAT_VERSION);
    let instructions = workspace.instructions().unwrap();
    assert_eq!(instructions.active_guide_id.as_deref(), Some("guide-1"));
    assert_eq!(instructions.topics.len(), 1);
    assert_eq!(instructions.topics[0].document.id, "topic-1");

    let topic = workspace.show_document("topic-1").unwrap();
    assert_eq!(topic.project_id, None);
    assert_eq!(topic.instruction_mode, None);

    let exported = workspace.export().unwrap();
    assert_eq!(
        exported["projects"][0]["workflow_guide_mode"],
        serde_json::json!("inherit")
    );
    assert_eq!(
        exported["projects"][0]["workflow_guide_id"],
        serde_json::Value::Null
    );
    assert_eq!(
        exported["projects"][0]["trashed_workflow_guide_id"],
        serde_json::Value::Null
    );
    let exported_topic = exported["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|doc| doc["id"] == "topic-1")
        .unwrap();
    assert_eq!(exported_topic["project_id"], serde_json::Value::Null);
    assert_eq!(exported_topic["instruction_mode"], serde_json::Value::Null);
}

#[test]
fn a_format_134_backup_restores_into_the_named_format() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("format-134.sqlite3");
    ticketd_core::create_workspace_at_format_version(&backup, 134).unwrap();
    Connection::open(&backup)
        .unwrap()
        .execute(
            "INSERT INTO tickets (id, reference, title, status) VALUES ('old-ticket', 'T-QZ92', 'Saved before named migrations', 'Todo')",
            [],
        )
        .unwrap();

    let path = dir.path().join("restored.sqlite3");
    Workspace::restore(&path, &backup).unwrap();
    let workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.show_ticket("T-QZ92").unwrap().title,
        "Saved before named migrations"
    );
    assert!(matches!(
        workspace.inspect_backup(&backup).unwrap().check,
        BackupCheck::Valid {
            format_version: 134,
            ..
        }
    ));
    drop(workspace);

    let connection = Connection::open(path).unwrap();
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, FORMAT_VERSION);
    let hold_order_applied: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM workspace_migrations WHERE id = 'source.order-rate-limit-holds')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(hold_order_applied);
}

#[test]
fn an_unknown_named_migration_blocks_open_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("future.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, FORMAT_VERSION).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO workspace_migrations VALUES ('future.change')",
            [],
        )
        .unwrap();

    assert!(matches!(
        Workspace::open(&path),
        Err(ticketd_core::Error::UnknownWorkspaceMigration(id)) if id == "future.change"
    ));
    let destination = dir.path().join("destination.sqlite3");
    let workspace = Workspace::open(&destination).unwrap();
    assert!(matches!(
        workspace.inspect_backup(&path).unwrap().check,
        BackupCheck::NewerFormat { backup_version, supported_version }
            if backup_version == supported_version && i64::from(backup_version) == FORMAT_VERSION
    ));
    drop(workspace);
    let original = fs::read(&destination).unwrap();
    assert!(Workspace::restore(&destination, &path).is_err());
    assert_eq!(fs::read(&destination).unwrap(), original);
    assert!(matches!(
        Workspace::restore(&path, &destination),
        Err(ticketd_core::Error::UnknownWorkspaceMigration(_))
    ));
}

#[test]
fn restore_can_replace_a_workspace_with_a_damaged_migration_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("damaged.sqlite3");
    let replacement = dir.path().join("good.sqlite3");
    for database in [&path, &replacement] {
        ticketd_core::create_workspace_at_format_version(database, FORMAT_VERSION).unwrap();
    }
    Connection::open(&path)
        .unwrap()
        .execute("DROP TABLE workspace_migrations", [])
        .unwrap();

    assert!(Workspace::open(&path).is_err());
    Workspace::restore(&path, &replacement).unwrap();
    assert!(Workspace::open(&path).is_ok());
}

#[test]
fn a_failed_epoch_transition_keeps_a_pre_migration_safety_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 134).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(
        "CREATE TABLE workspace_migrations (unexpected INTEGER);
         INSERT INTO tickets (id, reference, title, status) VALUES ('kept-ticket', 'T-QZ93', 'Keep through failure', 'Todo');",
    ).unwrap();
    drop(connection);

    let Err(ticketd_core::Error::Migration { backup, .. }) = Workspace::open(&path) else {
        panic!("upgrade should fail and report its pre-migration backup");
    };
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        134
    );
    drop(connection);

    let backup = Connection::open(&backup).unwrap();
    let title: String = backup
        .query_row(
            "SELECT title FROM tickets WHERE id = 'kept-ticket'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(title, "Keep through failure");
}

/// Opens `path` and checks it ends at the current format with every column and the ledger
/// that format adds, whichever format it started from.
#[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
fn assert_upgrades_to_the_current_format(path: &Path) {
    drop(Workspace::open(path).unwrap());
    let connection = Connection::open(path).unwrap();
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, FORMAT_VERSION);
    assert_eq!(FORMAT_VERSION, 136);
    for (table, column) in [
        ("chats", "codex_account"),
        ("source_connection_status", "retry_attempt_at"),
        ("github_repository_status", "retry_attempt_at"),
        ("github_tracked_status", "retry_attempt_at"),
    ] {
        let present: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
                [table, column],
                |row| row.get(0),
            )
            .unwrap();
        assert!(present, "{table}.{column} is missing");
    }
    let ledger: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM workspace_migrations WHERE id = 'source.order-rate-limit-holds'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ledger, 1);
    let integrity: String = connection
        .pragma_query_value(None, "integrity_check", |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

#[test]
fn a_format_134_workspace_upgrades_to_the_current_format() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format-134.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 134).unwrap();
    assert_upgrades_to_the_current_format(&path);
}

#[test]
fn a_format_135_workspace_from_main_upgrades_to_the_current_format() {
    // Main's 135 added chats.codex_account and had no migration ledger.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main-135.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 135).unwrap();
    let connection = Connection::open(&path).unwrap();
    let ledger: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'workspace_migrations')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!ledger);
    drop(connection);
    assert_upgrades_to_the_current_format(&path);
}

#[test]
fn a_format_135_workspace_from_an_early_build_of_this_change_upgrades_to_the_current_format() {
    // That build numbered its epoch 135: ledger and retry columns, no chats.codex_account.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("early-135.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, FORMAT_VERSION).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("ALTER TABLE chats DROP COLUMN codex_account; PRAGMA user_version = 135;")
        .unwrap();
    drop(connection);
    assert_upgrades_to_the_current_format(&path);
}

fn index_columns(connection: &Connection, index_name: &str) -> rusqlite::Result<Vec<String>> {
    let mut statement =
        connection.prepare("SELECT name FROM pragma_index_info(?1) ORDER BY seqno")?;
    statement
        .query_map([index_name], |row| row.get::<_, String>(0))?
        .collect()
}

#[test]
fn older_workspace_upgrades_once_creating_chat_tools_and_evidence_indexes_and_preserving_data() {
    use std::cell::RefCell;
    use ticketd_core::UpgradeState;

    // Build a format-135 Workspace seeded with Chats, chat_tools, and evidence rows, then
    // also test a pre-index format-136 Workspace (with only `source.order-rate-limit-holds`).
    for pre_index_epoch in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pre-index.sqlite3");
        ticketd_core::create_workspace_at_format_version(&path, 135).unwrap();
        {
            let mut connection = Connection::open(&path).unwrap();
            let tx = connection.transaction().unwrap();
            if pre_index_epoch {
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS workspace_migrations (id TEXT NOT NULL PRIMARY KEY);
                     INSERT INTO workspace_migrations (id) VALUES ('source.order-rate-limit-holds');
                     ALTER TABLE source_connection_status ADD COLUMN retry_attempt_at TEXT;
                     ALTER TABLE github_repository_status ADD COLUMN retry_attempt_at TEXT;
                     ALTER TABLE github_tracked_status ADD COLUMN retry_attempt_at TEXT;
                     PRAGMA user_version = 136;",
                )
                .unwrap();
            }
            tx.execute(
                "INSERT INTO tickets (id, reference, title, status) VALUES ('t-1', 'T-UP1', 'Keep evidence', 'In progress')",
                [],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO chats (id, title, harness, execution_folder) VALUES ('c-1', 'Upgrade chat', 'claude-code', '/work/app')",
                [],
            )
            .unwrap();
            let tool_rows: i64 = if pre_index_epoch { 10_000 } else { 50 };
            let evidence_rows: i64 = if pre_index_epoch { 1_000 } else { 20 };
            for i in 0..tool_rows {
                tx.execute(
                    "INSERT INTO chat_tools (id, chat_id, position, turn_id, name, input, state, output, sub_agent_id)
                     VALUES (?1, 'c-1', ?2, NULL, 'Bash', '{\"cmd\":\"cargo test\"}', 'completed', 'ok', ?3)",
                    rusqlite::params![
                        format!("tool-{i}"),
                        i + 1,
                        (i % 2 == 0).then_some("sa-1"),
                    ],
                )
                .unwrap();
            }
            for i in 0..evidence_rows {
                tx.execute(
                    "INSERT INTO evidence (id, ticket_id, kind, name, value)
                     VALUES (?1, 't-1', ?2, ?3, ?4)",
                    rusqlite::params![
                        format!("ev-{i}"),
                        if i % 2 == 0 { "pull_request" } else { "commit" },
                        format!("item-{i}"),
                        if i % 2 == 0 {
                            format!("https://github.com/vantoan19/ticketd/pull/{i}")
                        } else {
                            format!("deadbeef{i:04}")
                        },
                    ],
                )
                .unwrap();
            }
            tx.commit().unwrap();
            // Confirm starting state: old 2-column chat_tools_chat and no evidence_ticket_kind.
            assert_eq!(
                index_columns(&connection, "chat_tools_chat").unwrap(),
                vec!["chat_id", "position"]
            );
            assert!(
                index_columns(&connection, "evidence_ticket_kind")
                    .unwrap()
                    .is_empty()
            );
        }

        // First open upgrades once and creates both indexes.
        let first_events = RefCell::new(Vec::new());
        let workspace = Workspace::open_observed(&path, &|state| {
            first_events.borrow_mut().push(state);
        })
        .unwrap();
        assert!(
            first_events
                .borrow()
                .iter()
                .any(|state| matches!(state, UpgradeState::Upgrading)),
            "expected first open (pre_index_epoch={pre_index_epoch}) to run upgrade, got {:?}",
            first_events.borrow()
        );
        assert!(
            first_events
                .borrow()
                .iter()
                .any(|state| matches!(state, UpgradeState::Done)),
            "expected first open to finish upgrade"
        );
        let expected_tools: i64 = if pre_index_epoch { 10_000 } else { 50 };
        let expected_evidence: i64 = if pre_index_epoch { 1_000 } else { 20 };
        assert_eq!(
            workspace.show_ticket("T-UP1").unwrap().title,
            "Keep evidence"
        );
        assert_eq!(
            i64::from(workspace.evidence_page("T-UP1", 50, 0).unwrap().total),
            expected_evidence
        );
        drop(workspace);

        let connection = Connection::open(&path).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, FORMAT_VERSION);
        assert_eq!(
            index_columns(&connection, "chat_tools_chat").unwrap(),
            vec!["chat_id", "position", "id", "sub_agent_id", "state"]
        );
        assert_eq!(
            index_columns(&connection, "evidence_ticket_kind").unwrap(),
            vec!["ticket_id", "kind"]
        );
        for migration_id in [
            "chats.cover-chat-tools-chat-index",
            "evidence.index-ticket-kind",
        ] {
            let applied: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM workspace_migrations WHERE id = ?1)",
                    [migration_id],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(applied, "migration {migration_id} should be recorded");
        }
        let tool_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM chat_tools WHERE chat_id = 'c-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tool_count, expected_tools);
        let evidence_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM evidence WHERE ticket_id = 't-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(evidence_count, expected_evidence);
        let integrity: String = connection
            .pragma_query_value(None, "integrity_check", |row| row.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        drop(connection);

        // Second open does NOT re-migrate.
        let second_events = RefCell::new(Vec::new());
        drop(
            Workspace::open_observed(&path, &|state| {
                second_events.borrow_mut().push(state);
            })
            .unwrap(),
        );
        assert!(
            second_events.borrow().is_empty(),
            "reopen should not re-migrate, got {:?}",
            second_events.borrow()
        );
    }
}

#[test]
fn rebuilding_automation_runs_keeps_all_five_states_and_existing_inbox_attention() {
    use ticketd_core::{
        AutomationDefinition, AutomationRunOwner, AutomationRunScope, AutomationRunStatus,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 135).unwrap();
    let database = Connection::open(&path).unwrap();
    database
        .execute_batch(
            "INSERT INTO tickets (id, reference, title, status)
         VALUES ('ticket', 'T-FX1', 'Review my ticket', 'Todo');
         INSERT INTO automations (id, name, definition) VALUES ('triage', 'Triage', '{}');
         INSERT INTO chats (id, title, harness, execution_folder, automation_run_id)
         VALUES ('active-chat', 'Active chat', 'codex', '/', 'running');",
        )
        .unwrap();
    let states = [
        ("queued", AutomationRunStatus::Queued),
        ("running", AutomationRunStatus::Running),
        ("completed", AutomationRunStatus::Completed),
        ("needs_attention", AutomationRunStatus::NeedsAttention),
        ("taken_over", AutomationRunStatus::TakenOver),
    ];
    let definition = serde_json::to_string(&AutomationDefinition {
        name: "Old Triage".into(),
        trigger: None,
        conditions: Vec::new(),
        steps: Vec::new(),
    })
    .unwrap();
    for (index, (id, _)) in states.iter().enumerate() {
        database.execute(
            "INSERT INTO automation_runs (rowid, id, automation_id, event_id, event, definition,
              status, reason, created_at, started_at, ended_at)
             VALUES (?1, ?2, 'triage', 0, 'null', ?3, ?2,
                     CASE WHEN ?2 = 'needs_attention' THEN 'Time limit' END,
                     '2026-12-27T00:00:00.000Z',
                     CASE WHEN ?2 <> 'queued' THEN '2026-12-27T00:00:01.000Z' END,
                     CASE WHEN ?2 NOT IN ('queued', 'running') THEN '2026-12-27T00:00:02.000Z' END)",
            rusqlite::params![10 + index * 10, id, definition],
        ).unwrap();
    }
    database.execute_batch(
        "UPDATE automation_runs SET ticket_id = 'ticket' WHERE id = 'needs_attention';
         INSERT INTO automation_run_steps (run_id, position, step_id, status, chat_id)
         VALUES ('running', 0, 'inspect', 'running', 'active-chat');
         INSERT INTO inbox_entries (person, ticket_id, kind, from_value, to_value, timestamp, editing_agent)
         VALUES ('local-person', 'ticket', 'automation_run', 'needs_attention', 'Time limit',
                 '2026-12-27T00:00:02.000Z', 'Triage');",
    ).unwrap();
    drop(database);

    let workspace = Workspace::open(&path).unwrap();
    let rows = workspace
        .automation_run_summaries(&AutomationRunScope::All, 10, 0)
        .unwrap();
    for (row, (id, status)) in rows.iter().zip(states.into_iter().rev()) {
        assert_eq!(
            (row.id.as_str(), row.status, row.automation_name.as_str()),
            (id, status, "Triage")
        );
        assert_eq!(
            workspace.automation_run_owner(id).unwrap(),
            AutomationRunOwner::Automation("triage".into())
        );
    }
    assert_eq!(rows.len(), 5);
    let running = workspace.automation_run("running").unwrap();
    assert_eq!(
        running.started_at.as_deref(),
        Some("2026-12-27T00:00:01.000Z")
    );
    assert_eq!(running.steps[0].chat_id.as_deref(), Some("active-chat"));
    assert!(running.steps[0].chat_owned);
    let inbox = workspace.inbox(10, 0).unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].from_value, "needs_attention");
    assert!(inbox[0].run_needs_you);
}
