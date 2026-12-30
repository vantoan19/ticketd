use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use ticketd_connectors::{
    BrowserConnector, BrowserSignIn, FolderConnect, FolderRemote, Linear, check_sign_in,
    reads::ReadBroker,
};
use ticketd_core::connector_calls::{
    ConnectorToolKey, ConnectorToolSetting, RecentConnectorCall, ToolChoice,
};
use ticketd_core::connector_setup::{
    BrowserGrant, BrowserRevocation, BrowserSignInError, CheckedConnectorSignIn,
    CheckedFolderSignIn, ConnectorFailure, FolderConnectorView, LinearSourceChoice,
    PendingBrowserSignIn, PendingFolderSignIn, PluginConnector, PluginConnectorId, ToolKind,
};
use ticketd_core::plugins::{ApprovedPlugin, PluginRegistry, ServerEntry};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    BridgeFailure,
    command_dispatch::blocking,
    github_commands::GithubReadinessChecks,
    open_workspace,
    plugin_folder_commands::{self, FolderChanges, FolderConnectorStatus},
    source_commands::SourceRegistry,
};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum ConnectorView {
    BuiltIn(PluginConnector),
    Folder(Box<FolderConnectorStatus>),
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

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub(crate) struct ConnectorDirectoryEntry {
    #[serde(flatten)]
    pub(crate) connector: ConnectorView,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, as = "Option<_>"))]
    pub(crate) linear_sources: Vec<LinearSourceChoice>,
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

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum FolderConnectResult {
    Folder(Box<FolderConnectorStatus>),
    Browser(BrowserConnectorPrompt),
}

#[tauri::command]
async fn connect_folder_connector(
    connector_id: String,
    values: BTreeMap<String, String>,
    sources: State<'_, SourceRegistry>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
    operations: State<'_, BrowserConnectorOperations>,
) -> Result<FolderConnectResult, BridgeFailure> {
    let registry = sources.plugins();
    let find = registry.clone();
    let (plugin, entry) =
        blocking(move || plugin_folder_commands::find_connector(&find, &connector_id)).await??;
    let broker = broker.inner().clone();
    let changes_recovered = changes.0;
    if entry.program().is_some() {
        let view =
            connect_program_connector(registry, plugin, entry, values, broker, changes_recovered)
                .await?;
        return Ok(FolderConnectResult::Folder(Box::new(view.into())));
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
    match adapter
        .connect(pending)
        .await
        .map_err(folder_connection_failure)?
    {
        FolderConnect::Checked(checked) => {
            let view = blocking(move || {
                let view =
                    open_workspace()?.complete_folder_connector_sign_in(*checked, &registry)?;
                plugin_folder_commands::register(
                    &broker,
                    &registry,
                    plugin,
                    entry,
                    changes_recovered,
                )?;
                Ok::<_, BridgeFailure>(view)
            })
            .await??;
            Ok(FolderConnectResult::Folder(Box::new(view.into())))
        }
        FolderConnect::Browser(browser) => {
            let (sign_in, pending) = *browser;
            let approval = Arc::new(HostedApproval { registry, plugin });
            let prepared = BrowserPreparation::Hosted(Box::new(HostedBrowserPreparation {
                adapter,
                approval,
                entry,
                pending,
            }));
            operations
                .prepare(sign_in, prepared)
                .map(FolderConnectResult::Browser)
        }
    }
}

fn folder_connection_failure(error: ticketd_core::Error) -> BridgeFailure {
    if let ticketd_core::Error::ConnectorSignIn(ConnectorFailure::Browser(_)) = &error {
        return error.into();
    }
    BridgeFailure::coded(
        error.bridge_code(),
        "Could not connect to the plugin’s server. Check the address and sign-in values.".into(),
    )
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
    if entry.program().is_some() {
        registry
            .end(&plugin.folder.name, &entry.name, Purpose::Tools)
            .await;
    }
    plugin_folder_commands::refresh_resumed_connector(
        &registry,
        &plugin,
        &entry,
        &operations,
        broker.inner(),
        changes.0,
        None,
    )
    .await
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
        let _retire_hosted = broker.retire_hosted_session(&connector_id);
        let (view, revoke) =
            open_workspace()?.disconnect_folder_connector_with_grant(&plugin, &entry)?;
        revoke_browser_grant(revoke);
        if entry.program().is_some() {
            registry
                .end_wait(&plugin.folder.name, &entry.name, Purpose::Tools)
                .map_err(|error| BridgeFailure::rejected(error.to_string()))?;
        }
        plugin_folder_commands::register(&broker, &registry, plugin, entry, changes.0)?;
        return Ok(ConnectorView::Folder(Box::new(view.into())));
    }
    let connector_id: PluginConnectorId =
        serde_json::from_value(serde_json::Value::String(connector_id))
            .map_err(|_| BridgeFailure::rejected("The connector is unavailable."))?;
    let _retire_hosted = broker.retire_hosted_session(connector_id.as_str());
    let (connector, revoke) =
        open_workspace()?.disconnect_plugin_connector_with_grant(connector_id)?;
    revoke_browser_grant(revoke);
    Ok(ConnectorView::BuiltIn(connector))
}

fn revoke_browser_grant(revoke: Option<BrowserRevocation>) {
    if let Some(revoke) = revoke {
        // The Workspace guard has been dropped. A slow revocation cannot
        // hold the Workspace open or change the result of Disconnect.
        drop(tauri::async_runtime::spawn_blocking(move || {
            revoke.revoke()
        }));
    }
}

#[derive(Default)]
pub(crate) struct BrowserConnectorOperations(
    Arc<Mutex<HashMap<Uuid, Arc<BrowserConnectorOperation>>>>,
);

struct BrowserConnectorOperation {
    approval: Option<Arc<HostedApproval>>,
    url: String,
    state: Mutex<BrowserOperationState>,
    cancelled: Notify,
}

#[derive(Default)]
struct BrowserOperationState {
    phase: BrowserPhase,
    prepared: Option<(BrowserSignIn, BrowserPreparation)>,
}

enum BrowserPreparation {
    BuiltIn(Box<(BrowserConnector, PendingBrowserSignIn)>),
    Hosted(Box<HostedBrowserPreparation>),
}

struct HostedApproval {
    registry: PluginRegistry,
    plugin: ApprovedPlugin,
}

struct HostedBrowserPreparation {
    adapter: FolderRemote,
    approval: Arc<HostedApproval>,
    entry: ServerEntry,
    pending: PendingFolderSignIn,
}

enum CheckedBrowserConnection {
    BuiltIn(Box<CheckedConnectorSignIn>),
    Hosted {
        checked: Box<CheckedFolderSignIn>,
        approval: Arc<HostedApproval>,
        entry: Box<ServerEntry>,
    },
}

impl BrowserPreparation {
    async fn check(self, grant: BrowserGrant) -> Result<CheckedBrowserConnection, BridgeFailure> {
        match self {
            Self::BuiltIn(prepared) => {
                let (connector, pending) = *prepared;
                let checked = connector.check(pending, grant).await?;
                Ok(CheckedBrowserConnection::BuiltIn(Box::new(checked)))
            }
            Self::Hosted(prepared) => {
                let HostedBrowserPreparation {
                    adapter,
                    approval,
                    entry,
                    pending,
                } = *prepared;
                let checked = adapter
                    .check_browser(pending, grant)
                    .await
                    .map_err(folder_connection_failure)?;
                Ok(CheckedBrowserConnection::Hosted {
                    checked: Box::new(checked),
                    approval,
                    entry: Box::new(entry),
                })
            }
        }
    }
}

impl BrowserConnectorOperation {
    fn begin_commit(&self) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.phase != BrowserPhase::Waiting {
            return false;
        }
        state.phase = BrowserPhase::Committing;
        true
    }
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

    fn prepare(
        &self,
        sign_in: BrowserSignIn,
        prepared: BrowserPreparation,
    ) -> Result<BrowserConnectorPrompt, BridgeFailure> {
        let approval = match &prepared {
            BrowserPreparation::BuiltIn(_) => None,
            BrowserPreparation::Hosted(hosted) => Some(Arc::clone(&hosted.approval)),
        };
        let host = sign_in.host().to_owned();
        let url = sign_in.authorization_url().to_owned();
        let attempt_id = Uuid::new_v4();
        let operation = Arc::new(BrowserConnectorOperation {
            approval,
            url,
            state: Mutex::new(BrowserOperationState {
                phase: BrowserPhase::Prepared,
                prepared: Some((sign_in, prepared)),
            }),
            cancelled: Notify::new(),
        });
        self.0.lock()?.insert(attempt_id, operation.clone());

        // Closing the window before it starts waiting still frees the listener.
        let operations = Arc::downgrade(&self.0);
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
    operations.prepare(
        sign_in,
        BrowserPreparation::BuiltIn(Box::new((connector, pending))),
    )
}

#[tauri::command]
fn open_plugin_connector_browser(
    app: AppHandle,
    attempt_id: Uuid,
    operations: State<'_, BrowserConnectorOperations>,
) -> Result<(), BridgeFailure> {
    let operation = operations.get(attempt_id)?;
    // Hold the approval through the browser handoff. The commit path also
    // takes approval before locking the attempt state.
    let _approval = if let Some(approval) = &operation.approval {
        match approval.registry.approval_lease(&approval.plugin) {
            Ok(Some(lease)) => Some(lease),
            Ok(None) => {
                operations.cancel(attempt_id)?;
                return Err(ticketd_core::Error::from(ConnectorFailure::Changed).into());
            }
            Err(_) => {
                operations.cancel(attempt_id)?;
                return Err(browser_failure(BrowserSignInError::Unavailable));
            }
        }
    } else {
        None
    };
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
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
) -> Result<ConnectorView, BridgeFailure> {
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
                pending.check(grant).await
            } => checked?,
        };
        let broker = broker.inner().clone();
        let changes_recovered = changes.0;
        blocking(move || match checked {
            CheckedBrowserConnection::BuiltIn(checked) => {
                let connector = open_workspace()?
                    .complete_plugin_connector_sign_in_if(*checked, || operation.begin_commit())?;
                Ok(ConnectorView::BuiltIn(connector))
            }
            CheckedBrowserConnection::Hosted {
                checked,
                approval,
                entry,
            } => {
                let view = open_workspace()?.complete_folder_connector_sign_in_if(
                    *checked,
                    &approval.registry,
                    || operation.begin_commit(),
                )?;
                plugin_folder_commands::register(
                    &broker,
                    &approval.registry,
                    approval.plugin.clone(),
                    *entry,
                    changes_recovered,
                )?;
                Ok(ConnectorView::Folder(Box::new(view.into())))
            }
        })
        .await?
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
    operations.cancel(attempt_id)
}

impl BrowserConnectorOperations {
    fn cancel(&self, attempt_id: Uuid) -> Result<bool, BridgeFailure> {
        let Some(operation) = self.0.lock()?.get(&attempt_id).cloned() else {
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
        self.0.lock()?.remove(&attempt_id);
        Ok(true)
    }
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

#[cfg(test)]
mod browser_operation_tests {
    use super::*;

    #[test]
    fn a_cancelled_attempt_cannot_admit_a_checked_sign_in() {
        let (operations, id, operation) = waiting_attempt();
        assert!(operations.cancel(id).unwrap());
        assert!(!operation.begin_commit());
        assert!(operations.get(id).is_err());
    }

    #[test]
    fn cancellation_leaves_an_admitted_commit_in_progress() {
        let (operations, id, operation) = waiting_attempt();
        assert!(operation.begin_commit());
        assert!(!operations.cancel(id).unwrap());
        assert!(operations.get(id).is_ok());
    }

    #[test]
    fn a_hosted_prompt_only_serializes_the_attempt_and_host() {
        let prompt = FolderConnectResult::Browser(BrowserConnectorPrompt {
            attempt_id: Uuid::nil().to_string(),
            host: "accounts.example.test".into(),
        });
        assert_eq!(
            serde_json::to_value(prompt).unwrap(),
            serde_json::json!({
                "attempt_id": Uuid::nil().to_string(),
                "host": "accounts.example.test",
            })
        );
    }

    fn waiting_attempt() -> (
        BrowserConnectorOperations,
        Uuid,
        Arc<BrowserConnectorOperation>,
    ) {
        let operation = Arc::new(BrowserConnectorOperation {
            approval: None,
            url: "https://accounts.example.test/authorize".into(),
            state: Mutex::new(BrowserOperationState {
                phase: BrowserPhase::Waiting,
                prepared: None,
            }),
            cancelled: Notify::new(),
        });
        let operations = BrowserConnectorOperations::default();
        let id = Uuid::new_v4();
        operations.0.lock().unwrap().insert(id, operation.clone());
        (operations, id, operation)
    }
}
