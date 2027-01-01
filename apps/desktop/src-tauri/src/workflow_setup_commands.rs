//! Workspace ticket types and atomic changes to the setup and its tickets.

use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    ChangeTicketsRequest, ChangedTickets, SetupAnswer, SetupPreview, SetupRequest, SetupUndone,
    UndoneTickets, WorkflowCounts, WorkflowSetup,
};

#[tauri::command]
fn workflow_setup() -> Result<WorkflowSetup, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.workflow_setup())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn workflow_counts(project: Option<String>) -> Result<WorkflowCounts, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.workflow_counts(project.as_deref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn preview_setup(request: SetupRequest) -> Result<SetupPreview, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.preview_setup(&request))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn change_setup(request_id: String, request: SetupRequest) -> Result<SetupAnswer, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.change_setup(&request_id, &request))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_setup(request_id: String, change: String) -> Result<SetupUndone, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_setup(&request_id, &change))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn change_tickets(
    request_id: String,
    request: ChangeTicketsRequest,
) -> Result<ChangedTickets, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.change_tickets(&request_id, &request))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_change_tickets(request_id: String, change: String) -> Result<UndoneTickets, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_change_tickets(&request_id, &change))
        .map_err(BridgeFailure::from)
}

command_family![
    workflow_setup: blocking,
    workflow_counts: blocking,
    preview_setup: blocking,
    change_setup: blocking,
    undo_setup: blocking,
    change_tickets: blocking,
    undo_change_tickets: blocking,
];
