use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    ContextGraph, ContextGraphPage, DependencyGraph, WorkspaceGraph, WorkspaceGraphRequest,
};

#[tauri::command]
fn context_graph(reference: String, include_details: bool) -> Result<ContextGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.context_graph(&reference, include_details))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn workspace_graph(request: WorkspaceGraphRequest) -> Result<WorkspaceGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.workspace_graph(&request))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn context_graph_expanded(
    reference: String,
    include_details: bool,
    expanded_ids: Vec<String>,
    pages: Vec<ContextGraphPage>,
) -> Result<ContextGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.context_graph_with_pages(&reference, include_details, &expanded_ids, &pages)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn dependency_graph(reference: String) -> Result<DependencyGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.dependency_graph(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn plan_dependency_graph(id: String) -> Result<DependencyGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.plan_dependency_graph(&id))
        .map_err(BridgeFailure::from)
}

command_family![
    context_graph: blocking,
    workspace_graph: blocking,
    context_graph_expanded: blocking,
    dependency_graph: blocking,
    plan_dependency_graph: blocking,
];
