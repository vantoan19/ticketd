use super::{BridgeFailure, open_workspace};
use ticketd_core::{RemovedTicketTagGroup, Ticket, WriteRequest, WriteResult};

#[tauri::command]
fn search_tags(query: String) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.search_tags(&query, 50))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn ticket_tag_vocabulary() -> Result<ticketd_core::TicketTagVocabulary, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.ticket_tag_vocabulary())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn create_ticket_tag_group(
    name: String,
    tags: Vec<String>,
) -> Result<ticketd_core::TicketTagGroup, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.create_ticket_tag_group(&name, &tags))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_ticket_tag_to_group(
    group_id: String,
    name: String,
    request_id: String,
) -> Result<ticketd_core::TicketTag, BridgeFailure> {
    let result = open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::AddTicketTagToGroup { group_id, name },
            )
        })
        .map_err(|error| match error {
            ticketd_core::Error::TicketTagNameTaken(_) => {
                BridgeFailure::coded("conflict", error.to_string())
            }
            other => BridgeFailure::from(other),
        })?;
    match result {
        WriteResult::TicketTag(tag) => Ok(tag),
        _ => Err(BridgeFailure::plain("Unexpected write result")),
    }
}

#[tauri::command]
fn update_ticket_tag_color(
    id: String,
    color: ticketd_core::TicketTagColor,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.update_ticket_tag_color(&id, color))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn update_ticket_tag_icon(
    id: String,
    icon: Option<ticketd_core::TicketTagIcon>,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.update_ticket_tag_icon(&id, icon.as_ref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn update_ticket_tag_description(
    id: String,
    description: Option<String>,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            workspace.update_ticket_tag_description(&id, description.as_deref())
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn update_ticket_tag_look(
    group_id: Option<String>,
    look: ticketd_core::TicketTagLook,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.update_ticket_tag_look(group_id.as_deref(), look))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn preview_ticket_tag_move(
    change: ticketd_core::TicketTagMove,
) -> Result<ticketd_core::TicketTagMovePreview, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.preview_ticket_tag_move(&change))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn apply_ticket_tag_move(
    change: ticketd_core::TicketTagMove,
    basis: String,
    choices: Vec<ticketd_core::TicketTagMoveChoice>,
    request_id: String,
) -> Result<ticketd_core::AppliedTicketTagMove, BridgeFailure> {
    let result = open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::ApplyTicketTagMove {
                    change,
                    basis,
                    choices,
                },
            )
        })
        .map_err(|error| match error {
            ticketd_core::Error::TicketTagGroupNameTaken(_)
            | ticketd_core::Error::TicketTagNameTaken(_) => {
                BridgeFailure::coded("conflict", error.to_string())
            }
            other => BridgeFailure::from(other),
        })?;
    match result {
        WriteResult::TicketTagMove(move_outcome) => Ok(move_outcome),
        _ => Err(BridgeFailure::plain("Unexpected write result")),
    }
}

#[tauri::command]
fn undo_ticket_tag_move(move_request_id: String, request_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::UndoTicketTagMove { move_request_id },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_ticket_tag_group_value(
    reference: String,
    group_id: String,
    expected_tag_id: Option<String>,
    next_tag_id: Option<String>,
) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            workspace.set_ticket_tag_group_value(
                &reference,
                &group_id,
                expected_tag_id.as_deref(),
                next_tag_id.as_deref(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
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

#[tauri::command]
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

#[tauri::command]
pub(crate) fn remove_ticket_tag_group(
    group_id: String,
) -> Result<RemovedTicketTagGroup, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.remove_ticket_tag_group(&group_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub(crate) fn undo_ticket_tag_group_removal(
    removal: RemovedTicketTagGroup,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.undo_ticket_tag_group_removal(&removal))
        .map_err(BridgeFailure::from)
}

command_family![
    search_tags: blocking,
    ticket_tag_vocabulary: blocking,
    update_ticket_tag_color: blocking,
    update_ticket_tag_icon: blocking,
    update_ticket_tag_description: blocking,
    update_ticket_tag_look: blocking,
    create_ticket_tag_group: blocking,
    add_ticket_tag_to_group: blocking,
    set_ticket_tag_group_value: blocking,
    rename_ticket_tag_group: blocking,
    move_ticket_tag_group: blocking,
    remove_ticket_tag_group: blocking,
    undo_ticket_tag_group_removal: blocking,
    preview_ticket_tag_move: blocking,
    apply_ticket_tag_move: blocking,
    undo_ticket_tag_move: blocking,
];
