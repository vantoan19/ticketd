#![allow(clippy::unwrap_used)] // Setup failures fail the test.

use ticketd_core::{
    Attachment, AttachmentBrowseType, AttachmentContactSheetSource, AttachmentHome,
    LibraryTagFilter, Status, TicketPatch, Workspace,
};

use crate::support::old_workspace;

fn import(workspace: &mut Workspace, name: &str, bytes: &[u8]) -> Attachment {
    workspace
        .import_attachment_bytes(name, name, bytes, |_, _| true)
        .unwrap()
}

#[test]
fn opening_one_file_is_remembered_only_on_this_computer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Review the release").unwrap();
    let first = import(&mut workspace, "results.png", b"first");
    let second = import(&mut workspace, "followup.png", b"second");
    for file in [&first, &second] {
        workspace
            .set_ticket_attachment(&ticket.reference, &file.id, true)
            .unwrap();
    }

    let before = workspace.current_work_attachments().unwrap();
    assert!(before.groups[0].files.iter().all(|file| !file.opened));
    let token = workspace.change_token().unwrap();
    let exported = workspace.export().unwrap();
    let device = workspace.attachment_workspace_id().unwrap();
    let opened_at = workspace
        .record_attachment_open(&device, &first.id)
        .unwrap();
    assert_eq!(workspace.change_token().unwrap(), token);
    assert_eq!(workspace.export().unwrap(), exported);
    drop(workspace);

    let workspace = Workspace::open(&path).unwrap();
    let work = workspace.current_work_attachments().unwrap();
    let rows = &work.groups[0].files;
    assert_eq!(rows[0].attachment.id, first.id);
    assert!(rows[0].opened);
    assert_eq!(rows[0].last_opened_at.as_deref(), Some(opened_at.as_str()));
    assert_eq!(rows[1].attachment.id, second.id);
    assert!(!rows[1].opened);
    assert_eq!(rows[1].last_opened_at, None);
}

#[test]
fn a_file_from_before_open_history_starts_unread_and_can_be_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let id = old_workspace::workspace_with_attachment(&path, 105, "existing.txt", b"contents");
    let mut workspace = Workspace::open(&path).unwrap();
    let device = workspace.attachment_workspace_id().unwrap();
    let row = &workspace.unused_attachments_page(1, 0).unwrap()[0];
    assert_eq!(row.attachment.id, id);
    assert!(!row.opened);

    assert!(
        workspace
            .record_attachment_open("another-workspace", &id)
            .is_err()
    );
    assert!(!workspace.unused_attachments_page(1, 0).unwrap()[0].opened);

    workspace.record_attachment_open(&device, &id).unwrap();
    assert!(workspace.unused_attachments_page(1, 0).unwrap()[0].opened);
}

#[test]
fn file_rows_read_their_family_and_size_without_opening_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Review the release").unwrap();
    let screenshot = import(&mut workspace, "results.PNG", b"screenshot");
    workspace
        .set_ticket_attachment(&ticket.reference, &screenshot.id, true)
        .unwrap();
    std::fs::remove_file(workspace.attachment_open_path(&screenshot.id).unwrap()).unwrap();
    let archive = import(&mut workspace, "build.zip", b"archive");
    let pdf = import(&mut workspace, "report.pdf", b"report");

    let current = workspace.current_work_attachments().unwrap();
    let current_row = &current.groups[0].files[0];
    assert_eq!(current_row.attachment.size_bytes, Some(10));
    assert_eq!(
        serde_json::to_value(current_row).unwrap()["family"],
        "image"
    );

    let unused = workspace.unused_attachments_page(2, 0).unwrap();
    assert_eq!(unused[0].attachment.id, pdf.id);
    assert_eq!(unused[0].attachment.size_bytes, Some(6));
    assert_eq!(serde_json::to_value(&unused[0]).unwrap()["family"], "pdf");
    assert_eq!(unused[1].attachment.id, archive.id);
    assert_eq!(unused[1].attachment.size_bytes, Some(7));
    assert_eq!(
        serde_json::to_value(&unused[1]).unwrap()["family"],
        "archive"
    );
}

#[test]
fn files_of_current_work_follow_plans_and_cluster_in_their_homes_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let older_plan = workspace.create_plan("Older plan").unwrap();
    let newer_plan = workspace.create_plan("Newer plan").unwrap();

    let oldest = import(&mut workspace, "oldest.log", b"1");
    let older_ticket = workspace.create_ticket("Older ticket").unwrap();
    workspace
        .set_plan(&older_ticket.reference, Some(&older_plan.id), None)
        .unwrap();
    workspace
        .set_ticket_attachment(&older_ticket.reference, &oldest.id, true)
        .unwrap();

    let done = workspace.create_ticket("Done in an Active Plan").unwrap();
    workspace
        .change_ticket(
            &done.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .set_plan(&done.reference, Some(&newer_plan.id), None)
        .unwrap();
    let older = import(&mut workspace, "older.txt", b"2");
    workspace
        .set_ticket_attachment(&done.reference, &older.id, true)
        .unwrap();

    let document = workspace.create_document(Some("Plan spec"), "").unwrap();
    workspace
        .set_plan_spec(&newer_plan.id, Some(&document.id))
        .unwrap();
    let first = import(&mut workspace, "baseline.png", b"3");
    let second = import(&mut workspace, "revision.png", b"4");
    let mut shown = [&first, &second];
    // Reverse the order of the indexed destinations to verify Markdown reading order.
    shown.sort_by(|left, right| right.id.cmp(&left.id));
    let body = shown
        .iter()
        .enumerate()
        .map(|(i, file)| {
            format!(
                "[File {i}][{i}]\n\n[{i}]: {}",
                workspace.attachment_uri(&file.id).unwrap()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    workspace
        .change_document(
            &document.id,
            ticketd_core::DocumentPatch {
                body: Some(body),
                ..Default::default()
            },
        )
        .unwrap();
    let newer = import(&mut workspace, "newer.zip", b"5");
    workspace
        .set_ticket_attachment(&done.reference, &newer.id, true)
        .unwrap();

    let open = workspace.create_ticket("Open ticket").unwrap();
    let linked_doc = workspace.create_document(Some("Linked notes"), "").unwrap();
    workspace
        .set_ticket_document(&open.reference, &linked_doc.id, true)
        .unwrap();
    let linked = import(&mut workspace, "linked.txt", b"6");
    let linked_uri = workspace.attachment_uri(&linked.id).unwrap();
    workspace
        .change_document(
            &linked_doc.id,
            ticketd_core::DocumentPatch {
                body: Some(format!("[File]({linked_uri})")),
                ..Default::default()
            },
        )
        .unwrap();
    let unplanned = import(&mut workspace, "unplanned.txt", b"7");
    workspace
        .set_ticket_attachment(&open.reference, &unplanned.id, true)
        .unwrap();
    // Finishing a ticket outside an Active Plan moves its file to Finished work.
    let closed = workspace.create_ticket("Finished ticket").unwrap();
    workspace
        .change_ticket(
            &closed.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let finished = import(&mut workspace, "finished.txt", b"8");
    workspace
        .set_ticket_attachment(&closed.reference, &finished.id, true)
        .unwrap();
    let unused = import(&mut workspace, "unused.txt", b"nine");
    let draft = import(&mut workspace, "draft.txt", b"10");
    let draft_uri = workspace.attachment_uri(&draft.id).unwrap();
    workspace
        .retain_draft(&ticketd_core::DraftRetention {
            owner: "private-draft".into(),
            kind: "draft".into(),
            revision: 0,
            payload: None,
            markdown: vec![format!("[Draft file]({draft_uri})")],
        })
        .unwrap();

    let view = workspace.current_work_attachments().unwrap();
    assert_eq!(
        (
            view.current,
            view.finished,
            view.unused,
            view.unused_size_bytes
        ),
        (7, 1, 2, 6)
    );
    assert_eq!(
        view.groups
            .iter()
            .map(|group| group.plan.as_ref().map(|plan| plan.name.as_str()))
            .collect::<Vec<_>>(),
        [Some("Newer plan"), Some("Older plan"), None]
    );
    let groups = view
        .groups
        .iter()
        .map(|group| {
            group
                .files
                .iter()
                .map(|row| row.attachment.id.as_str())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        groups[0],
        [&older.id, &newer.id, &shown[0].id, &shown[1].id]
    );
    assert_eq!(groups[1], [&oldest.id]);
    assert_eq!(groups[2], [&unplanned.id, &linked.id]);
    assert!(matches!(
        view.groups[0].files[2].home,
        Some(AttachmentHome::Document { spec: true, .. })
    ));
    assert_eq!(view.groups[0].files[2].attachment.size_bytes, Some(1));
    assert_eq!(view.groups[0].files[0].used_in, 1);

    assert_eq!(
        workspace.finished_attachments_page(1, 0).unwrap()[0]
            .attachment
            .id,
        finished.id
    );
    assert!(
        workspace
            .finished_attachments_page(1, 1)
            .unwrap()
            .is_empty()
    );
    let first_unused = workspace.unused_attachments_page(1, 0).unwrap();
    assert_eq!(first_unused[0].attachment.id, draft.id);
    assert_eq!(first_unused[0].home, None);
    assert_eq!(first_unused[0].used_in, 1);
    assert_eq!(
        workspace.unused_attachments_page(1, 1).unwrap()[0]
            .attachment
            .id,
        unused.id
    );
    assert!(workspace.unused_attachments_page(1, 2).unwrap().is_empty());
}

#[test]
fn the_home_set_is_complete_in_home_order_beyond_a_finished_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Finished ticket").unwrap();
    let other_ticket = workspace.create_ticket("Other ticket").unwrap();
    let first = import(&mut workspace, "first.png", b"first");
    let before = import(&mut workspace, "before.png", b"before");
    let after = import(&mut workspace, "after.png", b"after");
    let elsewhere = import(&mut workspace, "elsewhere.png", b"elsewhere");
    let unused = import(&mut workspace, "unused.png", b"unused");

    workspace
        .set_ticket_attachment(&ticket.reference, &first.id, true)
        .unwrap();
    workspace
        .set_ticket_attachment(&other_ticket.reference, &elsewhere.id, true)
        .unwrap();
    let body = [&after, &elsewhere, &before]
        .iter()
        .map(|file| format!("[File]({})", workspace.attachment_uri(&file.id).unwrap()))
        .collect::<Vec<_>>()
        .join("\n\n");
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                body: Some(body),
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();

    let page = workspace.finished_attachments_page(1, 0).unwrap();
    assert_eq!(page[0].attachment.id, after.id);
    let members = workspace
        .attachment_home_set(&page[0].attachment.id)
        .unwrap();
    assert_eq!(
        members
            .iter()
            .map(|row| row.attachment.id.as_str())
            .collect::<Vec<_>>(),
        [first.id, after.id, before.id]
    );
    assert!(
        workspace
            .attachment_home_set(&unused.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn contact_sheet_keeps_its_selected_home_when_the_opening_file_moves() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Review screenshots").unwrap();
    let opener = import(&mut workspace, "opening.png", b"opening");
    let second = import(&mut workspace, "second.png", b"second");
    let body = format!(
        "[Opening]({})\n\n[Second]({})",
        workspace.attachment_uri(&opener.id).unwrap(),
        workspace.attachment_uri(&second.id).unwrap(),
    );
    let document = workspace
        .create_document(Some("Release notes"), &body)
        .unwrap();
    let ticket_sheet = AttachmentContactSheetSource::Ticket(ticket.id);
    let document_sheet = AttachmentContactSheetSource::Document(document.id);

    workspace
        .set_ticket_attachment(&ticket.reference, &opener.id, true)
        .unwrap();
    assert_eq!(
        workspace.attachment_contact_sheet(&ticket_sheet).unwrap()[0]
            .attachment
            .id,
        opener.id,
    );
    assert_eq!(
        workspace.attachment_contact_sheet(&document_sheet).unwrap()[0]
            .attachment
            .id,
        second.id,
    );

    workspace
        .set_ticket_attachment(&ticket.reference, &opener.id, false)
        .unwrap();
    assert!(
        workspace
            .attachment_contact_sheet(&ticket_sheet)
            .unwrap()
            .is_empty()
    );
    let document_rows = workspace.attachment_contact_sheet(&document_sheet).unwrap();
    assert_eq!(
        document_rows
            .iter()
            .map(|row| row.attachment.id.as_str())
            .collect::<Vec<_>>(),
        [opener.id.as_str(), second.id.as_str()],
    );
    assert_eq!(
        workspace.attachment_home_set(&opener.id).unwrap(),
        document_rows
    );
}

#[test]
fn folded_current_work_returns_three_rows_with_complete_stack_membership() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Fold the same Ticket").unwrap();
    let device = workspace.attachment_workspace_id().unwrap();
    let unfiltered = LibraryTagFilter::default();
    let all = AttachmentBrowseType::All;
    let mut ids = Vec::new();
    for name in [
        "note.txt",
        "first.png",
        "second.png",
        "third.png",
        "fourth.png",
        "untagged.png",
    ] {
        let file = import(&mut workspace, name, name.as_bytes());
        workspace
            .set_ticket_attachment(&ticket.reference, &file.id, true)
            .unwrap();
        if name != "untagged.png" {
            workspace
                .set_attachment_tag(&file.id, "review", true)
                .unwrap();
        }
        if name != "fourth.png" {
            workspace.record_attachment_open(&device, &file.id).unwrap();
        }
        ids.push(file.id);
        if ids.len() == 3 {
            let small = workspace
                .current_work_attachment_navigator(all, &unfiltered, false)
                .unwrap();
            assert_eq!(small.current, 3);
            assert_eq!(small.groups[0].files.len(), 3);
            assert!(small.groups[0].stacks.is_empty());
        }
        if ids.len() == 4 {
            let work = workspace
                .current_work_attachment_navigator(all, &unfiltered, false)
                .unwrap();
            assert_eq!(work.current, 4);
            assert_eq!(work.groups[0].stacks[0].members.len(), 4);
            assert_eq!(work.groups[0].files.len(), 3);
        }
    }
    let review = LibraryTagFilter {
        tags: vec!["review".into()],
        ..Default::default()
    };
    let source = AttachmentContactSheetSource::Ticket(ticket.id);
    for (file_type, filter, expected) in [
        (all, &unfiltered, ids.as_slice()),
        (all, &review, &ids[..5]),
        (AttachmentBrowseType::Pictures, &review, &ids[1..5]),
    ] {
        let work = workspace
            .current_work_attachment_navigator(file_type, filter, false)
            .unwrap();
        let full = workspace
            .current_work_attachments_filtered(file_type, filter)
            .unwrap();
        assert_eq!(
            (
                work.current,
                work.finished,
                work.unused,
                work.unused_size_bytes
            ),
            (
                full.current,
                full.finished,
                full.unused,
                full.unused_size_bytes
            )
        );
        let group = &work.groups[0];
        let stack = &group.stacks[0];
        let complete = &full.groups[0].files;
        assert_eq!(
            group
                .files
                .iter()
                .map(|row| row.attachment.id.as_str())
                .collect::<Vec<_>>(),
            ids[1..4]
        );
        assert_eq!(group.plan, full.groups[0].plan);
        assert_eq!(Some(&stack.source), complete[0].home.as_ref());
        assert_eq!(
            stack.newest.as_ref(),
            complete
                .iter()
                .filter_map(|row| row.attachment.added_at.as_ref())
                .max()
        );
        assert_eq!(
            stack
                .members
                .iter()
                .map(|member| member.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            stack
                .members
                .iter()
                .filter(|member| member.unread)
                .map(|member| &member.id)
                .collect::<Vec<_>>(),
            [&ids[4]]
        );
        assert!(stack.has_tags);
        assert_eq!(
            workspace
                .attachment_contact_sheet_for_members(&source, expected)
                .unwrap(),
            *complete
        );
        let tags = workspace
            .current_work_attachment_navigator(file_type, filter, true)
            .unwrap();
        assert!(tags.groups[0].stacks.is_empty());
        assert_eq!(tags.groups[0].files, *complete);
    }
}

#[test]
fn folded_current_work_preserves_group_order_counts_and_expanded_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let first_plan = workspace.create_plan("Earlier group").unwrap();
    let second_plan = workspace.create_plan("Later group").unwrap();
    let mut ids = Vec::new();
    for (index, plan) in [
        Some(&first_plan),
        Some(&first_plan),
        Some(&second_plan),
        None,
    ]
    .into_iter()
    .enumerate()
    {
        let ticket = workspace.create_ticket(&format!("Home {index}")).unwrap();
        if let Some(plan) = plan {
            workspace
                .set_plan(&ticket.reference, Some(&plan.id), None)
                .unwrap();
        }
        let file = import(&mut workspace, &format!("trace-{index}.log"), b"trace");
        workspace
            .set_ticket_attachment(&ticket.reference, &file.id, true)
            .unwrap();
        if index != 1 {
            workspace
                .set_attachment_tag(&file.id, "review", true)
                .unwrap();
        } else {
            std::fs::remove_file(workspace.attachment_open_path(&file.id).unwrap()).unwrap();
        }
        ids.push(file.id);
    }

    let filter = LibraryTagFilter::default();
    let all = AttachmentBrowseType::All;
    let expanded = workspace
        .current_work_attachment_navigator(all, &filter, false)
        .unwrap();
    assert_eq!(expanded.current, 4);
    assert_eq!(expanded.groups[0].plan.as_ref().unwrap().id, second_plan.id);
    assert_eq!(expanded.groups[1].plan.as_ref().unwrap().id, first_plan.id);
    assert!(expanded.groups[1].files[0].missing);
    assert_eq!(expanded.groups[1].files[0].attachment.id, ids[1]);
    assert!(expanded.groups[2].plan.is_none());

    let closed = [Some(first_plan.id.clone()), None];
    let partial = workspace
        .current_work_attachment_navigator_with_folds(all, &filter, false, &closed)
        .unwrap();
    assert_eq!(partial.current, expanded.current);
    assert_eq!(
        partial
            .groups
            .iter()
            .map(|group| &group.plan)
            .collect::<Vec<_>>(),
        expanded
            .groups
            .iter()
            .map(|group| &group.plan)
            .collect::<Vec<_>>()
    );
    assert_eq!(partial.groups[0].files, expanded.groups[0].files);
    assert_eq!(partial.groups[1].folded_count, Some(2));
    assert_eq!(partial.groups[2].folded_count, Some(1));
    assert!(
        partial.groups[1..]
            .iter()
            .all(|group| group.files.is_empty() && group.stacks.is_empty())
    );
    assert!(
        serde_json::to_vec(&partial).unwrap().len() < serde_json::to_vec(&expanded).unwrap().len()
    );

    let review = LibraryTagFilter {
        tags: vec!["review".into()],
        ..Default::default()
    };
    let filtered = workspace
        .current_work_attachment_navigator_with_folds(all, &review, false, &closed)
        .unwrap();
    assert_eq!(filtered.current, 3);
    assert_eq!(filtered.groups[1].folded_count, Some(1));
    let tags = workspace
        .current_work_attachment_navigator_with_folds(all, &review, true, &closed)
        .unwrap();
    assert_eq!(tags.groups[1].folded_count, None);
    assert_eq!(tags.groups[1].files[0].attachment.id, ids[0]);
}
