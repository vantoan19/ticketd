#![allow(clippy::unwrap_used)] // Setup failures fail the test.

use ticketd_core::{
    Attachment, AttachmentBrowseSort as Sort, AttachmentBrowseType as Type, AttachmentState,
    Workspace,
};

fn import(workspace: &mut Workspace, name: &str, bytes: &[u8]) -> Attachment {
    workspace
        .import_attachment_bytes(name, name, bytes, |_, _| true)
        .unwrap()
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
