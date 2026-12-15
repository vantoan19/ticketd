use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    ContextGraph, ContextGraphPage, DependencyGraph, WorkspaceGraph, WorkspaceGraphRequest,
};

#[tauri::command(async)]
fn context_graph(reference: String, include_details: bool) -> Result<ContextGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.context_graph(&reference, include_details))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn workspace_graph(request: WorkspaceGraphRequest) -> Result<WorkspaceGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.workspace_graph(&request))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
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

#[tauri::command(async)]
fn dependency_graph(reference: String) -> Result<DependencyGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.dependency_graph(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn plan_dependency_graph(id: String) -> Result<DependencyGraph, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.plan_dependency_graph(&id))
        .map_err(BridgeFailure::from)
}

command_family![
    context_graph,
    workspace_graph,
    context_graph_expanded,
    dependency_graph,
    plan_dependency_graph,
];
