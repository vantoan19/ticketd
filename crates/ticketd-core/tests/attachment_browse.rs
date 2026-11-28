#![allow(clippy::unwrap_used)] // Setup failures fail the test.

use ticketd_core::{
    Attachment, AttachmentBrowseSort as Sort, AttachmentBrowseType as Type, Workspace,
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
    let zebra = import(&mut workspace, "Zebra.PDF", b"tiny");
    let apple = import(&mut workspace, "apple.txt", b"the largest file");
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
    assert_eq!(first(Sort::Largest, Type::All, 0), apple.id);
    assert_eq!(first(Sort::Name, Type::Pdfs, 0), middle.id);
    assert_eq!(first(Sort::Name, Type::Pdfs, 1), zebra.id);
}
