use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use ticketd_connectors::{
    BrowserConnector, BrowserSignIn, FolderRemote, Linear, check_sign_in, reads::ReadBroker,
};
use ticketd_core::connector_calls::{
    ConnectorToolKey, ConnectorToolSetting, RecentConnectorCall, ToolChoice,
};
use ticketd_core::connector_setup::{
    BrowserSignInError, FolderConnectorView, LinearSourceChoice, PendingBrowserSignIn,
    PluginConnector, PluginConnectorId, ToolKind,
};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    BridgeFailure,
    command_dispatch::blocking,
    github_commands::GithubReadinessChecks,
    open_workspace,
    plugin_folder_commands::{self, FolderChanges},
    source_commands::SourceRegistry,
};

#[derive(Serialize)]
#[serde(untagged)]
enum ConnectorView {
    BuiltIn(PluginConnector),
    Folder(Box<FolderConnectorView>),
}

#[tauri::command]
fn list_plugin_connectors(
    sources: State<'_, SourceRegistry>,
    github: State<'_, GithubReadinessChecks>,
    operations: State<'_, plugin_folder_commands::PluginFolderOperations>,
) -> Result<Vec<ConnectorDirectoryEntry>, BridgeFailure> {
    let (linear, notion, atlassian, mut linear_sources) = {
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
    let mut connectors: Vec<_> = connectors
        .into_iter()
        .map(|connector| ConnectorDirectoryEntry {
            linear_sources: if connector.id == PluginConnectorId::Linear {
                std::mem::take(&mut linear_sources)
            } else {
                Vec::new()
            },
            connector: ConnectorView::BuiltIn(connector),
        })
        .collect();
    connectors.extend(
        plugin_folder_commands::connector_views(&sources.plugins(), &operations)?
            .into_iter()
            .map(|connector| ConnectorDirectoryEntry {
                connector: ConnectorView::Folder(Box::new(connector)),
                linear_sources: Vec::new(),
            }),
    );
    Ok(connectors)
}

#[derive(Serialize)]
struct ConnectorDirectoryEntry {
    #[serde(flatten)]
    connector: ConnectorView,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    linear_sources: Vec<LinearSourceChoice>,
}

#[tauri::command]
fn list_connector_tool_settings(
    connector_id: String,
    broker: State<'_, Arc<ReadBroker>>,
) -> Result<Vec<ConnectorToolSetting>, BridgeFailure> {
    broker
        .tool_settings(connector_id.as_str())
        .map_err(Into::into)
}

#[tauri::command]
fn choose_connector_tool_settings(
    connector_id: String,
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
    connector_id: String,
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
async fn connect_folder_connector(
    connector_id: String,
    values: BTreeMap<String, String>,
    sources: State<'_, SourceRegistry>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
) -> Result<FolderConnectorView, BridgeFailure> {
    let registry = sources.plugins();
    let find = registry.clone();
    let (plugin, entry) =
        blocking(move || plugin_folder_commands::find_connector(&find, &connector_id)).await??;
    let broker = broker.inner().clone();
    let changes_recovered = changes.0;
    if entry.program().is_some() {
        return connect_program_connector(
            registry,
            plugin,
            entry,
            values,
            broker,
            changes_recovered,
        )
        .await;
    }
    let use_plugin = plugin.clone();
    let use_entry = entry.clone();
    let pending = blocking(move || {
        open_workspace()?
            .begin_folder_connector_sign_in(use_plugin, &use_entry, values)
            .map_err(BridgeFailure::from)
    })
    .await??;
    let adapter = FolderRemote::new(registry.clone(), plugin.clone(), entry.clone(), Vec::new())
        .ok_or("The plugin connector is unavailable.")?;
    let checked = adapter.check_sign_in(pending).await.map_err(|error| {
        let message =
            "Could not connect to the plugin’s server. Check the address and sign-in values.";
        BridgeFailure::coded(error.bridge_code(), message.into())
    })?;
    blocking(move || {
        let view = open_workspace()?.complete_folder_connector_sign_in(checked, &registry)?;
        plugin_folder_commands::register(&broker, &registry, plugin, entry, changes_recovered)?;
        Ok(view)
    })
    .await?
}

async fn connect_program_connector(
    registry: ticketd_core::plugins::PluginRegistry,
    plugin: ticketd_core::plugins::ApprovedPlugin,
    entry: ticketd_core::plugins::ServerEntry,
    values: BTreeMap<String, String>,
    broker: Arc<ReadBroker>,
    changes_recovered: bool,
) -> Result<FolderConnectorView, BridgeFailure> {
    let candidate = plugin.clone();
    let server = entry.clone();
    let pending = blocking(move || {
        open_workspace()?
            .begin_program_connector_sign_in(candidate, &server, values)
            .map_err(BridgeFailure::from)
    })
    .await??;
    complete_program_connector(registry, plugin, entry, pending, broker, changes_recovered).await
}

pub(super) async fn complete_program_connector(
    registry: ticketd_core::plugins::PluginRegistry,
    plugin: ticketd_core::plugins::ApprovedPlugin,
    entry: ticketd_core::plugins::ServerEntry,
    pending: ticketd_core::connector_setup::PendingProgramSignIn,
    broker: Arc<ReadBroker>,
    changes_recovered: bool,
) -> Result<FolderConnectorView, BridgeFailure> {
    use ticketd_core::{connector_setup::ProgramAccount, plugins::Purpose};

    let trial = registry
        .try_program_at_approval(&plugin, &entry.name, Purpose::Tools, pending.given())
        .await
        .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
    let inventory = trial.program().tools();
    let adapter = FolderRemote::new(registry.clone(), plugin.clone(), entry.clone(), Vec::new())
        .ok_or("The plugin connector is unavailable.")?;
    let tools = adapter.review_inventory(&inventory).map_err(|error| {
        BridgeFailure::coded(
            error.bridge_code(),
            "The program returned a tool list that does not match its plugin folder.".into(),
        )
    })?;
    trial
        .end()
        .await
        .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
    let account = if entry.tickets.is_some() {
        let trial = registry
            .try_program_at_approval(&plugin, &entry.name, Purpose::Tickets, pending.given())
            .await
            .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
        let account = ProgramAccount::check(trial.program())
            .await
            .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
        trial
            .end()
            .await
            .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
        Some(account)
    } else {
        None
    };
    blocking(move || {
        let view = open_workspace()?
            .complete_program_connector_sign_in(pending, &registry, tools, account)?;
        registry
            .end_wait(&plugin.folder.name, &entry.name, Purpose::Tools)
            .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
        registry.remember_program_tools(&plugin, &entry.name, &inventory);
        plugin_folder_commands::register(&broker, &registry, plugin, entry, changes_recovered)?;
        Ok(view)
    })
    .await?
}

#[tauri::command]
async fn retry_program_connector(
    connector_id: String,
    sources: State<'_, SourceRegistry>,
    operations: State<'_, plugin_folder_commands::PluginFolderOperations>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
) -> Result<(), BridgeFailure> {
    use ticketd_core::plugins::Purpose;

    let registry = sources.plugins();
    let find = registry.clone();
    let id = connector_id.clone();
    let (plugin, entry) =
        blocking(move || plugin_folder_commands::find_connector(&find, &id)).await??;
    if entry.program().is_none() {
        return Err(BridgeFailure::rejected(
            "Choose a connector that runs a program.",
        ));
    }
    registry
        .end(&plugin.folder.name, &entry.name, Purpose::Tools)
        .await;
    let result = plugin_folder_commands::refresh_connector(&registry, &plugin, &entry).await;
    match result {
        Ok(()) => {
            operations.resume_failures.lock()?.remove(&connector_id);
            let broker = broker.inner().clone();
            let recovered = changes.0;
            blocking(move || {
                plugin_folder_commands::register(&broker, &registry, plugin, entry, recovered)
            })
            .await?
        }
        Err(error) => {
            operations
                .resume_failures
                .lock()?
                .insert(connector_id, error.message.clone());
            Err(error)
        }
    }
}

#[tauri::command]
fn list_program_source_sign_ins(
    sources: State<'_, SourceRegistry>,
    connector_id: String,
) -> Result<Vec<ticketd_core::source::PluginSignInChoice>, BridgeFailure> {
    let (plugin, entry) =
        plugin_folder_commands::find_connector(&sources.plugins(), &connector_id)?;
    Ok(open_workspace()?.program_connector_source_choices(&plugin, &entry)?)
}

#[tauri::command]
async fn share_program_source_sign_in(
    sources: State<'_, SourceRegistry>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
    connector_id: String,
    source_id: String,
    revision: String,
    approval: String,
) -> Result<FolderConnectorView, BridgeFailure> {
    let registry = sources.plugins();
    let find = registry.clone();
    let (plugin, entry, pending) = blocking(move || {
        let (plugin, entry) = plugin_folder_commands::find_connector(&find, &connector_id)?;
        if plugin.approval_id() != approval {
            return Err(BridgeFailure::rejected(
                "The plugin changed. Choose the sign-in again.",
            ));
        }
        let pending = open_workspace()?.begin_program_connector_source_sign_in(
            plugin.clone(),
            &entry,
            &source_id,
            &revision,
        )?;
        Ok((plugin, entry, pending))
    })
    .await??;
    complete_program_connector(
        registry,
        plugin,
        entry,
        pending,
        broker.inner().clone(),
        changes.0,
    )
    .await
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
    connector_id: String,
    sources: State<'_, SourceRegistry>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
) -> Result<ConnectorView, BridgeFailure> {
    if connector_id.starts_with("plugin:") {
        let registry = sources.plugins();
        let (plugin, entry) = plugin_folder_commands::find_connector(&registry, &connector_id)?;
        use ticketd_core::plugins::Purpose;
        if entry.program().is_some() {
            registry
                .end_wait(&plugin.folder.name, &entry.name, Purpose::Tools)
                .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
        }
        let view = open_workspace()?.disconnect_folder_connector(&plugin, &entry)?;
        if entry.program().is_some() {
            registry
                .end_wait(&plugin.folder.name, &entry.name, Purpose::Tools)
                .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
        }
        plugin_folder_commands::register(&broker, &registry, plugin, entry, changes.0)?;
        return Ok(ConnectorView::Folder(Box::new(view)));
    }
    let connector_id: PluginConnectorId =
        serde_json::from_value(serde_json::Value::String(connector_id))
            .map_err(|_| BridgeFailure::rejected("The connector is unavailable."))?;
    let (connector, revoke) =
        open_workspace()?.disconnect_plugin_connector_with_grant(connector_id)?;
    if let Some(revoke) = revoke {
        // The Workspace guard has been dropped. A slow revocation cannot
        // hold the Workspace open or change the result of Disconnect.
        drop(tauri::async_runtime::spawn_blocking(move || {
            revoke.revoke()
        }));
    }
    Ok(ConnectorView::BuiltIn(connector))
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
    connect_folder_connector,
    retry_program_connector,
    list_program_source_sign_ins: blocking,
    share_program_source_sign_in,
    share_linear_source_sign_in,
    disconnect_plugin_connector: blocking,
    prepare_plugin_connector_browser,
    open_plugin_connector_browser: blocking,
    finish_plugin_connector_browser,
    cancel_plugin_connector_browser: blocking,
];
