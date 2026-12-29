//! Workspace and Project statuses in Workflow settings. A status is
//! named by its ID, or by its name while it is still a built-in one.

use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    ProjectStatusColumn, ProjectStatusEdit, ProjectStatusRemovalPreview, ProjectStatusSource,
    ProjectStatusSourceChange, ProjectStatusSourceOutcome, ProjectStatusSourcePreview,
    ProjectStatuses, RemovedProjectStatus, Status, StatusChange, StatusChangePreview, StatusPlace,
    TicketTagColor,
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
fn add_workspace_status(
    name: String,
    kind: Status,
    color: TicketTagColor,
    before: Option<String>,
    after: Option<String>,
) -> Result<ProjectStatuses, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.add_workspace_status(&name, kind, color, place(&before, &after)))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn move_workspace_status(
    status: String,
    before: Option<String>,
    after: Option<String>,
) -> Result<ProjectStatuses, BridgeFailure> {
    let Some(place) = place(&before, &after) else {
        return Err(BridgeFailure::plain("Name the status to move it beside."));
    };
    open_workspace()
        .and_then(|mut w| w.move_workspace_status(&status, place))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn preview_workspace_status_edit(
    status: String,
    name: Option<String>,
    kind: Status,
    color: Option<TicketTagColor>,
    default: Option<bool>,
) -> Result<StatusChangePreview, BridgeFailure> {
    let edit = ProjectStatusEdit {
        name,
        kind: Some(kind),
        color,
        default: default.unwrap_or(false),
    };
    open_workspace()
        .and_then(|w| w.preview_workspace_status_edit(&status, &edit))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn edit_workspace_status(
    status: String,
    name: Option<String>,
    kind: Option<Status>,
    color: Option<TicketTagColor>,
    default: Option<bool>,
    preview: Option<StatusChangePreview>,
) -> Result<StatusChange<ProjectStatuses>, BridgeFailure> {
    let edit = ProjectStatusEdit {
        name,
        kind,
        color,
        default: default.unwrap_or(false),
    };
    open_workspace()
        .and_then(|mut w| w.edit_workspace_status_if_unchanged(&status, edit, preview.as_ref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn preview_workspace_status_delete(
    status: String,
    to: Option<String>,
) -> Result<StatusChangePreview, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.preview_workspace_status_delete(&status, to.as_deref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn delete_workspace_status(
    status: String,
    to: Option<String>,
    preview: StatusChangePreview,
) -> Result<StatusChange<RemovedProjectStatus>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.delete_workspace_status_if_unchanged(&status, to.as_deref(), &preview))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_workspace_status_removal(
    removal: RemovedProjectStatus,
) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_workspace_status_removal(&removal))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn preview_project_status_source(
    project_id: String,
    source: ProjectStatusSource,
) -> Result<ProjectStatusSourcePreview, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.preview_project_status_source(&project_id, source))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn change_project_status_source(
    project_id: String,
    source: ProjectStatusSource,
    preview: ProjectStatusSourcePreview,
) -> Result<ProjectStatusSourceOutcome, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.change_project_status_source(&project_id, source, &preview))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_project_status_source(change: ProjectStatusSourceChange) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_project_status_source(&change))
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
    add_workspace_status: blocking,
    move_workspace_status: blocking,
    preview_workspace_status_edit: blocking,
    edit_workspace_status: blocking,
    preview_workspace_status_delete: blocking,
    delete_workspace_status: blocking,
    undo_workspace_status_removal: blocking,
    project_statuses: blocking,
    preview_project_status_source: blocking,
    change_project_status_source: blocking,
    undo_project_status_source: blocking,
    add_project_status: blocking,
    edit_project_status: blocking,
    move_project_status: blocking,
    project_status_removal: blocking,
    delete_project_status: blocking,
    undo_project_status_removal: blocking,
];
