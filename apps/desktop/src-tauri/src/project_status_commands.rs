//! A Project's workflow page: its statuses, and what changes them. A status is
//! named by its ID, or by its name while it is still a built-in one.

use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    ProjectStatusColumn, ProjectStatusEdit, ProjectStatusRemovalPreview, ProjectStatuses,
    RemovedProjectStatus, Status, StatusPlace, TicketTagColor,
};

fn place<'a>(before: &'a Option<String>, after: &'a Option<String>) -> Option<StatusPlace<'a>> {
    before
        .as_deref()
        .map(StatusPlace::Before)
        .or_else(|| after.as_deref().map(StatusPlace::After))
}

#[tauri::command]
fn workspace_statuses() -> Result<ProjectStatuses, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.workspace_statuses())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn workspace_status_columns() -> Result<Vec<ProjectStatusColumn>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.workspace_status_columns())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn project_statuses(project_id: String) -> Result<ProjectStatuses, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.project_statuses(&project_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_project_status(
    project_id: String,
    name: String,
    kind: Status,
    color: TicketTagColor,
    before: Option<String>,
    after: Option<String>,
) -> Result<ProjectStatuses, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.add_project_status(&project_id, &name, kind, color, place(&before, &after))
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn edit_project_status(
    project_id: String,
    status: String,
    name: Option<String>,
    kind: Option<Status>,
    color: Option<TicketTagColor>,
    default: Option<bool>,
) -> Result<ProjectStatuses, BridgeFailure> {
    let edit = ProjectStatusEdit {
        name,
        kind,
        color,
        default: default.unwrap_or(false),
    };
    open_workspace()
        .and_then(|mut w| w.edit_project_status(&project_id, &status, edit))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn move_project_status(
    project_id: String,
    status: String,
    before: Option<String>,
    after: Option<String>,
) -> Result<ProjectStatuses, BridgeFailure> {
    let Some(place) = place(&before, &after) else {
        return Err(BridgeFailure::plain("Name the status to move it beside."));
    };
    open_workspace()
        .and_then(|mut w| w.move_project_status(&project_id, &status, place))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn project_status_removal(
    project_id: String,
    status: String,
) -> Result<ProjectStatusRemovalPreview, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.project_status_removal(&project_id, &status))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn delete_project_status(
    project_id: String,
    status: String,
    to: Option<String>,
) -> Result<RemovedProjectStatus, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.delete_project_status(&project_id, &status, to.as_deref(), None))
        .map_err(BridgeFailure::from)
}

/// The references of the tickets left where they are.
#[tauri::command]
fn undo_project_status_removal(
    removal: RemovedProjectStatus,
) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_project_status_removal(&removal))
        .map_err(BridgeFailure::from)
}

command_family![
    workspace_statuses: blocking,
    workspace_status_columns: blocking,
    project_statuses: blocking,
    add_project_status: blocking,
    edit_project_status: blocking,
    move_project_status: blocking,
    project_status_removal: blocking,
    delete_project_status: blocking,
    undo_project_status_removal: blocking,
];
