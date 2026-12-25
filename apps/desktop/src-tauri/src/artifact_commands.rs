//! Tauri commands for Artifacts.

use crate::{BridgeFailure, open_workspace};
use ticketd_core::{ArtifactLibraryFilters, ArtifactLibraryPage, ArtifactLibraryQuery};

#[tauri::command]
fn artifact_library(query: ArtifactLibraryQuery) -> Result<ArtifactLibraryPage, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_library(&query))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_library_filters() -> Result<ArtifactLibraryFilters, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_library_filters())
        .map_err(BridgeFailure::from)
}

command_family![artifact_library: blocking, artifact_library_filters: blocking];
