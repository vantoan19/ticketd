use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use ticketd_connectors::{FolderRemote, reads::ReadBroker};
use ticketd_core::{
    connector_setup::{ConnectorId, FolderConnectorView},
    plugins::{ApprovedPlugin, Folder, FolderError, PluginRegistry, PreparedPlugin, ServerEntry},
};
use uuid::Uuid;

use crate::{BridgeFailure, source_commands::SourceRegistry};

pub(crate) struct FolderChanges(pub(crate) bool);

pub(crate) fn find_online(
    registry: &PluginRegistry,
    connector_id: &str,
) -> Result<(ApprovedPlugin, ServerEntry), BridgeFailure> {
    registry
        .list()
        .map_err(failure)?
        .into_iter()
        .find_map(|plugin| {
            let entry = plugin
                .folder
                .servers
                .iter()
                .find(|entry| {
                    entry.remote().is_some()
                        && ConnectorId::from_plugin(&plugin.folder, &entry.name)
                            .is_some_and(|id| id.as_str() == connector_id)
                })?
                .clone();
            Some((plugin, entry))
        })
        .ok_or_else(|| {
            BridgeFailure::rejected("Open Settings → Plugins and check this plugin is available.")
        })
}

pub(crate) fn online_views(
    registry: &PluginRegistry,
) -> Result<Vec<FolderConnectorView>, BridgeFailure> {
    let plugins = registry.list().map_err(failure)?;
    let workspace = crate::open_workspace()?;
    let mut views = Vec::new();
    for plugin in plugins {
        for entry in &plugin.folder.servers {
            if entry.remote().is_some() {
                views.push(workspace.folder_connector_view(&plugin, entry)?);
            }
        }
    }
    Ok(views)
}

pub(crate) fn register(
    broker: &ReadBroker,
    registry: &PluginRegistry,
    plugin: ApprovedPlugin,
    entry: ServerEntry,
    changes_recovered: bool,
) -> Result<(), BridgeFailure> {
    let id = ConnectorId::from_plugin(&plugin.folder, &entry.name)
        .ok_or("The plugin connector is unavailable.")?;
    let tools = crate::open_workspace()?.folder_connector_tools(&id, &plugin.revision)?;
    if let Some(adapter) = FolderRemote::new(registry.clone(), plugin, entry, tools) {
        broker.register_remote_connector(Arc::new(adapter), changes_recovered);
    }
    Ok(())
}

pub(crate) fn register_approved(
    broker: &ReadBroker,
    registry: &PluginRegistry,
    changes_recovered: bool,
) -> Result<(), BridgeFailure> {
    for plugin in registry.list().map_err(failure)? {
        for entry in &plugin.folder.servers {
            if entry.remote().is_some() {
                register(
                    broker,
                    registry,
                    plugin.clone(),
                    entry.clone(),
                    changes_recovered,
                )?;
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct PluginFolderOperations {
    request: Mutex<Option<PathBuf>>,
    prepared: Mutex<Option<(Uuid, PreparedPlugin)>>,
}

#[derive(Serialize)]
struct PluginFolderReview {
    id: Uuid,
    folder: Folder,
    origin: PathBuf,
}

pub(crate) fn open_request(app: &AppHandle, folder: PathBuf) -> Result<(), String> {
    if !folder.is_absolute() {
        return Err("Choose an absolute folder path.".into());
    }
    let operations = app.state::<PluginFolderOperations>();
    {
        let mut request = operations
            .request
            .lock()
            .map_err(|_| "Could not open Add plugin.")?;
        *request = Some(folder);
    }
    crate::tray::show_main_window(app);
    app.emit_to("main", "plugin-folder-request", ())
        .map_err(|_| "Could not open Add plugin in ticketd.".into())
}

fn failure(error: FolderError) -> BridgeFailure {
    BridgeFailure::rejected(error.to_string())
}

#[tauri::command]
fn take_plugin_folder_request(
    operations: State<'_, PluginFolderOperations>,
) -> Result<Option<PathBuf>, BridgeFailure> {
    Ok(operations.request.lock()?.take())
}

#[tauri::command]
fn list_plugin_folders(
    sources: State<'_, SourceRegistry>,
) -> Result<Vec<ApprovedPlugin>, BridgeFailure> {
    sources.plugins().list().map_err(failure)
}

#[tauri::command]
fn plugin_folder_prepare(
    folder: PathBuf,
    sources: State<'_, SourceRegistry>,
    operations: State<'_, PluginFolderOperations>,
) -> Result<PluginFolderReview, BridgeFailure> {
    let mut pending = operations.prepared.lock()?;
    pending.take();
    let prepared = sources.plugins().prepare(&folder).map_err(failure)?;
    let id = Uuid::new_v4();
    let result = PluginFolderReview {
        id,
        folder: prepared.folder().clone(),
        origin: prepared.origin().to_owned(),
    };
    *pending = Some((id, prepared));
    Ok(result)
}

#[tauri::command]
fn plugin_folder_approve(
    id: Uuid,
    sources: State<'_, SourceRegistry>,
    operations: State<'_, PluginFolderOperations>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
) -> Result<ApprovedPlugin, BridgeFailure> {
    let mut pending = operations.prepared.lock()?;
    if pending.as_ref().map(|(id, _)| *id) != Some(id) {
        return Err(BridgeFailure::rejected("Choose the plugin folder again."));
    }
    let (_, prepared) = pending.take().ok_or("Choose the plugin folder again.")?;
    let registry = sources.plugins();
    let result = registry.add(prepared).map_err(failure)?;
    for entry in &result.folder.servers {
        if entry.remote().is_some() {
            register(&broker, &registry, result.clone(), entry.clone(), changes.0)?;
        }
    }
    Ok(result)
}

#[tauri::command]
fn plugin_folder_cancel(
    id: Uuid,
    operations: State<'_, PluginFolderOperations>,
) -> Result<(), BridgeFailure> {
    let mut pending = operations.prepared.lock()?;
    if pending.as_ref().map(|(id, _)| *id) == Some(id) {
        pending.take();
    }
    Ok(())
}

command_family![
    take_plugin_folder_request: blocking,
    list_plugin_folders: blocking,
    plugin_folder_prepare: blocking,
    plugin_folder_approve: blocking,
    plugin_folder_cancel: blocking,
];
