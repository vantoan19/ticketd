use super::{BridgeFailure, open_workspace};
use ticketd_core::RemovedTicketTagGroup;

#[tauri::command(async)]
pub(crate) fn rename_ticket_tag_group(
    group_id: String,
    expected_name: String,
    name: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            workspace.rename_ticket_tag_group(&group_id, &expected_name, &name)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub(crate) fn move_ticket_tag_group(
    group_id: String,
    target_id: String,
    expected_order: Vec<String>,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            workspace.move_ticket_tag_group(&group_id, &target_id, &expected_order)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub(crate) fn remove_ticket_tag_group(
    group_id: String,
) -> Result<RemovedTicketTagGroup, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.remove_ticket_tag_group(&group_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub(crate) fn undo_ticket_tag_group_removal(
    removal: RemovedTicketTagGroup,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.undo_ticket_tag_group_removal(&removal))
        .map_err(BridgeFailure::from)
}
