use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use ticketd_connectors::{
    BrowserConnector, BrowserSignIn, Linear, check_sign_in, reads::ReadBroker,
};
use ticketd_core::connector_calls::{
    ConnectorToolKey, ConnectorToolSetting, RecentConnectorCall, ToolChoice,
};
use ticketd_core::connector_setup::{
    BrowserSignInError, LinearSourceChoice, PendingBrowserSignIn, PluginConnector,
    PluginConnectorId, ToolKind,
};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    BridgeFailure, command_dispatch::blocking, github_commands::GithubReadinessChecks,
    open_workspace, source_commands::SourceRegistry,
};

#[tauri::command]
fn list_plugin_connectors(
    sources: State<'_, SourceRegistry>,
    github: State<'_, GithubReadinessChecks>,
) -> Result<Vec<ConnectorDirectoryEntry>, BridgeFailure> {
    let (linear, notion, atlassian, linear_sources) = {
        let workspace = open_workspace()?;
        (
            workspace.plugin_connector(PluginConnectorId::Linear)?,
            workspace.plugin_connector(PluginConnectorId::Notion)?,
            workspace.plugin_connector(PluginConnectorId::Atlassian)?,
            workspace.linear_source_sign_in_choices(&sources)?,
        )
    };
    let engine = sources.engine().map_err(ticketd_core::Error::from)?;
    let readiness = github.check(&engine, "github.com", false)?;
    let connectors = vec![
        PluginConnector::github(readiness),
        linear,
        notion,
        atlassian,
    ];
    #[cfg(debug_assertions)]
    let connectors = {
        let mut connectors = connectors;
        let mut development = PluginConnector::development();
        development.last_used_at =
            open_workspace()?.connector_last_used_at(development.id.as_str())?;
        connectors.push(development);
        connectors
    };
    Ok(connectors
        .into_iter()
        .map(|connector| ConnectorDirectoryEntry {
            linear_sources: if connector.id == PluginConnectorId::Linear {
                linear_sources.clone()
            } else {
                Vec::new()
            },
            connector,
        })
        .collect())
}

#[derive(Serialize)]
struct ConnectorDirectoryEntry {
    #[serde(flatten)]
    connector: PluginConnector,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    linear_sources: Vec<LinearSourceChoice>,
}

#[tauri::command]
fn list_connector_tool_settings(
    connector_id: PluginConnectorId,
    broker: State<'_, Arc<ReadBroker>>,
) -> Result<Vec<ConnectorToolSetting>, BridgeFailure> {
    broker
        .tool_settings(connector_id.as_str())
        .map_err(Into::into)
}

#[tauri::command]
fn choose_connector_tool_settings(
    connector_id: PluginConnectorId,
    kind: ToolKind,
    tool: Option<ConnectorToolKey>,
    choice: ToolChoice,
    broker: State<'_, Arc<ReadBroker>>,
) -> Result<Vec<ConnectorToolSetting>, BridgeFailure> {
    broker
        .choose_tools(connector_id.as_str(), kind, tool, choice)
        .map_err(Into::into)
}

#[tauri::command]
fn list_recent_connector_calls(
    connector_id: PluginConnectorId,
) -> Result<Vec<RecentConnectorCall>, BridgeFailure> {
    Ok(open_workspace()?.recent_connector_calls(connector_id.as_str())?)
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
async fn share_linear_source_sign_in(
    sources: State<'_, SourceRegistry>,
    source_id: String,
    revision: String,
) -> Result<PluginConnector, BridgeFailure> {
    let registry = sources.inner().clone();
    let pending = blocking(move || {
        open_workspace()?.begin_linear_source_sign_in(&registry, &source_id, &revision)
    })
    .await??;
    let checked = Linear.check_source_sign_in(pending).await?;
    let registry = sources.inner().clone();
    blocking(move || open_workspace()?.complete_linear_source_sign_in(&registry, checked))
        .await?
        .map_err(Into::into)
}

#[tauri::command]
fn disconnect_plugin_connector(
    connector_id: PluginConnectorId,
) -> Result<PluginConnector, BridgeFailure> {
    let (connector, revoke) =
        open_workspace()?.disconnect_plugin_connector_with_grant(connector_id)?;
    if let Some(revoke) = revoke {
        // The Workspace guard has been dropped. A slow revocation cannot
        // hold the Workspace open or change the result of Disconnect.
        drop(tauri::async_runtime::spawn_blocking(move || {
            revoke.revoke()
        }));
    }
    Ok(connector)
}

#[derive(Default)]
pub(crate) struct BrowserConnectorOperations(
    Arc<Mutex<HashMap<Uuid, Arc<BrowserConnectorOperation>>>>,
);

struct BrowserConnectorOperation {
    connector: BrowserConnector,
    url: String,
    state: Mutex<BrowserOperationState>,
    cancelled: Notify,
}

#[derive(Default)]
struct BrowserOperationState {
    phase: BrowserPhase,
    prepared: Option<(BrowserSignIn, PendingBrowserSignIn)>,
}

#[derive(Default, PartialEq, Eq)]
enum BrowserPhase {
    #[default]
    Prepared,
    Opened,
    Waiting,
    Committing,
    Cancelled,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub(crate) struct BrowserConnectorPrompt {
    attempt_id: String,
    host: String,
}

fn browser_failure(error: BrowserSignInError) -> BridgeFailure {
    BridgeFailure::from(ticketd_core::Error::from(error))
}

impl BrowserConnectorOperations {
    fn get(&self, attempt_id: Uuid) -> Result<Arc<BrowserConnectorOperation>, BridgeFailure> {
        self.0
            .lock()?
            .get(&attempt_id)
            .cloned()
            .ok_or_else(|| browser_failure(BrowserSignInError::Timeout))
    }
}

#[tauri::command]
async fn prepare_plugin_connector_browser(
    connector_id: PluginConnectorId,
    operations: State<'_, BrowserConnectorOperations>,
) -> Result<BrowserConnectorPrompt, BridgeFailure> {
    let pending =
        blocking(move || open_workspace()?.begin_plugin_connector_browser_sign_in(connector_id))
            .await??;
    let connector = BrowserConnector::for_pending(&pending)?;
    let sign_in = connector.prepare().await.map_err(browser_failure)?;
    let host = sign_in.host().to_owned();
    let url = sign_in.authorization_url().to_owned();
    let attempt_id = Uuid::new_v4();
    let operation = Arc::new(BrowserConnectorOperation {
        connector,
        url,
        state: Mutex::new(BrowserOperationState {
            phase: BrowserPhase::Prepared,
            prepared: Some((sign_in, pending)),
        }),
        cancelled: Notify::new(),
    });
    operations.0.lock()?.insert(attempt_id, operation.clone());

    // Closing the window before it starts waiting still frees the listener.
    let operations = Arc::downgrade(&operations.0);
    let operation = Arc::downgrade(&operation);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(180)).await;
        let (Some(operations), Some(operation)) = (operations.upgrade(), operation.upgrade())
        else {
            return;
        };
        {
            let Ok(mut state) = operation.state.lock() else {
                return;
            };
            if !matches!(state.phase, BrowserPhase::Prepared | BrowserPhase::Opened) {
                return;
            }
            state.phase = BrowserPhase::Cancelled;
            drop(state.prepared.take());
        }
        if let Ok(mut operations) = operations.lock() {
            operations.remove(&attempt_id);
        }
    });
    Ok(BrowserConnectorPrompt {
        attempt_id: attempt_id.to_string(),
        host,
    })
}

#[tauri::command]
fn open_plugin_connector_browser(
    app: AppHandle,
    attempt_id: Uuid,
    operations: State<'_, BrowserConnectorOperations>,
) -> Result<(), BridgeFailure> {
    let operation = operations.get(attempt_id)?;
    let mut state = operation.state.lock()?;
    if matches!(
        state.phase,
        BrowserPhase::Cancelled | BrowserPhase::Committing
    ) {
        return Err(browser_failure(BrowserSignInError::Cancelled));
    }
    app.opener()
        .open_url(&operation.url, None::<&str>)
        .map_err(|_| browser_failure(BrowserSignInError::OpenFailed))?;
    if state.phase == BrowserPhase::Prepared {
        state.phase = BrowserPhase::Opened;
    }
    Ok(())
}

#[tauri::command]
async fn finish_plugin_connector_browser(
    attempt_id: Uuid,
    operations: State<'_, BrowserConnectorOperations>,
) -> Result<PluginConnector, BridgeFailure> {
    let operation = operations.get(attempt_id)?;
    let (sign_in, pending) = {
        let mut state = operation.state.lock()?;
        if state.phase != BrowserPhase::Opened {
            return Err(browser_failure(BrowserSignInError::Cancelled));
        }
        let prepared = state
            .prepared
            .take()
            .ok_or_else(|| browser_failure(BrowserSignInError::Cancelled))?;
        state.phase = BrowserPhase::Waiting;
        prepared
    };
    let result = async {
        let checked = tokio::select! {
            biased;
            _ = operation.cancelled.notified() => {
                return Err(browser_failure(BrowserSignInError::Cancelled));
            },
            checked = async {
                let grant = sign_in.finish().await.map_err(browser_failure)?;
                operation.connector.check(pending, grant).await.map_err(BridgeFailure::from)
            } => checked?,
        };
        blocking(move || {
            open_workspace()?.complete_plugin_connector_sign_in_if(checked, || {
                let Ok(mut state) = operation.state.lock() else {
                    return false;
                };
                if state.phase != BrowserPhase::Waiting {
                    return false;
                }
                state.phase = BrowserPhase::Committing;
                true
            })
        })
        .await?
        .map_err(BridgeFailure::from)
    }
    .await;
    operations.0.lock()?.remove(&attempt_id);
    result
}

#[tauri::command]
fn cancel_plugin_connector_browser(
    attempt_id: Uuid,
    operations: State<'_, BrowserConnectorOperations>,
) -> Result<bool, BridgeFailure> {
    let Some(operation) = operations.0.lock()?.get(&attempt_id).cloned() else {
        return Ok(false);
    };
    {
        let mut state = operation.state.lock()?;
        if state.phase == BrowserPhase::Committing {
            return Ok(false);
        }
        state.phase = BrowserPhase::Cancelled;
        drop(state.prepared.take());
    }
    operation.cancelled.notify_one();
    operations.0.lock()?.remove(&attempt_id);
    Ok(true)
}

command_family![
    list_plugin_connectors: blocking,
    list_connector_tool_settings: blocking,
    choose_connector_tool_settings: blocking,
    list_recent_connector_calls: blocking,
    connect_plugin_connector,
    share_linear_source_sign_in,
    disconnect_plugin_connector: blocking,
    prepare_plugin_connector_browser,
    open_plugin_connector_browser: blocking,
    finish_plugin_connector_browser,
    cancel_plugin_connector_browser: blocking,
];
