#![allow(clippy::unwrap_used)] // Setup failures fail the test.

use ticketd_core::{
    Attachment, AttachmentBrowseType, AttachmentContactSheetSource, AttachmentState, DocumentPatch,
    Workspace,
};

fn import(workspace: &mut Workspace, name: &str) -> Attachment {
    workspace
        .import_attachment_bytes(name, name, name.as_bytes(), |_, _| true)
        .unwrap()
}

#[test]
fn file_names_are_found_before_the_work_the_files_belong_to() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Release screenshots").unwrap();
    let plan = workspace.create_plan("Release evidence").unwrap();
    workspace
        .set_plan(&ticket.reference, Some(&plan.id), None)
        .unwrap();

    let named = import(&mut workspace, "release.png");
    workspace.rename_attachment(&named.id, "cover.png").unwrap();
    let attached = import(&mut workspace, "after.png");
    for file in [&named, &attached] {
        workspace
            .set_ticket_attachment(&ticket.reference, &file.id, true)
            .unwrap();
    }
    let spec = workspace.create_document(Some("Spec"), "").unwrap();
    workspace.set_plan_spec(&plan.id, Some(&spec.id)).unwrap();
    let embedded = import(&mut workspace, "report.txt");
    workspace
        .change_document(
            &spec.id,
            DocumentPatch {
                body: Some(format!(
                    "[Report]({})",
                    workspace.attachment_uri(&embedded.id).unwrap()
                )),
                ..Default::default()
            },
        )
        .unwrap();
    let display_name = import(&mut workspace, "build.txt");
    workspace
        .rename_attachment(&display_name.id, "Release notes.txt")
        .unwrap();
    import(&mut workspace, "unrelated.log");

    let found = workspace
        .search_files(" rElEaSe ", AttachmentState::All, 50)
        .unwrap();
    let found = serde_json::to_value(found).unwrap();
    assert_eq!(found["names_count"], 2);
    assert_eq!(found["work_count"], 2);
    assert_eq!(found["names"][0]["attachment"]["id"], display_name.id);
    assert_eq!(found["names"][1]["attachment"]["id"], named.id);
    let homes = found["homes"].as_array().unwrap();
    assert_eq!(homes.len(), 2);
    assert_eq!(homes[0]["source"]["id"], plan.id);
    assert_eq!(homes[0]["files"][0]["attachment"]["id"], embedded.id);
    assert_eq!(homes[0]["files"].as_array().unwrap().len(), 1);
    assert_eq!(homes[1]["source"]["reference"], ticket.reference);
    assert_eq!(homes[1]["files"][0]["attachment"]["id"], attached.id);
    assert_eq!(homes[1]["files"].as_array().unwrap().len(), 1);

    let reference = workspace
        .search_files(
            &ticket.reference.to_ascii_lowercase(),
            AttachmentState::All,
            50,
        )
        .unwrap();
    assert_eq!(reference.names_count, 0);
    assert_eq!(reference.work_count, 2);
    assert_eq!(reference.homes[0].files[0].attachment.id, named.id);
    assert_eq!(reference.homes[0].files[1].attachment.id, attached.id);
    let plan_files = workspace
        .search_files(&plan.id, AttachmentState::All, 1)
        .unwrap();
    assert_eq!(plan_files.names_count, 0);
    assert_eq!(plan_files.work_count, 3);
    assert_eq!(plan_files.homes.len(), 1);
    assert_eq!(plan_files.homes[0].files.len(), 3);

    let id = workspace
        .search_files(&named.id, AttachmentState::All, 50)
        .unwrap();
    assert_eq!(id.names[0].attachment.id, named.id);
}

#[test]
fn a_plan_set_includes_all_of_its_homes_in_order_even_when_search_omits_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Release evidence").unwrap();
    let ticket = workspace.create_ticket("Compare screenshots").unwrap();
    workspace
        .set_plan(&ticket.reference, Some(&plan.id), None)
        .unwrap();
    let before = import(&mut workspace, "z-before.png");
    let after = import(&mut workspace, "a-after.pdf");
    for file in [&before, &after] {
        workspace
            .set_ticket_attachment(&ticket.reference, &file.id, true)
            .unwrap();
    }
    let notes = import(&mut workspace, "release notes.pdf");
    let spec = workspace
        .create_document(
            Some("Spec"),
            &format!("[Notes]({})", workspace.attachment_uri(&notes.id).unwrap()),
        )
        .unwrap();
    workspace.set_plan_spec(&plan.id, Some(&spec.id)).unwrap();
    import(&mut workspace, "unused.pdf");
    workspace.change_plan(&plan.id, None, Some(true)).unwrap();

    let filtered = workspace
        .search_files_of_type(
            "release",
            AttachmentState::All,
            1,
            AttachmentBrowseType::Pdfs,
        )
        .unwrap();
    assert_eq!(filtered.names[0].attachment.id, notes.id);
    assert_eq!(filtered.homes[0].files[0].attachment.id, after.id);
    assert_eq!(filtered.homes[0].files.len(), 1);

    let set = workspace
        .attachment_contact_sheet(&AttachmentContactSheetSource::Plan(plan.id))
        .unwrap();
    assert_eq!(
        set.into_iter()
            .map(|row| row.attachment.id)
            .collect::<Vec<_>>(),
        vec![notes.id, before.id, after.id]
    );
}
