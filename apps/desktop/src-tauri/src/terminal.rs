//! Interactive PTY terminals owned by desktop main objects (Chat, Ticket, Plan).

pub mod commands;
pub mod ipc;
pub mod registry;
pub mod settings;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use tauri::State;
use tauri::ipc::Channel;

use crate::BridgeFailure;

#[allow(unused_imports)]
pub use ipc::TerminalIpcServer;
#[allow(unused_imports)]
pub use registry::{
    MainObjectOwner, ResolvedTerminalFolder, TerminalFolderSource, TerminalInfo,
    TerminalOutputPage, TerminalRegistry, TerminalStatus, TerminalStreamEvent,
};
#[allow(unused_imports)]
pub use settings::{TerminalPrefs, TerminalSettings};

pub fn shutdown(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(ipc) = app.try_state::<TerminalIpcServer>() {
        ipc.shutdown();
    }
    if let Some(registry) = app.try_state::<Arc<TerminalRegistry>>() {
        let registry = Arc::clone(&registry);
        tauri::async_runtime::block_on(async move {
            let _ =
                tokio::time::timeout(std::time::Duration::from_secs(5), registry.shutdown_all())
                    .await;
        });
    }
}

#[tauri::command]
fn terminal_resolve_folder(
    prefs: State<'_, TerminalPrefs>,
    owner: MainObjectOwner,
    folder_override: Option<String>,
) -> Result<ResolvedTerminalFolder, BridgeFailure> {
    commands::resolve_folder(&prefs, owner, folder_override)
}

#[tauri::command]
async fn terminal_spawn(
    registry: State<'_, Arc<TerminalRegistry>>,
    owner: MainObjectOwner,
    folder_override: Option<String>,
    cols: u16,
    rows: u16,
    on_event: Channel<TerminalStreamEvent>,
) -> Result<TerminalInfo, BridgeFailure> {
    commands::spawn(&registry, owner, folder_override, cols, rows, on_event).await
}

#[tauri::command]
async fn terminal_attach(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: String,
    on_event: Channel<TerminalStreamEvent>,
) -> Result<TerminalInfo, BridgeFailure> {
    commands::attach(&registry, id, on_event).await
}

#[tauri::command]
fn terminal_write(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: String,
    data: String,
    base64: Option<bool>,
) -> Result<(), BridgeFailure> {
    commands::write(&registry, id, data, base64)
}

#[tauri::command]
fn terminal_resize(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), BridgeFailure> {
    commands::resize(&registry, id, cols, rows)
}

#[tauri::command]
async fn terminal_close(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: String,
) -> Result<bool, BridgeFailure> {
    commands::close(&registry, id).await
}

#[tauri::command]
async fn terminal_restart(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: String,
    cols: u16,
    rows: u16,
    on_event: Channel<TerminalStreamEvent>,
) -> Result<TerminalInfo, BridgeFailure> {
    commands::restart(&registry, id, cols, rows, on_event).await
}

#[tauri::command]
fn terminal_list(
    registry: State<'_, Arc<TerminalRegistry>>,
    owner: Option<MainObjectOwner>,
) -> Result<Vec<TerminalInfo>, BridgeFailure> {
    commands::list(&registry, owner)
}

#[tauri::command]
fn terminal_set_hidden(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: String,
    hidden: bool,
) -> Result<TerminalInfo, BridgeFailure> {
    commands::set_hidden(&registry, id, hidden)
}

#[tauri::command]
fn terminal_running_for_owner(
    registry: State<'_, Arc<TerminalRegistry>>,
    owner: MainObjectOwner,
) -> Result<Vec<TerminalInfo>, BridgeFailure> {
    commands::running_for_owner(&registry, owner)
}

#[tauri::command]
async fn terminal_close_owner(
    registry: State<'_, Arc<TerminalRegistry>>,
    owner: MainObjectOwner,
) -> Result<usize, BridgeFailure> {
    commands::close_owner(&registry, owner).await
}

#[tauri::command]
fn terminal_running_in_folder(
    registry: State<'_, Arc<TerminalRegistry>>,
    folder: String,
) -> Result<Vec<TerminalInfo>, BridgeFailure> {
    commands::running_in_folder(&registry, folder)
}

#[tauri::command]
async fn terminal_close_in_folder(
    registry: State<'_, Arc<TerminalRegistry>>,
    folder: String,
) -> Result<usize, BridgeFailure> {
    commands::close_in_folder(&registry, folder).await
}

#[tauri::command]
fn terminal_read_output(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: String,
    offset: Option<u64>,
    limit: Option<u32>,
) -> Result<TerminalOutputPage, BridgeFailure> {
    commands::read_output(&registry, id, offset, limit)
}

#[tauri::command]
fn terminal_settings(state: State<'_, TerminalPrefs>) -> TerminalSettings {
    state.read()
}

#[tauri::command]
fn set_terminal_settings(
    state: State<'_, TerminalPrefs>,
    settings: TerminalSettings,
) -> Result<TerminalSettings, BridgeFailure> {
    settings::update(&state, settings)
}

command_family![
    terminal_attach,
    terminal_close,
    terminal_close_in_folder,
    terminal_close_owner,
    terminal_list,
    terminal_read_output,
    terminal_resize,
    terminal_resolve_folder: blocking,
    terminal_restart,
    terminal_running_for_owner,
    terminal_running_in_folder,
    terminal_set_hidden,
    terminal_settings,
    set_terminal_settings,
    terminal_spawn,
    terminal_write: blocking,
];
