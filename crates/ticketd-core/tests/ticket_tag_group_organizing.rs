use tempfile::tempdir;
use ticketd_core::{FailureKind, TicketTagLook, Workspace};

#[test]
fn renamed_and_reordered_groups_keep_their_values_and_identities_after_reopen() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let category = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let area = workspace.create_ticket_tag_group("Area", &[]).unwrap();
    let effort = workspace.create_ticket_tag_group("Effort", &[]).unwrap();
    let reference = workspace.create_ticket("Fix Settings").unwrap().reference;
    workspace.add_tag(&reference, "bug").unwrap();
    let before = workspace.ticket_tag_vocabulary().unwrap();

    assert!(
        workspace
            .rename_ticket_tag_group(&category.id, "Type", " area ")
            .is_err()
    );
    workspace
        .rename_ticket_tag_group(&category.id, "Type", " Classification ")
        .unwrap();
    workspace
        .move_ticket_tag_group(
            &category.id,
            &effort.id,
            &[category.id.clone(), area.id.clone(), effort.id.clone()],
        )
        .unwrap();
    let stale = workspace
        .move_ticket_tag_group(
            &category.id,
            &area.id,
            &[category.id.clone(), area.id.clone(), effort.id.clone()],
        )
        .unwrap_err();
    assert_eq!(stale.kind(), FailureKind::Conflict);
    drop(workspace);

    let mut reopened = Workspace::open(&path).unwrap();
    let after = reopened.ticket_tag_vocabulary().unwrap();
    assert_eq!(
        after.groups,
        [
            area,
            effort,
            ticketd_core::TicketTagGroup {
                name: "Classification".into(),
                ..category.clone()
            }
        ]
    );
    assert_eq!(after.tags, before.tags);
    assert_eq!(reopened.show_ticket(&reference).unwrap().tags, ["bug"]);
    assert_eq!(
        reopened.add_tag(&reference, "design").unwrap().tags,
        ["design"]
    );
}

#[test]
fn undo_restores_a_removed_group_and_its_order_without_rewriting_assignments() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let area = workspace.create_ticket_tag_group("Area", &[]).unwrap();
    let kind = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    workspace
        .update_ticket_tag_look(Some(&kind.id), TicketTagLook::Solid)
        .unwrap();
    let effort = workspace.create_ticket_tag_group("Effort", &[]).unwrap();
    let ticket = workspace.create_ticket("Fix Settings").unwrap().reference;
    workspace.add_tag(&ticket, "bug").unwrap();
    workspace.add_tag(&ticket, "urgent").unwrap();
    let before = workspace.ticket_tag_vocabulary().unwrap();
    let history = workspace.ticket_history(&ticket).unwrap();

    let removal = workspace.remove_ticket_tag_group(&kind.id).unwrap();
    let repeated = workspace.remove_ticket_tag_group(&kind.id).unwrap_err();
    assert_eq!(repeated.kind(), FailureKind::NotFound);
    let stale_selection = workspace
        .set_ticket_tag_group_value(&ticket, &kind.id, None, None)
        .unwrap_err();
    assert_eq!(stale_selection.kind(), FailureKind::NotFound);
    drop(workspace);

    let mut reopened = Workspace::open(&path).unwrap();
    let removed = reopened.ticket_tag_vocabulary().unwrap();
    assert_eq!(removed.groups, [area.clone(), effort.clone()]);
    assert!(removed.tags.iter().all(|tag| tag.group_id.is_none()));
    assert_eq!(
        reopened.show_ticket(&ticket).unwrap().tags,
        ["bug", "urgent"]
    );
    let later = reopened.create_ticket_tag_group("Stage", &[]).unwrap();
    reopened.undo_ticket_tag_group_removal(&removal).unwrap();
    let restored = reopened.ticket_tag_vocabulary().unwrap();
    assert_eq!(
        restored.groups,
        [
            area,
            ticketd_core::TicketTagGroup {
                look: TicketTagLook::Solid,
                ..kind
            },
            effort,
            later,
        ]
    );
    assert_eq!(restored.tags, before.tags);
    assert_eq!(
        reopened.show_ticket(&ticket).unwrap().tags,
        ["bug", "urgent"]
    );
    assert_eq!(reopened.ticket_history(&ticket).unwrap(), history);
}

#[test]
fn undo_names_the_ticket_with_overlapping_values_and_protects_its_newer_assignments() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let reference = workspace.create_ticket("Fix Settings").unwrap().reference;
    workspace.add_tag(&reference, "bug").unwrap();
    let removal = workspace.remove_ticket_tag_group(&group.id).unwrap();

    let mut other = Workspace::open(&path).unwrap();
    other.add_tag(&reference, "design").unwrap();
    let failure = workspace
        .undo_ticket_tag_group_removal(&removal)
        .unwrap_err();
    assert_eq!(failure.kind(), FailureKind::Conflict);
    assert!(failure.to_string().contains(&reference));
    assert!(workspace.ticket_tag_vocabulary().unwrap().groups.is_empty());
    assert_eq!(
        workspace.show_ticket(&reference).unwrap().tags,
        ["bug", "design"]
    );

    other.remove_tag(&reference, "bug").unwrap();
    workspace.undo_ticket_tag_group_removal(&removal).unwrap();
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap().groups, [group]);
    assert_eq!(workspace.show_ticket(&reference).unwrap().tags, ["design"]);
}

#[test]
fn undo_restores_only_the_latest_removal_of_a_group() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace.create_ticket_tag_group("Type", &[]).unwrap();
    let first = workspace.remove_ticket_tag_group(&group.id).unwrap();
    workspace.undo_ticket_tag_group_removal(&first).unwrap();
    workspace
        .update_ticket_tag_look(Some(&group.id), TicketTagLook::Solid)
        .unwrap();
    let latest = workspace.remove_ticket_tag_group(&group.id).unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    let error = workspace.undo_ticket_tag_group_removal(&first).unwrap_err();
    assert_eq!(error.kind(), FailureKind::Conflict);
    assert!(workspace.ticket_tag_vocabulary().unwrap().groups.is_empty());
    workspace.undo_ticket_tag_group_removal(&latest).unwrap();
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().groups[0].look,
        TicketTagLook::Solid
    );
}

#[test]
fn undo_preserves_newer_order_when_predecessor_and_successor_have_crossed() {
    let root = tempdir().unwrap();
    let mut workspace = Workspace::open(root.path().join("workspace.sqlite3")).unwrap();
    let area = workspace.create_ticket_tag_group("Area", &[]).unwrap();
    let group = workspace.create_ticket_tag_group("Type", &[]).unwrap();
    let effort = workspace.create_ticket_tag_group("Effort", &[]).unwrap();
    let removal = workspace.remove_ticket_tag_group(&group.id).unwrap();
    workspace
        .move_ticket_tag_group(&area.id, &effort.id, &[area.id.clone(), effort.id.clone()])
        .unwrap();

    let failure = workspace
        .undo_ticket_tag_group_removal(&removal)
        .unwrap_err();
    assert_eq!(failure.kind(), FailureKind::Conflict);
    assert!(failure.to_string().contains("order changed"));
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().groups,
        [effort, area]
    );
}

#[test]
fn undo_rejects_a_removal_receipt_with_an_invalid_group_id() {
    let root = tempdir().unwrap();
    let mut workspace = Workspace::open(root.path().join("workspace.sqlite3")).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let removal = workspace.remove_ticket_tag_group(&group.id).unwrap();
    let mut invalid = serde_json::to_value(&removal).unwrap();
    invalid["group"]["id"] = "invalid-group".into();
    invalid["previous_order"] = serde_json::json!(["invalid-group"]);
    let invalid = serde_json::from_value(invalid).unwrap();

    assert!(workspace.undo_ticket_tag_group_removal(&invalid).is_err());
    assert!(workspace.ticket_tag_vocabulary().unwrap().groups.is_empty());
    workspace.undo_ticket_tag_group_removal(&removal).unwrap();
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap().groups, [group]);
}
