use std::sync::Arc;

use base64::Engine;
use tauri::ipc::Channel;

use crate::BridgeFailure;

use super::registry::{
    MainObjectOwner, ResolvedTerminalFolder, TerminalEventSink, TerminalInfo, TerminalOutputPage,
    TerminalRegistry, TerminalStreamEvent,
};
use super::settings::TerminalPrefs;

fn channel_sink(on_event: Channel<TerminalStreamEvent>) -> TerminalEventSink {
    Arc::new(move |event| on_event.send(event).is_ok())
}

pub fn resolve_folder(
    prefs: &TerminalPrefs,
    owner: MainObjectOwner,
    folder_override: Option<String>,
) -> Result<ResolvedTerminalFolder, BridgeFailure> {
    let workspace = crate::open_workspace().map_err(BridgeFailure::from)?;
    let configured = prefs.read().default_folder;
    super::registry::resolve_terminal_folder(
        &workspace,
        &owner,
        folder_override.as_deref(),
        configured.as_deref(),
        std::env::home_dir(),
    )
}

pub async fn spawn(
    registry: &Arc<TerminalRegistry>,
    owner: MainObjectOwner,
    folder_override: Option<String>,
    cols: u16,
    rows: u16,
    on_event: Channel<TerminalStreamEvent>,
) -> Result<TerminalInfo, BridgeFailure> {
    registry
        .spawn(owner, folder_override, cols, rows, channel_sink(on_event))
        .await
}

pub async fn attach(
    registry: &Arc<TerminalRegistry>,
    id: String,
    on_event: Channel<TerminalStreamEvent>,
) -> Result<TerminalInfo, BridgeFailure> {
    registry.attach(&id, channel_sink(on_event)).await
}

pub fn write(
    registry: &Arc<TerminalRegistry>,
    id: String,
    data: String,
    base64: Option<bool>,
) -> Result<(), BridgeFailure> {
    if base64.unwrap_or(false) {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&data)
            .map_err(|error| {
                BridgeFailure::plain(&format!("Invalid terminal input encoding: {error}"))
            })?;
        registry.write(&id, &decoded)
    } else {
        registry.write(&id, data.as_bytes())
    }
}

pub fn resize(
    registry: &Arc<TerminalRegistry>,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), BridgeFailure> {
    registry.resize(&id, cols, rows)
}

pub async fn close(registry: &Arc<TerminalRegistry>, id: String) -> Result<bool, BridgeFailure> {
    registry.close(&id).await
}

pub async fn restart(
    registry: &Arc<TerminalRegistry>,
    id: String,
    cols: u16,
    rows: u16,
    on_event: Channel<TerminalStreamEvent>,
) -> Result<TerminalInfo, BridgeFailure> {
    registry
        .restart(&id, cols, rows, channel_sink(on_event))
        .await
}

pub fn list(
    registry: &Arc<TerminalRegistry>,
    owner: Option<MainObjectOwner>,
) -> Result<Vec<TerminalInfo>, BridgeFailure> {
    Ok(registry.list(owner.as_ref()))
}

pub fn set_hidden(
    registry: &Arc<TerminalRegistry>,
    id: String,
    hidden: bool,
) -> Result<TerminalInfo, BridgeFailure> {
    registry.set_hidden_from_agents(&id, hidden)
}

pub fn running_for_owner(
    registry: &Arc<TerminalRegistry>,
    owner: MainObjectOwner,
) -> Result<Vec<TerminalInfo>, BridgeFailure> {
    Ok(registry.running_for_owner(&owner))
}

pub async fn close_owner(
    registry: &Arc<TerminalRegistry>,
    owner: MainObjectOwner,
) -> Result<usize, BridgeFailure> {
    registry.close_owner_terminals(&owner).await
}

pub fn running_in_folder(
    registry: &Arc<TerminalRegistry>,
    folder: String,
) -> Result<Vec<TerminalInfo>, BridgeFailure> {
    Ok(registry.running_in_folder(&folder))
}

pub async fn close_in_folder(
    registry: &Arc<TerminalRegistry>,
    folder: String,
) -> Result<usize, BridgeFailure> {
    registry.close_terminals_in_folder(&folder).await
}

pub fn read_output(
    registry: &Arc<TerminalRegistry>,
    id: String,
    offset: Option<u64>,
    limit: Option<u32>,
) -> Result<TerminalOutputPage, BridgeFailure> {
    registry.read_output_paged(&id, offset, limit)
}
