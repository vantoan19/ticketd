use tauri::State;
use ticketd_connectors::{Linear, check_sign_in};
use ticketd_core::connector_setup::{PluginConnector, PluginConnectorId};

use crate::{
    BridgeFailure, command_dispatch::blocking, github_commands::GithubReadinessChecks,
    open_workspace, source_commands::SourceRegistry,
};

#[tauri::command]
fn list_plugin_connectors(
    sources: State<'_, SourceRegistry>,
    github: State<'_, GithubReadinessChecks>,
) -> Result<Vec<PluginConnector>, BridgeFailure> {
    let linear = open_workspace()?.linear_connector()?;
    let engine = sources.engine().map_err(ticketd_core::Error::from)?;
    let readiness = github.check(&engine, "github.com", false)?;
    Ok(vec![PluginConnector::github(readiness), linear])
}

#[tauri::command]
async fn connect_plugin_connector(
    connector_id: PluginConnectorId,
    key: String,
) -> Result<PluginConnector, BridgeFailure> {
    let pending =
        blocking(move || open_workspace()?.begin_plugin_connector_sign_in(connector_id, key))
            .await??;
    let checked = check_sign_in(pending, &Linear).await?;
    blocking(move || open_workspace()?.complete_plugin_connector_sign_in(checked))
        .await?
        .map_err(Into::into)
}

#[tauri::command]
fn disconnect_plugin_connector(
    connector_id: PluginConnectorId,
) -> Result<PluginConnector, BridgeFailure> {
    open_workspace()?
        .disconnect_plugin_connector(connector_id)
        .map_err(Into::into)
}

command_family![
    list_plugin_connectors: blocking,
    connect_plugin_connector,
    disconnect_plugin_connector: blocking,
];
