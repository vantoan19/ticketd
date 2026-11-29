use ticketd_core::{
    LibraryTagFilter, TagCollection, TicketTagGroupFilter, TicketTagMove, TicketTagMoveDestination,
    Workspace, WriteRequest,
};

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
            None,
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
