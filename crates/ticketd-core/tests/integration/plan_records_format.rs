#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Format step 128 adds the Plan record tables without touching an existing row.

use rusqlite::Connection;
use ticketd_core::{BackupCheck, FORMAT_VERSION, Workspace};

const SEEDED: [&str; 8] = [
    "tickets",
    "activities",
    "evidence",
    "attachments",
    "ticket_attachments",
    "documents",
    "plans",
    "entities",
];

/// Every row of `table`, over the columns it had before the upgrade, as text.
fn dump(connection: &Connection, table: &str, columns: &[String]) -> Vec<String> {
    let select = columns
        .iter()
        .map(|column| format!("quote(\"{column}\")"))
        .collect::<Vec<_>>()
        .join(" || '|' || ");
    let mut statement = connection
        .prepare(&format!("SELECT {select} FROM {table} ORDER BY rowid"))
        .unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn columns(connection: &Connection, table: &str) -> Vec<String> {
    let mut statement = connection
        .prepare("SELECT name FROM pragma_table_info(?1)")
        .unwrap();
    statement
        .query_map([table], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn evidence_ids_survive_upgrade_and_oldest_legacy_duplicate_is_updated() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 130).unwrap();
    let old = Connection::open(&path).unwrap();
    old.execute_batch(
        "INSERT INTO tickets (id, reference, title, status) VALUES ('t1', 'T-1', 'Ticket', 'Todo');
         INSERT INTO plans (id, name) VALUES ('p1', 'Plan');
         INSERT INTO evidence (id, ticket_id, kind, name, value) VALUES
            ('ticket-old', 't1', 'commit', 'revision', 'abc'),
            ('ticket-new', 't1', 'commit', 'revision', 'def'),
            ('ticket-branch', 't1', 'branch', 'revision', 'main');
         INSERT INTO plan_evidence (id, plan_id, kind, name, value) VALUES
            ('plan-old', 'p1', 'commit', 'revision', '123'),
            ('plan-new', 'p1', 'commit', 'revision', '456');",
    )
    .unwrap();
    drop(old);
    let mut workspace = Workspace::open(&path).unwrap();
    let input = |value: &str| ticketd_core::EvidenceInput {
        kind: ticketd_core::EvidenceKind::Commit,
        name: "revision".into(),
        value: value.into(),
        editing_agent: None,
    };
    for (updated, id, previous) in [
        (
            workspace.add_evidence("T-1", input("ghi")).unwrap(),
            "ticket-old",
            "abc",
        ),
        (
            workspace.add_plan_evidence("p1", input("789")).unwrap(),
            "plan-old",
            "123",
        ),
    ] {
        assert_eq!(updated.id, id);
        assert_eq!(updated.versions[0].value, previous);
    }
    let ticket = workspace.evidence("T-1", 10, 0).unwrap();
    assert_eq!(ticket[1].id, "ticket-new");
    assert_eq!(ticket[1].value, "def");
    assert_eq!(ticket[2].id, "ticket-branch");
    assert_eq!(ticket[2].value, "main");
    let plan = workspace
        .edit_plan_evidence("p1", "plan-new", input("000"))
        .unwrap();
    assert_eq!(plan.id, "plan-new");
    assert_eq!(plan.versions[0].value, "456");
}

#[test]
fn upgrading_from_127_keeps_every_row_and_starts_the_plan_tables_empty() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 127).unwrap();
    let bytes = directory
        .path()
        .join("workspace.sqlite3.attachments/f1/bytes/file.txt");
    std::fs::create_dir_all(bytes.parent().unwrap()).unwrap();
    std::fs::write(&bytes, b"abc").unwrap();
    let old = Connection::open(&path).unwrap();
    old.execute_batch(
        "INSERT INTO tickets (id, reference, title, status) VALUES ('t1', 'T-1', 'Ticket', 'Todo');
         INSERT INTO entities (id, kind) VALUES ('d1', 'document');
         INSERT INTO documents (id, body) VALUES ('d1', 'Spec body');
         INSERT INTO entities (id, kind) VALUES ('d2', 'document');
         INSERT INTO activities (id, ticket_id, brief) VALUES ('a1', 't1', 'Progress');
         INSERT INTO documents (id, body, originating_activity_id) VALUES ('d2', 'Details', 'a1');
         UPDATE activities SET supporting_document_id = 'd2' WHERE id = 'a1';
         INSERT INTO evidence (id, ticket_id, kind, name, value) VALUES ('e1', 't1', 'branch', 'branch', 'feat/x');
         INSERT INTO attachments (id, display_name, original_filename, size_bytes, kind, locator)
           VALUES ('f1', 'File', 'file.txt', 3, 'local_snapshot', 'f1/bytes/file.txt');
         INSERT INTO ticket_attachments (ticket_id, attachment_id) VALUES ('t1', 'f1');
         INSERT INTO plans (id, name, spec_document_id) VALUES ('p1', 'Plan', 'd1');
         INSERT INTO plan_documents (plan_id, document_id) VALUES ('p1', 'd1');",
    )
    .unwrap();
    let before: Vec<_> = SEEDED
        .iter()
        .map(|table| {
            let columns = columns(&old, table);
            (*table, dump(&old, table, &columns), columns)
        })
        .collect();
    drop(old);

    drop(Workspace::open(&path).unwrap());

    let upgraded = Connection::open(&path).unwrap();
    let version: i64 = upgraded
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, FORMAT_VERSION);
    for (table, rows, columns) in &before {
        assert_eq!(
            &dump(&upgraded, table, columns),
            rows,
            "{table} is unchanged"
        );
    }
    for table in [
        "plan_updates",
        "plan_evidence",
        "plan_events",
        "plan_attachments",
        "plan_update_reads",
    ] {
        let rows: i64 = upgraded
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table} starts empty");
    }
}

#[test]
fn a_fresh_workspace_has_the_plan_schema() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let connection = Connection::open(&path).unwrap();
    for table in [
        "plan_updates",
        "plan_evidence",
        "plan_events",
        "plan_attachments",
        "plan_update_reads",
    ] {
        assert!(
            !columns(&connection, table).is_empty(),
            "{table} is missing"
        );
    }
    assert!(columns(&connection, "documents").contains(&"originating_plan_update_id".to_owned()));
    let trigger: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'embedded_plan_update_delete')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(trigger);
    // The four synced tables are captured; the device-local read marker is not.
    for table in [
        "plan_updates",
        "plan_evidence",
        "plan_events",
        "plan_attachments",
    ] {
        let captured: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = ?1)",
                [format!("sync_capture_{table}_insert")],
                |row| row.get(0),
            )
            .unwrap();
        assert!(captured, "{table} is captured for sync");
    }
    let read_marker: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name LIKE '%plan_update_reads%')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        !read_marker,
        "plan_update_reads has no change or capture trigger"
    );
}

#[test]
fn a_backup_taken_at_128_validates() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Plan").unwrap();
    workspace
        .add_plan_update(&plan.id, "Started", None, None, None)
        .unwrap();
    let backup = directory.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let inspection = workspace.inspect_backup(&backup).unwrap();
    assert!(matches!(inspection.check, BackupCheck::Valid { .. }));
}
