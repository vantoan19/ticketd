use crate::{BridgeFailure, SESSION, UPGRADE, open_workspace, wake};
use ticketd_core::{BackupInspection, WorkspaceInfo};

/// The startup recovery screen's Retry: open the workspace again after a failed upgrade.
#[tauri::command]
fn retry_workspace_open() {
    // Reset first: once the failure is released a command may start the open, and a later
    // reset would overwrite its live progress.
    UPGRADE.reset();
    SESSION.retry();
}

/// The interface's change poll (ADR 0013) is also how the background loops learn
/// that the Workspace changed: a token that moved since the last read wakes them.
#[tauri::command]
pub(super) fn workspace_change_token() -> Result<i64, BridgeFailure> {
    static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);
    let token = open_workspace().and_then(|w| w.change_token())?;
    if LAST.swap(token, std::sync::atomic::Ordering::SeqCst) != token {
        wake::CHANGED.notify();
    }
    Ok(token)
}

// `async` commands run off the main thread, so a slow integrity check or copy
// of a large workspace file does not freeze the window.
#[tauri::command]
fn export_workspace(path: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.export_file(path))
        .map_err(BridgeFailure::from)
}

/// Where the workspace file is, read without opening it: the startup recovery
/// screen names the file even when it cannot be opened.
#[tauri::command(async)]
fn workspace_location() -> Result<String, BridgeFailure> {
    ticketd_core::default_workspace_path()
        .map(|path| path.display().to_string())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn workspace_info() -> Result<WorkspaceInfo, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.workspace_info())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn inspect_backup(path: String) -> Result<BackupInspection, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.inspect_backup(path))
        .map_err(BridgeFailure::from)
}

command_family![
    workspace_info: blocking,
    workspace_location,
    inspect_backup: blocking,
    export_workspace: blocking,
    retry_workspace_open: blocking,
    workspace_change_token: blocking,
];
