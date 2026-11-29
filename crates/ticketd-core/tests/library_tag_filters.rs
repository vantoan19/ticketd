#![allow(clippy::unwrap_used)] // Setup failures fail the test.

use ticketd_core::{
    LibraryTagFilter, TagCollection, TicketTagGroupFilter, TicketTagMove, TicketTagMoveDestination,
    Workspace, WriteRequest,
};

fn put_uploads_on_same_day(workspace_path: &std::path::Path) {
    rusqlite::Connection::open(workspace_path)
        .unwrap()
        .execute(
            "UPDATE attachments SET added_at = '2026-01-15T12:00:00.000Z'",
            [],
        )
        .unwrap();
}

#[test]
fn document_filters_match_any_group_choice_and_every_ordinary_tag_before_paging() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let group = workspace
        .create_ticket_tag_group("Document kind", &["spec".into(), "guide".into()])
        .unwrap();
    let scope_change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.id.clone(),
            scope: [TagCollection::Tickets, TagCollection::Documents]
                .into_iter()
                .collect(),
        },
        tags: vec![],
    };
    let review = workspace.preview_ticket_tag_move(&scope_change).unwrap();
    workspace
        .write(
            Some("scope-document-kind"),
            WriteRequest::ApplyTicketTagMove {
                change: scope_change,
                basis: review.basis,
                choices: vec![],
            },
        )
        .unwrap();
    let spec_id = workspace
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "spec")
        .unwrap()
        .id;
    for (title, tags) in [
        ("Spec geometry", vec!["spec", "reader"]),
        ("Reviewed geometry", vec!["reader"]),
        ("Guide geometry", vec!["guide", "reader"]),
        ("Other geometry", vec![]),
    ] {
        let document = workspace.create_document(Some(title), "").unwrap();
        for tag in tags {
            workspace.set_document_tag(&document.id, tag, true).unwrap();
        }
        workspace.open_document(&document.id).unwrap();
    }
    let filter = LibraryTagFilter {
        tags: vec![" READER ".into()],
        tag_groups: vec![TicketTagGroupFilter {
            group_id: group.id,
            tag_ids: vec![spec_id],
            include_empty: true,
        }],
        ..Default::default()
    };
    let first = workspace
        .recent_documents_filtered(1, 0, false, &filter)
        .unwrap();
    let second = workspace
        .recent_documents_filtered(1, 1, false, &filter)
        .unwrap();
    assert_eq!(first[0].heading, "Reviewed geometry");
    assert_eq!(second[0].heading, "Spec geometry");
    let search = workspace
        .search_documents_filtered("geometry", 10, 0, false, &filter)
        .unwrap();
    assert_eq!(search.len(), 2);
    assert!(search.iter().any(|result| result.id == first[0].id));
    assert!(search.iter().any(|result| result.id == second[0].id));
    let untagged = workspace
        .search_documents_filtered(
            "",
            10,
            0,
            false,
            &LibraryTagFilter {
                untagged: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(untagged.len(), 1);
    assert_eq!(untagged[0].heading, "Other geometry");
}

#[test]
fn a_filtered_files_page_carries_a_whole_stack_and_keeps_the_base_page_offset() {
    use ticketd_core::{
        AttachmentBrowseType, AttachmentContactSheetSource, AttachmentStackScope, AttachmentState,
        Status, TicketPatch,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Release evidence").unwrap();
    let mut pictures = Vec::new();
    for name in [
        "one.png",
        "two.png",
        "three.png",
        "four.png",
        "notes.pdf",
        "leave-out.png",
    ] {
        let attachment = workspace
            .import_attachment_bytes(name, name, name.as_bytes(), |_, _| true)
            .unwrap();
        workspace
            .set_ticket_attachment(&ticket.reference, &attachment.id, true)
            .unwrap();
        if name != "leave-out.png" {
            workspace
                .set_attachment_tag(&attachment.id, "review", true)
                .unwrap();
        }
        if name.ends_with(".png") && name != "leave-out.png" {
            pictures.push(attachment.id);
        }
    }
    let extra = workspace
        .import_attachment_bytes("outside.png", "outside.png", b"outside", |_, _| true)
        .unwrap();
    workspace
        .set_attachment_tag(&extra.id, "review", true)
        .unwrap();
    put_uploads_on_same_day(&path);
    let file_type = AttachmentBrowseType::Pictures;
    let filter = LibraryTagFilter {
        tags: vec!["review".into()],
        ..Default::default()
    };
    let current = workspace
        .current_work_attachments_filtered(file_type, &filter)
        .unwrap();
    assert_eq!(
        (current.current, current.finished, current.unused),
        (4, 0, 1)
    );
    let search = workspace
        .search_files_filtered("Release", AttachmentState::All, 1, file_type, &filter)
        .unwrap();
    assert_eq!((search.names_count, search.work_count), (0, 4));
    let members = search.homes[0]
        .files
        .iter()
        .map(|row| row.attachment.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(members, pictures);
    let home = AttachmentContactSheetSource::Ticket(ticket.id);
    let sheet = workspace
        .attachment_contact_sheet_for_members(&home, &members)
        .unwrap();
    assert_eq!(
        sheet
            .into_iter()
            .map(|row| row.attachment.id)
            .collect::<Vec<_>>(),
        pictures
    );
    assert_eq!(workspace.attachment_contact_sheet(&home).unwrap().len(), 6);

    let first = workspace
        .attachment_stack_page(AttachmentStackScope::Recent, file_type, 1, 0, &filter)
        .unwrap();
    assert_eq!(first.rows.len(), 1);
    assert_eq!(first.rows[0].attachment.id, extra.id);
    let later = workspace
        .attachment_stack_page(
            AttachmentStackScope::Recent,
            file_type,
            1,
            first.next_offset.unwrap(),
            &filter,
        )
        .unwrap();
    assert_eq!(later.next_offset, None);
    assert_eq!(
        later
            .rows
            .into_iter()
            .map(|row| row.attachment.id)
            .collect::<Vec<_>>(),
        pictures.iter().rev().cloned().collect::<Vec<_>>()
    );

    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let finished = workspace
        .attachment_stack_page(AttachmentStackScope::Finished, file_type, 2, 0, &filter)
        .unwrap();
    assert_eq!(finished.rows.len(), 4);
    assert_eq!(finished.next_offset, None);
}

#[test]
fn stack_pages_keep_later_interleaved_matches_without_repeating_the_stack() {
    use ticketd_core::{AttachmentBrowseType, AttachmentStackScope, Status, TicketPatch};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let mut finished_ticket = |title| {
        let ticket = workspace.create_ticket(title).unwrap();
        workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(Status::Done),
                    ..Default::default()
                },
            )
            .unwrap();
        ticket.reference
    };
    let stack = finished_ticket("Stack");
    let other = finished_ticket("Other files");
    let mut flagged_file = |number, home: &str| {
        let name = format!("file-{number}.png");
        let file = workspace
            .import_attachment_bytes(&name, &name, name.as_bytes(), |_, _| true)
            .unwrap();
        workspace
            .set_ticket_attachment(home, &file.id, true)
            .unwrap();
        workspace
            .set_attachment_tag(&file.id, "review", true)
            .unwrap();
        file.id
    };

    let oldest = flagged_file(0, &other);
    let mut members = (1..4).map(|i| flagged_file(i, &stack)).collect::<Vec<_>>();
    let between = flagged_file(4, &other);
    members.extend((5..9).map(|i| flagged_file(i, &stack)));
    let newest = flagged_file(9, &other);
    put_uploads_on_same_day(&path);

    let filter = LibraryTagFilter {
        tags: vec!["review".into()],
        ..Default::default()
    };
    for scope in [AttachmentStackScope::Recent, AttachmentStackScope::Finished] {
        let read = |offset| {
            workspace
                .attachment_stack_page(scope, AttachmentBrowseType::Pictures, 2, offset, &filter)
                .unwrap()
        };
        let first = read(0);
        assert_eq!(first.next_offset, Some(2));
        let first_ids = first
            .rows
            .into_iter()
            .map(|row| row.attachment.id)
            .collect::<Vec<_>>();
        assert_eq!(
            first_ids,
            std::iter::once(newest.clone())
                .chain(members.iter().rev().cloned())
                .collect::<Vec<_>>()
        );
        let second = read(first.next_offset.unwrap());
        assert_eq!(
            second
                .rows
                .into_iter()
                .map(|row| row.attachment.id)
                .collect::<Vec<_>>(),
            [between.clone(), oldest.clone()]
        );
        assert_eq!(second.next_offset, None);
    }
}
