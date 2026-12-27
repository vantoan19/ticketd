//! Tauri commands that read what an Artifact viewer draws.

use crate::{BridgeFailure, open_workspace};
use ticketd_core::{PresentationContent, SpreadsheetContent};

#[tauri::command]
fn artifact_spreadsheet(
    artifact_id: String,
    version_id: String,
    member: String,
) -> Result<SpreadsheetContent, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_spreadsheet(&artifact_id, &version_id, &member))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_presentation(
    artifact_id: String,
    version_id: String,
    member: String,
) -> Result<PresentationContent, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_presentation(&artifact_id, &version_id, &member))
        .map_err(BridgeFailure::from)
}

command_family![artifact_spreadsheet: blocking, artifact_presentation: blocking];
