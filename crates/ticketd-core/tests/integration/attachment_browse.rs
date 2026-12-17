#![allow(clippy::unwrap_used)] // Setup failures fail the test.

use std::path::Path;
use ticketd_core::{
    Attachment, AttachmentBrowseSort as Sort, AttachmentBrowseType as Type, AttachmentState,
    Workspace,
};

fn import(workspace: &mut Workspace, name: &str, bytes: &[u8]) -> Attachment {
    workspace
        .import_attachment_bytes(name, name, bytes, |_, _| true)
        .unwrap()
}

fn workspace_with_abandoned_upload(directory: &Path) -> Workspace {
    let path = directory.join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let faults = rusqlite::Connection::open(&path).unwrap();
    faults
        .execute_batch(
            "CREATE TRIGGER fail_upload BEFORE INSERT ON attachments
             BEGIN SELECT RAISE(ABORT, 'failed metadata save'); END;",
        )
        .unwrap();
    assert!(
        workspace
            .import_attachment_bytes("abandoned", "Recovered.pdf", b"report", |_, _| true)
            .is_err()
    );
    faults.execute_batch("DROP TRIGGER fail_upload;").unwrap();
    workspace
}

#[test]
fn recent_recovers_a_completed_upload_before_browsing() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = workspace_with_abandoned_upload(dir.path());

    let rows = workspace
        .browse_attachments(Type::Pdfs, Sort::Added, false, 10, 0)
        .unwrap();

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].attachment.original_filename, "Recovered.pdf");
}

#[test]
fn type_totals_recover_a_completed_upload_before_counting() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = workspace_with_abandoned_upload(dir.path());

    let counts = workspace.attachment_browse_counts(false).unwrap();

    assert_eq!(counts.all, 1);
    assert_eq!(counts.pdfs, 1);
    assert_eq!(counts.quarantined, 0);
}

#[test]
fn current_work_recovers_a_completed_upload_in_its_unused_total() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = workspace_with_abandoned_upload(dir.path());

    let work = workspace.current_work_attachments().unwrap();

    assert_eq!((work.current, work.finished, work.unused), (0, 0, 1));
}

#[test]
fn unused_files_recovers_a_completed_upload_before_paging() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = workspace_with_abandoned_upload(dir.path());

    let rows = workspace.unused_attachments_page(10, 0).unwrap();

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].attachment.original_filename, "Recovered.pdf");
}

#[test]
fn files_search_recovers_a_completed_upload_before_matching_names() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = workspace_with_abandoned_upload(dir.path());

    let matches = workspace
        .search_files("Recovered", AttachmentState::All, 10)
        .unwrap();

    assert_eq!(matches.names_count, 1);
    assert_eq!(
        matches.names[0].attachment.original_filename,
        "Recovered.pdf"
    );
}

#[test]
fn recent_pages_use_the_chosen_order_and_filter_before_paging() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let largest = import(&mut workspace, "Largest.mp4", b"the largest file");
    let zebra = import(&mut workspace, "Zebra.PDF", b"tiny");
    let apple = import(&mut workspace, "apple.txt", b"medium");
    let middle = import(&mut workspace, "Middle.pdf", b"second largest");
    let isolated = import(&mut workspace, "Isolated.pdf", b"quarantine me");
    workspace.quarantine_attachment(&isolated.id).unwrap();

    let device = workspace.attachment_workspace_id().unwrap();
    workspace
        .record_attachment_open(&device, &zebra.id)
        .unwrap();

    let first = |sort, file_type, offset| {
        workspace
            .browse_attachments(file_type, sort, false, 1, offset)
            .unwrap()
            .remove(0)
            .attachment
            .id
    };
    assert_eq!(first(Sort::Added, Type::All, 0), middle.id);
    assert_eq!(first(Sort::Opened, Type::All, 0), zebra.id);
    assert_eq!(first(Sort::Name, Type::All, 0), apple.id);
    assert_eq!(first(Sort::Largest, Type::All, 0), largest.id);
    assert_eq!(first(Sort::Name, Type::Pdfs, 0), middle.id);
    assert_eq!(first(Sort::Name, Type::Pdfs, 1), zebra.id);
}

#[test]
fn type_totals_count_active_files_and_quarantine_separately() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let html = import(&mut workspace, "Widget.HTML", b"report");
    let json = import(&mut workspace, "Trace.json", b"text");
    let pdf = import(&mut workspace, "closed.pdf", b"quarantine");
    import(&mut workspace, "notes.mp3", b"audio");
    workspace.quarantine_attachment(&pdf.id).unwrap();

    let counts = workspace.attachment_browse_counts(false).unwrap();
    assert_eq!(counts.all, 3);
    assert_eq!(counts.reports, 1);
    assert_eq!(counts.text, 1);
    assert_eq!(counts.pdfs, 0);
    assert_eq!(counts.quarantined, 1);
    let quarantine = workspace.attachment_browse_counts(true).unwrap();
    assert_eq!(quarantine.all, 1);
    assert_eq!(quarantine.pdfs, 1);
    assert_eq!(quarantine.quarantined, 1);

    let ticket = workspace.create_ticket("Current work").unwrap();
    workspace
        .set_ticket_attachment(&ticket.reference, &html.id, true)
        .unwrap();
    let work = workspace
        .current_work_attachments_of_type(Type::Reports)
        .unwrap();
    assert_eq!((work.current, work.finished, work.unused), (1, 0, 0));
    let matches = workspace
        .search_files_of_type("Current work", AttachmentState::All, 50, Type::Reports)
        .unwrap();
    assert_eq!(matches.work_count, 1);
    assert_eq!(matches.homes[0].files[0].attachment.id, html.id);
    let matches = workspace
        .search_files_of_type("Current work", AttachmentState::All, 50, Type::Text)
        .unwrap();
    assert_eq!(matches.work_count, 0);
    let work = workspace
        .current_work_attachments_of_type(Type::Text)
        .unwrap();
    assert_eq!((work.current, work.finished, work.unused), (0, 0, 1));
    assert_eq!(
        workspace
            .unused_attachments_page_of_type(Type::Text, 1, 0)
            .unwrap()[0]
            .attachment
            .id,
        json.id
    );
    assert_eq!(
        workspace
            .browse_attachments(Type::Pdfs, Sort::Added, true, 1, 0)
            .unwrap()[0]
            .attachment
            .id,
        pdf.id
    );
}

#[test]
fn active_browse_rows_report_missing_and_short_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let intact = import(&mut workspace, "Intact.log", b"intact");
    let missing = import(&mut workspace, "Missing.log", b"gone");
    let short = import(&mut workspace, "Short.log", b"truncated");
    let ticket = workspace.create_ticket("Current work").unwrap();
    workspace
        .set_ticket_attachment(&ticket.reference, &missing.id, true)
        .unwrap();
    let snapshots = dir.path().join("workspace.sqlite3.attachments");
    std::fs::remove_file(snapshots.join(&missing.locator)).unwrap();
    std::fs::write(snapshots.join(&short.locator), b"short").unwrap();

    let recent = workspace
        .browse_attachments(Type::All, Sort::Name, false, 50, 0)
        .unwrap();
    assert_eq!(
        recent
            .iter()
            .map(|row| (row.attachment.id.as_str(), row.missing))
            .collect::<Vec<_>>(),
        [
            (intact.id.as_str(), false),
            (missing.id.as_str(), true),
            (short.id.as_str(), true)
        ]
    );
    let work = workspace.current_work_attachments().unwrap();
    assert!(work.groups[0].files[0].missing);
    let search = workspace
        .search_files("Short", AttachmentState::All, 50)
        .unwrap();
    assert!(search.names[0].missing);
}

#[test]
fn pdf_page_counts_are_remembered_for_one_local_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let known = import(&mut workspace, "Known.pdf", b"pdf preview input");
    let unknown = import(&mut workspace, "Unread.pdf", b"other");
    let ticket = workspace.create_ticket("Reports").unwrap();
    workspace
        .set_ticket_attachment(&ticket.reference, &known.id, true)
        .unwrap();
    let device = workspace.attachment_workspace_id().unwrap();

    assert!(
        workspace
            .browse_attachments(Type::Pdfs, Sort::Name, false, 50, 0)
            .unwrap()
            .iter()
            .all(|row| row.pdf_pages.is_none())
    );
    workspace
        .record_attachment_pdf_pages("another-workspace", &unknown.id, 40)
        .unwrap();
    let previous_token = workspace.change_token().unwrap();
    workspace
        .record_attachment_pdf_pages(&device, &known.id, 25)
        .unwrap();
    let learned_token = workspace.change_token().unwrap();
    assert!(learned_token > previous_token);
    workspace
        .record_attachment_pdf_pages(&device, &known.id, 25)
        .unwrap();
    assert_eq!(workspace.change_token().unwrap(), learned_token);
    drop(workspace);

    let workspace = Workspace::open(&path).unwrap();
    let rows = workspace
        .browse_attachments(Type::Pdfs, Sort::Name, false, 50, 0)
        .unwrap();
    assert_eq!(rows[0].pdf_pages, Some(25));
    assert_eq!(rows[1].pdf_pages, None);
    assert_eq!(
        workspace.current_work_attachments().unwrap().groups[0].files[0].pdf_pages,
        Some(25)
    );
    assert_eq!(
        workspace
            .search_files("Known", AttachmentState::All, 50)
            .unwrap()
            .names[0]
            .pdf_pages,
        Some(25)
    );
}

#[test]
fn file_rows_keep_tags_through_reuse_rename_and_quarantine() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = import(&mut workspace, "Release.txt", b"approved");
    let first = workspace.create_ticket("Prepare release").unwrap();
    let second = workspace.create_ticket("Share release").unwrap();

    workspace
        .set_attachment_tag(&file.id, "review", true)
        .unwrap();
    workspace
        .set_attachment_tag(&file.id, "ship \"today\"", true)
        .unwrap();
    let tags = ["review", "ship \"today\""];
    assert_eq!(
        workspace.unused_attachments_page(10, 0).unwrap()[0].tags,
        tags
    );

    for ticket in [&first, &second] {
        workspace
            .set_ticket_attachment(&ticket.reference, &file.id, true)
            .unwrap();
    }
    assert_eq!(
        workspace.current_work_attachments().unwrap().groups[0].files[0].tags,
        tags
    );
    workspace
        .set_ticket_attachment(&first.reference, &file.id, false)
        .unwrap();
    workspace
        .rename_attachment(&file.id, "Announcement")
        .unwrap();
    assert_eq!(
        workspace.attachment_home_set(&file.id).unwrap()[0].tags,
        tags
    );
    assert_eq!(
        workspace
            .search_files("Announcement", AttachmentState::All, 10)
            .unwrap()
            .names[0]
            .tags,
        tags
    );

    workspace
        .set_ticket_attachment(&second.reference, &file.id, false)
        .unwrap();
    workspace.quarantine_attachment(&file.id).unwrap();
    assert_eq!(
        workspace
            .browse_attachments(Type::All, Sort::Added, true, 10, 0)
            .unwrap()[0]
            .tags,
        tags
    );
    assert_eq!(
        workspace
            .search_attachments(&ticketd_core::AttachmentQuery {
                state: AttachmentState::Quarantined,
                ..Default::default()
            })
            .unwrap()[0]
            .tags,
        tags
    );

    workspace.restore_attachment(&file.id).unwrap();
    let revision = workspace
        .import_attachment_bytes("new-revision", "Release.txt", b"revised", |_, _| true)
        .unwrap();
    let rows = workspace
        .browse_attachments(Type::All, Sort::Added, false, 10, 0)
        .unwrap();
    assert_eq!(rows[0].attachment.id, revision.id);
    assert!(rows[0].tags.is_empty());
    assert_eq!(rows[1].attachment.id, file.id);
    assert_eq!(rows[1].tags, tags);
}

#[test]
fn reading_a_recorded_file_ignores_another_upload_folder_without_a_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = import(&mut workspace, "Recorded.txt", b"recorded");
    let damaged = dir
        .path()
        .join("workspace.sqlite3.attachments")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(damaged.join("bytes")).unwrap();

    assert_eq!(workspace.attachment(&file.id).unwrap().id, file.id);
}

#[test]
fn reading_an_upload_that_was_saved_but_never_recorded_finds_it_by_its_id() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = workspace_with_abandoned_upload(dir.path());
    let id = std::fs::read_dir(dir.path().join("workspace.sqlite3.attachments"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .find(|name| uuid::Uuid::parse_str(name).is_ok())
        .unwrap();

    assert_eq!(
        workspace.attachment(&id).unwrap().original_filename,
        "Recovered.pdf"
    );
}
