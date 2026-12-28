//! Connected status through the shared Workspace API and controlled storage.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use std::cell::Cell;

use rusqlite::{
    StatementStatus,
    trace::{TraceEvent, TraceEventCodes},
};

use super::{S3Binding, SyncConnection, SyncProvider, SyncStatus, Workspace};
use crate::sync::remote::{FakeRemote, RemoteCapabilities};

const PROVIDERS: [SyncProvider; 2] = [SyncProvider::GoogleDrive, SyncProvider::S3];

fn connected(provider: SyncProvider) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let remote = FakeRemote::new();
    match provider {
        SyncProvider::GoogleDrive => {
            workspace
                .sync_connect("fixture-drive", "fixture@example.invalid")
                .unwrap();
        }
        SyncProvider::S3 => {
            remote.set_capabilities(RemoteCapabilities {
                conditional_writes: true,
                keeps_revisions: true,
            });
            workspace
                .sync_connect_s3(
                    &S3Binding {
                        bucket: "status-fixture".into(),
                        prefix: "status/".into(),
                        profile: "fixture".into(),
                        aws_cli_path: None,
                        endpoint: None,
                    },
                    "arn:aws:sts::123456789012:assumed-role/Fixture/status",
                )
                .unwrap();
        }
    }
    workspace
        .sync_upload_workspace(&remote, "Status fixture")
        .unwrap();
    assert_eq!(workspace.sync_now(&remote).unwrap().recovery, None);
    (dir, workspace)
}

#[derive(Clone, Copy, Default)]
struct StatusWork {
    rows: usize,
    vm_steps: i32,
}

thread_local! {
    static WORK: Cell<StatusWork> = const { Cell::new(StatusWork { rows: 0, vm_steps: 0 }) };
}

fn count_work(event: TraceEvent<'_>) {
    WORK.with(|work| {
        let mut counts = work.get();
        match event {
            TraceEvent::Row(_) => counts.rows += 1,
            TraceEvent::Profile(statement, _) => {
                counts.vm_steps += statement.get_status(StatementStatus::VmStep);
            }
            _ => {}
        }
        work.set(counts);
    });
}

fn measured_status(workspace: &Workspace) -> (SyncStatus, StatusWork) {
    WORK.with(|work| work.set(StatusWork::default()));
    workspace.connection.trace_v2(
        TraceEventCodes::SQLITE_TRACE_ROW | TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(count_work),
    );
    let status = workspace.sync_status();
    workspace
        .connection
        .trace_v2(TraceEventCodes::empty(), None);
    (status.unwrap(), WORK.with(Cell::get))
}

#[test]
fn clean_status_reads_stay_small_with_many_upload_receipts() {
    let (_dir, workspace) = connected(SyncProvider::GoogleDrive);
    let (empty, empty_work) = measured_status(&workspace);

    // Seed the local catalog and receipts after uploads have cleared their dirty marks.
    workspace
        .connection
        .execute_batch(
            "WITH RECURSIVE files(i) AS (
                SELECT 1 UNION ALL SELECT i + 1 FROM files WHERE i < 1000
             ), fixtures(id) AS (
                SELECT printf('00000000-0000-4000-8000-%012d', i) FROM files
             )
             INSERT INTO attachments
                (id, display_name, original_filename, size_bytes, kind, locator)
             SELECT id, 'uploaded.txt', 'uploaded.txt', 5, 'local_snapshot',
                    id || '/bytes/uploaded.txt'
             FROM fixtures;
             INSERT INTO sync_attachments (id, sha256, version, state)
             SELECT id, printf('%064d', rowid), 'uploaded', 'downloaded' FROM attachments;
             DELETE FROM sync_dirty WHERE kind = 'attachment';",
        )
        .unwrap();

    let (populated, populated_work) = measured_status(&workspace);
    assert_eq!(populated, empty);
    assert!(
        populated_work.vm_steps <= empty_work.vm_steps + 20_000,
        "{} VM steps against {} for the empty Workspace",
        populated_work.vm_steps,
        empty_work.vm_steps
    );
}

#[test]
fn connected_status_counts_all_files_and_reads_only_the_names_that_fit() {
    for provider in PROVIDERS {
        let (_dir, mut workspace) = connected(provider);
        // Tickets display ahead of Attachments even when captured later.
        let mut next = 0;
        for file_count in [49, 50, 51] {
            for index in next..file_count {
                workspace
                    .import_attachment_bytes(
                        &format!("request-{index}"),
                        &format!("attachment-{index}.txt"),
                        b"bytes",
                        |_, _| true,
                    )
                    .unwrap();
            }
            next = file_count;

            let (status, work) = measured_status(&workspace);
            assert_eq!(status.connection, SyncConnection::Connected);
            assert_eq!(status.provider, provider);
            // Every File adds a pending Attachment and an unnamed record origin.
            assert_eq!(status.pending_total, 2 * file_count as u64);
            assert_eq!(status.pending_uploads.len(), file_count.min(50));
            for (index, item) in status.pending_uploads.iter().enumerate() {
                assert_eq!(item.title, format!("attachment-{index}.txt"));
                assert_eq!(item.size_bytes, Some(5));
            }
            assert!(
                work.rows <= 60,
                "{provider:?}: materialized {} status rows",
                work.rows
            );
        }

        let ticket = workspace.create_ticket("Ticket before files").unwrap();
        let (status, work) = measured_status(&workspace);
        assert_eq!(status.pending_total, 103);
        assert_eq!(status.pending_uploads.len(), 50);
        assert_eq!(status.pending_uploads[0].id, ticket.id);
        assert_eq!(status.pending_uploads[49].title, "attachment-48.txt");
        assert!(
            work.rows <= 60,
            "{provider:?}: materialized {} status rows",
            work.rows
        );
    }
}

#[test]
fn connected_status_keeps_exact_record_totals_at_the_page_boundary() {
    for provider in PROVIDERS {
        let (_dir, mut workspace) = connected(provider);
        let mut expected = Vec::new();
        let mut measure_records = |count| {
            while expected.len() < count {
                let ticket = workspace
                    .create_ticket(&format!("Ticket {}", expected.len()))
                    .unwrap();
                expected.push(ticket.id);
            }
            let (status, work) = measured_status(&workspace);
            assert_eq!(status.pending_total, count as u64);
            assert_eq!(
                status
                    .pending_uploads
                    .iter()
                    .map(|item| &item.id)
                    .collect::<Vec<_>>(),
                expected.iter().take(50).collect::<Vec<_>>()
            );
            (status.pending_uploads, work.rows)
        };
        measure_records(49);
        let (full_page, full_page_rows) = measure_records(50);
        let record_count = 500;
        for count in [51, record_count] {
            let (page, rows) = measure_records(count);
            assert_eq!(page, full_page);
            assert_eq!(
                rows, full_page_rows,
                "{provider:?}: {count} pending records"
            );
        }

        // A full records page still counts Files and their origins without reading names.
        let file_count = 32;
        for index in 0..file_count {
            workspace
                .import_attachment_bytes(
                    &format!("file-after-records-{index}"),
                    &format!("file-{index}.txt"),
                    b"bytes",
                    |_, _| true,
                )
                .unwrap();
        }
        let (status, work) = measured_status(&workspace);
        assert_eq!(status.pending_total, record_count as u64 + 2 * file_count);
        assert_eq!(status.pending_uploads, full_page);
        assert_eq!(work.rows, full_page_rows, "{provider:?}: pending Files");
    }
}
