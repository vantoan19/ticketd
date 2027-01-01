use std::{
    collections::{BTreeMap, VecDeque},
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use ticketd_connectors::{FolderRemote, reads::ReadBroker};
use ticketd_core::{
    connector_setup::{ConnectorId, FolderConnectorView, ProgramAccount},
    plugins::{
        ApprovedPlugin, Folder, FolderError, Logo, PluginLogos, PluginRegistry, PluginReview,
        PreparedPlugin, ProgramTrial, Purpose, ServerEntry, StartError,
    },
};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::{BridgeFailure, command_dispatch::blocking, source_commands::SourceRegistry};

pub(crate) struct FolderChanges(pub(crate) bool);

pub(crate) fn find_connector(
    registry: &PluginRegistry,
    connector_id: &str,
) -> Result<(ApprovedPlugin, ServerEntry), BridgeFailure> {
    registry
        .list()
        .map_err(failure)?
        .into_iter()
        .filter(|plugin| !plugin.changes_pending)
        .find_map(|plugin| {
            let entry = plugin
                .folder
                .servers
                .iter()
                .find(|entry| {
                    ConnectorId::from_plugin(&plugin.folder, &entry.name)
                        .is_some_and(|id| id.as_str() == connector_id)
                })?
                .clone();
            Some((plugin, entry))
        })
        .ok_or_else(|| {
            BridgeFailure::rejected("Open Settings → Plugins and check this plugin is available.")
        })
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub(crate) struct FolderConnectorStatus {
    #[serde(flatten)]
    view: FolderConnectorView,
    refresh_failure: Option<BridgeFailure>,
    refresh_checking: bool,
}

impl From<FolderConnectorView> for FolderConnectorStatus {
    fn from(view: FolderConnectorView) -> Self {
        Self {
            view,
            refresh_failure: None,
            refresh_checking: false,
        }
    }
}

pub(crate) fn connector_views(
    registry: &PluginRegistry,
    operations: &PluginFolderOperations,
) -> Result<Vec<FolderConnectorStatus>, BridgeFailure> {
    let plugins = registry.list().map_err(failure)?;
    let workspace = crate::open_workspace()?;
    let mut views = Vec::new();
    for plugin in plugins
        .into_iter()
        .filter(|plugin| !plugin.removal_pending && !plugin.name_reserved)
    {
        for entry in &plugin.folder.servers {
            let mut view = workspace.folder_connector_view(&plugin, entry)?;
            view.plugin_changes_pending = plugin.changes_pending;
            let (refresh_checking, refresh_failure) = if plugin.changes_pending {
                (false, None)
            } else {
                operations.refresh_status(
                    &view.id,
                    &plugin.approval_id(),
                    view.binding_revision,
                    view.refresh_pending,
                )?
            };
            if entry.program.is_some()
                && !plugin.changes_pending
                && let Some(stopped) =
                    [Purpose::Tools, Purpose::Tickets]
                        .into_iter()
                        .find(|purpose| {
                            registry.program_stopped(
                                &plugin.folder.name,
                                &entry.name,
                                purpose.clone(),
                            )
                        })
            {
                view.program_stopped = true;
                view.program_last_message =
                    registry.program_last_message(&plugin.folder.name, &entry.name, stopped);
            }
            views.push(FolderConnectorStatus {
                view,
                refresh_failure,
                refresh_checking,
            });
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
    register_from(
        crate::open_workspace()?,
        broker,
        registry,
        plugin,
        entry,
        changes_recovered,
    )
}

fn register_from(
    workspace: ticketd_core::WorkspaceGuard,
    broker: &ReadBroker,
    registry: &PluginRegistry,
    plugin: ApprovedPlugin,
    entry: ServerEntry,
    changes_recovered: bool,
) -> Result<(), BridgeFailure> {
    let id = ConnectorId::from_plugin(&plugin.folder, &entry.name)
        .ok_or("The plugin connector is unavailable.")?;
    let tools = workspace.folder_connector_tools(&id, &plugin.revision)?;
    drop(workspace);
    let _approval = registry
        .approval_lease(&plugin)
        .map_err(failure)?
        .ok_or_else(|| BridgeFailure::rejected("The plugin approval changed."))?;
    if let Some(adapter) = FolderRemote::new(registry.clone(), plugin, entry, tools) {
        broker.register_remote_connector(Arc::new(adapter), changes_recovered);
    }
    Ok(())
}

pub(crate) fn register_approved(
    app: &AppHandle,
    broker: &Arc<ReadBroker>,
    registry: &PluginRegistry,
    changes_recovered: bool,
) -> Result<(), BridgeFailure> {
    let mut interrupted = Vec::new();
    for plugin in registry.look().map_err(failure)? {
        interrupted.extend(restore_connectors(
            crate::open_workspace,
            broker,
            registry,
            &plugin,
            changes_recovered,
        ));
    }
    resume_refreshes(app, broker, registry, changes_recovered, interrupted);
    Ok(())
}

// A linked folder can be paused before startup or while Settings is open.
// Both paths must restore the same adapters and resume interrupted refreshes.
fn restore_connectors(
    open: impl Fn() -> Result<ticketd_core::WorkspaceGuard, ticketd_core::Error>,
    broker: &ReadBroker,
    registry: &PluginRegistry,
    plugin: &ApprovedPlugin,
    changes_recovered: bool,
) -> Vec<(ApprovedPlugin, ServerEntry, Uuid)> {
    let mut interrupted = Vec::new();
    if plugin.changes_pending || plugin.removal_pending {
        return interrupted;
    }
    for entry in &plugin.folder.servers {
        let workspace = match open().and_then(|workspace| {
            let revision = workspace.folder_connector_refresh_revision(plugin, entry)?;
            Ok((workspace, revision))
        }) {
            Ok((_, Some(binding))) => {
                interrupted.push((plugin.clone(), entry.clone(), binding));
                continue;
            }
            Ok((workspace, None)) => workspace,
            Err(error) => {
                tracing::warn!(
                    error_kind = error.kind().code(),
                    plugin_id = %plugin.folder.name,
                    "could not read an approved plugin connector"
                );
                continue;
            }
        };
        if let Err(error) = register_from(
            workspace,
            broker,
            registry,
            plugin.clone(),
            entry.clone(),
            changes_recovered,
        ) {
            tracing::warn!(
                error_kind = error.code,
                plugin_id = %plugin.folder.name,
                "could not load an approved plugin connector"
            );
        }
    }

    interrupted
}

fn resume_refreshes(
    app: &AppHandle,
    broker: &Arc<ReadBroker>,
    registry: &PluginRegistry,
    changes_recovered: bool,
    interrupted: Vec<(ApprovedPlugin, ServerEntry, Uuid)>,
) {
    if !interrupted.is_empty() {
        tauri::async_runtime::spawn(refresh_approved_connectors(
            app.clone(),
            broker.clone(),
            registry.clone(),
            changes_recovered,
            interrupted,
        ));
    }
}

fn refresh_approved_connectors(
    app: AppHandle,
    broker: Arc<ReadBroker>,
    registry: PluginRegistry,
    changes_recovered: bool,
    pending: Vec<(ApprovedPlugin, ServerEntry, Uuid)>,
) -> impl Future<Output = ()> {
    // Reserve every connector before the Workspace can list it, including
    // jobs waiting for one of the background refresh slots.
    let operations = app.state::<PluginFolderOperations>();
    let jobs: Vec<_> = pending
        .into_iter()
        .filter_map(|(plugin, entry, binding)| {
            let id = ConnectorId::from_plugin(&plugin.folder, &entry.name)?;
            match operations.begin_refresh(id.as_str(), plugin.approval_id(), binding) {
                Ok(attempt) => Some((plugin, entry, RefreshReservation { binding, attempt })),
                Err(error) => {
                    tracing::warn!(
                        error_kind = error.code,
                        plugin_id = %plugin.folder.name,
                        server = %entry.name,
                        "could not queue an approved plugin connector"
                    );
                    None
                }
            }
        })
        .collect();
    if !jobs.is_empty() {
        notify_connector_directory(&app);
    }
    async move {
        run_refresh_jobs(jobs.into_iter().map(|(plugin, entry, reservation)| {
            let app = app.clone();
            let broker = broker.clone();
            let registry = registry.clone();
            async move {
                let operations = app.state::<PluginFolderOperations>();
                if let Err(error) = refresh_resumed_connector(
                    &registry,
                    &plugin,
                    &entry,
                    &operations,
                    &broker,
                    changes_recovered,
                    Some(reservation),
                )
                .await
                {
                    tracing::warn!(
                        error_kind = error.code,
                        plugin_id = %plugin.folder.name,
                        server = %entry.name,
                        "could not resume an approved plugin connector"
                    );
                }
                // Failed checks can update only in-memory status. Notify the
                // directory after completion even when SQLite did not change.
                notify_connector_directory(&app);
            }
        }))
        .await;
    }
}

fn notify_connector_directory(app: &AppHandle) {
    if app
        .emit_to("main", "workspace-read-changed", "connector-directory")
        .is_err()
    {
        tracing::warn!("could not notify the desktop of a plugin connector check");
    }
}

const MAX_CONCURRENT_REFRESHES: usize = 8;

async fn run_refresh_jobs(
    jobs: impl IntoIterator<Item = impl Future<Output = ()> + Send + 'static>,
) {
    let mut running = JoinSet::new();
    let mut jobs = jobs.into_iter();
    for job in jobs.by_ref().take(MAX_CONCURRENT_REFRESHES) {
        running.spawn(job);
    }
    while let Some(result) = running.join_next().await {
        if let Err(error) = result {
            tracing::warn!(%error, "plugin connector refresh task did not finish");
        }
        if let Some(job) = jobs.next() {
            running.spawn(job);
        }
    }
}

#[derive(Default)]
pub(crate) struct PluginFolderOperations {
    requests: Mutex<VecDeque<PathBuf>>,
    prepared: Mutex<BTreeMap<Uuid, PreparedPlugin>>,
    refreshes: Mutex<BTreeMap<String, ConnectorRefresh>>,
}

struct ConnectorRefresh {
    attempt: Uuid,
    approval: String,
    binding: Uuid,
    failure: Option<BridgeFailure>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub(crate) struct PluginFolderReview {
    id: Uuid,
    folder: Folder,
    logos: PluginLogos,
    origin: PathBuf,
    revision: String,
    approval_id: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<_>"))]
    bundle: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    update: Option<PluginReview>,
}

impl PluginFolderOperations {
    pub(crate) fn at_launch() -> Self {
        // The main window drains the queue when its listener is ready.
        let cwd = std::env::current_dir().unwrap_or_default();
        Self {
            requests: Mutex::new(bundle_arguments(std::env::args_os(), &cwd).collect()),
            ..Self::default()
        }
    }

    fn begin_refresh(
        &self,
        connector_id: &str,
        approval: String,
        binding: Uuid,
    ) -> Result<Uuid, BridgeFailure> {
        let attempt = Uuid::new_v4();
        self.refreshes.lock()?.insert(
            connector_id.into(),
            ConnectorRefresh {
                attempt,
                approval,
                binding,
                failure: None,
            },
        );
        Ok(attempt)
    }

    fn refresh_status(
        &self,
        connector_id: &str,
        approval: &str,
        binding: Option<Uuid>,
        pending: bool,
    ) -> Result<(bool, Option<BridgeFailure>), BridgeFailure> {
        let refreshes = self.refreshes.lock()?;
        let Some(refresh) = refreshes
            .get(connector_id)
            .filter(|refresh| binding.is_some() && approval == refresh.approval)
        else {
            return Ok((false, None));
        };
        let matches_binding = binding == Some(refresh.binding);
        // Rebinding changes the revision before the tool check finishes, while
        // the replacement binding still marks its inventory as pending.
        let checking = refresh.failure.is_none() && (matches_binding || pending);
        let failure = matches_binding.then(|| refresh.failure.clone()).flatten();
        Ok((checking, failure))
    }

    fn finish_refresh(
        &self,
        connector_id: &str,
        attempt: Uuid,
        binding: Uuid,
        result: &Result<(), BridgeFailure>,
    ) -> Result<(), BridgeFailure> {
        let mut refreshes = self.refreshes.lock()?;
        if let Some(refresh) = refreshes.get_mut(connector_id)
            && refresh.attempt == attempt
        {
            match result {
                Ok(()) => {
                    refreshes.remove(connector_id);
                }
                Err(error) => {
                    refresh.binding = binding;
                    refresh.failure = Some(error.clone());
                }
            }
        }
        Ok(())
    }

    fn queue_request(&self, folder: PathBuf) -> Result<(), String> {
        if !folder.is_absolute() {
            return Err("Choose an absolute folder path.".into());
        }
        self.requests
            .lock()
            .map_err(|_| "Could not open Add plugin.")?
            .push_back(folder);
        Ok(())
    }

    fn take_request(&self) -> Result<Option<PathBuf>, BridgeFailure> {
        Ok(self.requests.lock()?.pop_front())
    }
}

// ZIP imports require an explicit choice in the app or CLI.
fn bundle_path(path: PathBuf) -> Option<PathBuf> {
    (path.is_absolute()
        && path.to_str().is_some()
        && path.extension()?.eq_ignore_ascii_case("ticketd-plugin"))
    .then_some(path)
}

pub(crate) fn bundle_url(url: &tauri::Url) -> Option<PathBuf> {
    if url.scheme() != "file" || url.host_str().is_some() {
        return None;
    }
    bundle_path(url.to_file_path().ok()?)
}

pub(crate) fn bundle_arguments(
    args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
    cwd: &Path,
) -> impl Iterator<Item = PathBuf> {
    args.into_iter().skip(1).filter_map(move |arg| {
        let arg = arg.as_ref().to_str()?;
        if arg.starts_with('-') {
            return None;
        }
        if !Path::new(arg).is_absolute()
            && let Ok(url) = tauri::Url::parse(arg)
        {
            return bundle_url(&url);
        }
        bundle_path(cwd.join(arg))
    })
}

pub(crate) fn open_bundles(app: &AppHandle, paths: impl Iterator<Item = PathBuf>) {
    for path in paths {
        if open_request(app, path).is_err() {
            tracing::warn!("could not queue a plugin bundle for review");
        }
    }
}

pub(crate) fn open_request(app: &AppHandle, folder: PathBuf) -> Result<(), String> {
    let operations = app.state::<PluginFolderOperations>();
    operations.queue_request(folder)?;
    crate::tray::show_main_window(app);
    if app.emit_to("main", "plugin-folder-request", ()).is_err() {
        tracing::warn!("could not notify the desktop of a queued plugin folder");
    }
    Ok(())
}

fn failure(error: FolderError) -> BridgeFailure {
    let message = error.to_string();
    match error {
        FolderError::AlreadyAdded(_) => BridgeFailure::coded("plugin_already_added", message),
        _ => BridgeFailure::rejected(message),
    }
}

#[tauri::command]
fn take_plugin_folder_request(
    operations: State<'_, PluginFolderOperations>,
) -> Result<Option<PathBuf>, BridgeFailure> {
    operations.take_request()
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub(crate) struct InstalledPluginView {
    #[serde(flatten)]
    plugin: ApprovedPlugin,
    approval_id: String,
    connectors: BTreeMap<String, PluginConnectorName>,
    logos: PluginLogos,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
struct PluginConnectorName {
    id: String,
    name: String,
    /// The connector's own logo, else the plugin's.
    logo: Option<Logo>,
}

impl From<ApprovedPlugin> for InstalledPluginView {
    fn from(plugin: ApprovedPlugin) -> Self {
        let logos = plugin.logos();
        let connectors = plugin
            .folder
            .servers
            .iter()
            .filter_map(|server| {
                let id = ConnectorId::from_plugin(&plugin.folder, &server.name)?;
                Some((
                    server.name.clone(),
                    PluginConnectorName {
                        id: id.as_str().to_owned(),
                        name: plugin.folder.service_name(server).to_owned(),
                        logo: logos.connector(&server.name).cloned(),
                    },
                ))
            })
            .collect();
        Self {
            approval_id: plugin.approval_id(),
            plugin,
            connectors,
            logos,
        }
    }
}

#[tauri::command]
fn list_plugin_folders(
    sources: State<'_, SourceRegistry>,
    broker: State<'_, Arc<ReadBroker>>,
) -> Result<Vec<InstalledPluginView>, BridgeFailure> {
    Ok(look_at_installed_folders(&sources.plugins(), &broker)?
        .into_iter()
        .map(Into::into)
        .collect())
}

fn look_at_installed_folders(
    registry: &PluginRegistry,
    broker: &ReadBroker,
) -> Result<Vec<ApprovedPlugin>, BridgeFailure> {
    let plugins = registry.look().map_err(failure)?;
    for plugin in &plugins {
        if plugin.changes_pending && plugin.development && !plugin.removal_pending {
            broker.pause_plugin_approval(&plugin.folder.name, &plugin.approval_id());
        } else if plugin.changes_pending || plugin.removal_pending {
            broker.unregister_plugin_connectors(&plugin.folder.name, &plugin.approval_id());
        }
    }
    Ok(plugins)
}

#[tauri::command]
fn plugin_folder_prepare(
    folder: PathBuf,
    sources: State<'_, SourceRegistry>,
    operations: State<'_, PluginFolderOperations>,
) -> Result<PluginFolderReview, BridgeFailure> {
    let (prepared, update) = sources.plugins().prepare_import(&folder).map_err(failure)?;
    let id = Uuid::new_v4();
    let result = PluginFolderReview {
        id,
        folder: prepared.folder().clone(),
        logos: prepared.logos(),
        origin: prepared.origin().to_owned(),
        revision: prepared.revision().to_owned(),
        approval_id: prepared.approval_id().map_err(failure)?,
        bundle: prepared.is_bundle(),
        update,
    };
    operations.prepared.lock()?.insert(id, prepared);
    Ok(result)
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub(crate) struct PluginUpdateReview {
    id: Uuid,
    changes: PluginReview,
    revision: String,
    approval_id: String,
    folder: Folder,
    logos: PluginLogos,
}

#[tauri::command]
fn plugin_folder_prepare_update(
    name: String,
    sources: State<'_, SourceRegistry>,
    operations: State<'_, PluginFolderOperations>,
) -> Result<PluginUpdateReview, BridgeFailure> {
    let (prepared, changes) = sources.plugins().prepare_update(&name).map_err(failure)?;
    let id = Uuid::new_v4();
    let result = PluginUpdateReview {
        id,
        changes,
        revision: prepared.revision().to_owned(),
        approval_id: prepared.approval_id().map_err(failure)?,
        folder: prepared.folder().clone(),
        logos: prepared.logos(),
    };
    operations.prepared.lock()?.insert(id, prepared);
    Ok(result)
}

#[tauri::command]
fn plugin_folder_develop(
    name: String,
    enabled: bool,
    app: AppHandle,
    sources: State<'_, SourceRegistry>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
) -> Result<InstalledPluginView, BridgeFailure> {
    let registry = sources.plugins();
    let plugin = registry.develop(&name, enabled).map_err(failure)?;
    if plugin.changes_pending {
        broker.pause_plugin_approval(&name, &plugin.approval_id());
    } else if enabled {
        let pending = restore_connectors(
            crate::open_workspace,
            &broker,
            &registry,
            &plugin,
            changes.0,
        );
        resume_refreshes(&app, &broker, &registry, changes.0, pending);
    }
    Ok(plugin.into())
}

#[tauri::command]
async fn plugin_folder_approve(
    id: Uuid,
    app: AppHandle,
    sources: State<'_, SourceRegistry>,
    operations: State<'_, PluginFolderOperations>,
    broker: State<'_, Arc<ReadBroker>>,
    changes: State<'_, FolderChanges>,
) -> Result<InstalledPluginView, BridgeFailure> {
    let prepared = operations
        .prepared
        .lock()?
        .remove(&id)
        .ok_or("Review the plugin folder again.")?;
    let registry = sources.plugins();
    let write = registry.clone();
    let (previous, approved) = blocking(move || {
        crate::ensure_bundled_sources_installed();
        let previous = write
            .list()
            .map_err(failure)?
            .into_iter()
            .find(|plugin| plugin.folder.name == prepared.folder().name);
        let workspace = crate::open_workspace()?;
        let approved = write.add(prepared, &workspace).map_err(failure)?;
        Ok::<_, BridgeFailure>((previous, approved))
    })
    .await??;
    if let Some(previous) = &previous {
        broker.unregister_plugin_connectors(&previous.folder.name, &previous.approval_id());
    }
    if approved.changes_pending {
        return Ok(approved.into());
    }
    let mut pending = Vec::new();
    for entry in &approved.folder.servers {
        let id = ConnectorId::from_plugin(&approved.folder, &entry.name)
            .ok_or("The plugin connector is unavailable.")?;
        operations.refreshes.lock()?.remove(id.as_str());
        if previous.is_some() {
            let updated = approved.clone();
            let server = entry.clone();
            let current = blocking(move || {
                Ok::<_, BridgeFailure>(
                    crate::open_workspace()?
                        .folder_connector_refresh_revision(&updated, &server)?,
                )
            })
            .await?;
            match current {
                Ok(Some(binding)) => {
                    pending.push((approved.clone(), entry.clone(), binding));
                    continue;
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(
                        error_kind = error.code,
                        connector_id = id.as_str(),
                        "could not read an approved plugin connector"
                    );
                    continue;
                }
            }
        }
        let broker = broker.inner().clone();
        let use_registry = registry.clone();
        let plugin = approved.clone();
        let server = entry.clone();
        let recovered = changes.0;
        if let Err(error) =
            blocking(move || register(&broker, &use_registry, plugin, server, recovered)).await?
        {
            tracing::warn!(
                error_kind = error.code,
                connector_id = id.as_str(),
                "could not load an approved plugin connector"
            );
        }
    }
    refresh_approved_connectors(app, broker.inner().clone(), registry, changes.0, pending).await;
    Ok(approved.into())
}

pub(crate) struct RefreshReservation {
    binding: Uuid,
    attempt: Uuid,
}

async fn connector_binding(
    plugin: &ApprovedPlugin,
    entry: &ServerEntry,
) -> Result<Option<Uuid>, BridgeFailure> {
    let approved = plugin.clone();
    let server = entry.clone();
    blocking(move || {
        Ok(crate::open_workspace()?.folder_connector_binding_revision(&approved, &server)?)
    })
    .await?
}

pub(crate) async fn refresh_resumed_connector(
    registry: &PluginRegistry,
    plugin: &ApprovedPlugin,
    entry: &ServerEntry,
    operations: &PluginFolderOperations,
    broker: &Arc<ReadBroker>,
    changes_recovered: bool,
    reserved: Option<RefreshReservation>,
) -> Result<(), BridgeFailure> {
    let id = ConnectorId::from_plugin(&plugin.folder, &entry.name)
        .ok_or("The plugin connector is unavailable.")?;
    let validate = reserved.is_some();
    let RefreshReservation {
        mut binding,
        attempt,
    } = match reserved {
        Some(reservation) => reservation,
        None => {
            let binding = connector_binding(plugin, entry)
                .await?
                .ok_or_else(|| BridgeFailure::rejected("The plugin connector sign-in changed."))?;
            let attempt = operations.begin_refresh(id.as_str(), plugin.approval_id(), binding)?;
            RefreshReservation { binding, attempt }
        }
    };
    let result = async {
        if validate && connector_binding(plugin, entry).await? != Some(binding) {
            return Err(BridgeFailure::rejected(
                "The plugin connector sign-in changed.",
            ));
        }
        let current = registry.clone();
        let approved = plugin.clone();
        let server = entry.clone();
        let rebound = blocking(move || {
            Ok::<_, BridgeFailure>(
                crate::open_workspace()?.resume_plugin_connector(&current, &approved, &server)?,
            )
        })
        .await??;
        if let Some(rebound) = rebound {
            binding = rebound;
        }
        binding = refresh_connector(registry, plugin, entry, binding).await?;
        let broker = broker.clone();
        let registry = registry.clone();
        let plugin = plugin.clone();
        let entry = entry.clone();
        blocking(move || register(&broker, &registry, plugin, entry, changes_recovered)).await?
    }
    .await;
    operations.finish_refresh(id.as_str(), attempt, binding, &result)?;
    result
}

/// Why a plugin program did not start, when connecting it or trying it again.
pub(super) fn program_start_failure(error: StartError) -> BridgeFailure {
    let code = match &error {
        StartError::Crashed => "extension_crash_limit",
        StartError::Timeout => "program_unavailable",
        StartError::NotStarted(_) => {
            return BridgeFailure::coded(
                "program_unavailable",
                "The plugin program could not start.".into(),
            );
        }
        StartError::CommandNotFound(_) => {
            return BridgeFailure::coded(
                "program_not_found",
                "ticketd can’t find the program this plugin runs.".into(),
            );
        }
        StartError::NotApproved | StartError::MissingServer => "connector_changed",
    };
    BridgeFailure::coded(code, error.to_string())
}

pub(super) async fn check_program_account(
    entry: &ServerEntry,
    start: impl Future<Output = Result<ProgramTrial, StartError>>,
) -> Result<Option<ProgramAccount>, BridgeFailure> {
    if entry.tickets.is_none() {
        return Ok(None);
    }
    let trial = start.await.map_err(program_start_failure)?;
    let account = ProgramAccount::check(trial.program()).await;
    let closed = trial.end().await;
    let account = account.map_err(|error| BridgeFailure::rejected(error.to_string()))?;
    closed.map_err(|error| BridgeFailure::rejected(error.to_string()))?;
    Ok(Some(account))
}

async fn refresh_connector(
    registry: &PluginRegistry,
    plugin: &ApprovedPlugin,
    entry: &ServerEntry,
    binding: Uuid,
) -> Result<Uuid, BridgeFailure> {
    let adapter = FolderRemote::new(registry.clone(), plugin.clone(), entry.clone(), Vec::new())
        .ok_or("The plugin connector is unavailable.")?;
    let registry = registry.clone();
    let plugin = plugin.clone();
    let entry = entry.clone();
    let use_plugin = plugin.clone();
    let server = entry.clone();
    if entry.program().is_some() {
        let sign_in = blocking(move || {
            Ok::<_, BridgeFailure>(
                crate::open_workspace()?.program_connector_sign_in(&use_plugin, &server)?,
            )
        })
        .await??;
        if sign_in.revision() != binding {
            return Err(BridgeFailure::rejected(
                "The plugin connector sign-in changed.",
            ));
        }
        let program = registry
            .signed_in_program_at_approval(&plugin, &entry.name, &sign_in)
            .await
            .map_err(program_start_failure)?;
        let tools = adapter
            .review_inventory(&program.tools())
            .map_err(|error| {
                BridgeFailure::coded(
                    error.bridge_code(),
                    "The program returned an invalid tool list.".into(),
                )
            })?;
        let account = check_program_account(
            &entry,
            registry.try_signed_in_program_at_approval(
                &plugin,
                &entry.name,
                Purpose::Tickets,
                &sign_in,
            ),
        )
        .await?;
        blocking(move || {
            Ok(crate::open_workspace()?.refresh_resumed_program_tools(
                &registry, &plugin, &entry, &sign_in, tools, account,
            )?)
        })
        .await?
    } else {
        let pending = blocking(move || {
            Ok::<_, BridgeFailure>(
                crate::open_workspace()?.resumed_folder_sign_in(use_plugin, &server)?,
            )
        })
        .await??;
        if pending.binding_revision() != Some(binding) {
            return Err(BridgeFailure::rejected(
                "The plugin connector sign-in changed.",
            ));
        }
        let checked = adapter.check_sign_in(pending).await.map_err(|error| {
            BridgeFailure::coded(
                error.bridge_code(),
                "Could not reconnect to the plugin’s server.".into(),
            )
        })?;
        blocking(move || {
            Ok(crate::open_workspace()?.refresh_resumed_folder_tools(&registry, checked)?)
        })
        .await?
    }
}

#[tauri::command]
fn plugin_folder_cancel(
    id: Uuid,
    operations: State<'_, PluginFolderOperations>,
) -> Result<(), BridgeFailure> {
    operations.prepared.lock()?.remove(&id);
    Ok(())
}

#[tauri::command]
fn plugin_folder_preview_removal(
    name: String,
    sources: State<'_, SourceRegistry>,
) -> Result<ticketd_core::plugins::PluginRemoval, BridgeFailure> {
    Ok(crate::open_workspace()?.preview_plugin_removal(&sources.plugins(), &name)?)
}

#[tauri::command]
fn plugin_folder_remove(
    confirmation: ticketd_core::plugins::PluginRemoval,
    sources: State<'_, SourceRegistry>,
    operations: State<'_, PluginFolderOperations>,
    broker: State<'_, Arc<ReadBroker>>,
) -> Result<(), BridgeFailure> {
    let registry = sources.plugins();
    let removal = crate::open_workspace()?.remove_plugin(&registry, &confirmation);
    let revoked = removal.is_ok()
        || registry.list().is_ok_and(|plugins| {
            plugins.iter().any(|plugin| {
                plugin.removal_pending
                    && plugin.folder.name == confirmation.name
                    && plugin.approval_id() == confirmation.approval
            })
        });
    if revoked {
        broker.unregister_plugin_connectors(&confirmation.name, &confirmation.approval);
    }
    removal?;
    let prefix = ConnectorId::plugin_prefix(&confirmation.name);
    operations
        .refreshes
        .lock()?
        .retain(|id, _| !id.starts_with(&prefix));
    Ok(())
}

command_family![
    take_plugin_folder_request: blocking,
    list_plugin_folders: blocking,
    plugin_folder_prepare: blocking,
    plugin_folder_prepare_update: blocking,
    plugin_folder_develop: blocking,
    plugin_folder_approve,
    plugin_folder_cancel: blocking,
    plugin_folder_preview_removal: blocking,
    plugin_folder_remove: blocking,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_start_failure_reports_local_startup_at_the_bridge() {
        let reported = serde_json::to_value(program_start_failure(StartError::NotStarted(
            "The program did not establish an MCP connection.".into(),
        )))
        .unwrap();

        assert_eq!(reported["code"], "program_unavailable");
        assert_eq!(reported["message"], "The plugin program could not start.");
    }

    #[test]
    fn program_start_failure_tells_a_missing_program_from_one_that_cannot_start() {
        let missing = serde_json::to_value(program_start_failure(StartError::CommandNotFound(
            "could not find the plugin command".into(),
        )))
        .unwrap();
        let broken = serde_json::to_value(program_start_failure(StartError::NotStarted(
            "The program did not establish an MCP connection.".into(),
        )))
        .unwrap();

        assert_eq!(missing["code"], "program_not_found");
        assert_eq!(
            missing["message"],
            "ticketd can’t find the program this plugin runs."
        );
        assert_ne!(missing["code"], broken["code"]);
    }

    #[tokio::test]
    async fn development_restores_tools_without_reviving_questions_after_a_folder_edit() {
        use ticketd_core::connector_setup::{FolderTool, ToolKind, ToolShape};
        use ticketd_core::{Workspace, WorkspaceSession, source::ExtensionRegistry};

        let fixture = tempfile::tempdir().unwrap();
        let folder = fixture.path().join("source");
        std::fs::create_dir(&folder).unwrap();
        let manifest = folder.join("plugin.json");
        std::fs::write(
            &manifest,
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"linked-fixture"}"#,
        )
        .unwrap();
        std::fs::write(
            folder.join("mcp.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"fixture":{"type":"streamable-http","url":"https://fixture.example/mcp"}}}"#,
        )
        .unwrap();
        let registry = ExtensionRegistry::new(fixture.path().join("extensions")).plugins();
        let path = fixture.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let plugin = registry
            .add(registry.prepare(&folder).unwrap(), &workspace)
            .unwrap();
        let entry = &plugin.folder.servers[0];
        let id = ConnectorId::from_plugin(&plugin.folder, &entry.name).unwrap();
        let checked = workspace
            .begin_folder_connector_sign_in(plugin.clone(), entry, BTreeMap::new())
            .unwrap()
            .check(vec![FolderTool {
                shape: ToolShape {
                    name: "find".into(),
                    kind: ToolKind::Read,
                    input: serde_json::json!({"type":"object"}),
                    output: None,
                },
                description: "Find".into(),
            }])
            .unwrap();
        workspace
            .complete_folder_connector_sign_in(checked, &registry)
            .unwrap();
        drop(workspace);
        let session = WorkspaceSession::for_file_with_memory_keys(path).unwrap();
        let store = session.clone();
        let broker = ReadBroker::new(Arc::new(move || store.workspace()), Default::default());
        let restore = |plugin: &ApprovedPlugin| {
            assert!(
                restore_connectors(|| session.workspace(), &broker, &registry, plugin, true)
                    .is_empty()
            );
        };
        restore(&plugin);
        assert_eq!(broker.tool_settings(id.as_str()).unwrap().len(), 1);
        let mut question = broker
            .watch_plugin_approval(&registry, &plugin)
            .unwrap()
            .unwrap();

        std::fs::write(
            manifest,
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"linked-fixture","displayName":"Edited"}"#,
        )
        .unwrap();
        let shown = look_at_installed_folders(&registry, &broker).unwrap();
        assert_eq!(shown[0].approval_id(), plugin.approval_id());
        assert!(shown[0].changes_pending);
        assert!(broker.tool_settings(id.as_str()).unwrap().is_empty());
        let resumed = registry.develop(&plugin.folder.name, true).unwrap();
        assert_eq!(resumed.approval_id(), plugin.approval_id());
        restore(&resumed);
        assert_eq!(broker.tool_settings(id.as_str()).unwrap().len(), 1);
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(5), question.changed())
                .await
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn program_restart_timeout_reports_local_startup_at_the_bridge() {
        let reported = serde_json::to_value(program_start_failure(StartError::Timeout)).unwrap();

        assert_eq!(reported["code"], "program_unavailable");
        assert_eq!(
            reported["message"],
            "The program did not finish starting before the deadline."
        );
    }

    #[tokio::test]
    async fn a_stalled_connector_does_not_delay_a_healthy_refresh() {
        use tokio::sync::oneshot;

        let (release, stalled) = oneshot::channel::<()>();
        let (available, registered) = oneshot::channel::<()>();
        let jobs = tokio::spawn(run_refresh_jobs(
            [(Some(stalled), None), (None, Some(available))]
                .into_iter()
                .map(|(stalled, available)| async move {
                    if let Some(stalled) = stalled {
                        stalled.await.unwrap();
                    }
                    if let Some(available) = available {
                        available.send(()).unwrap();
                    }
                }),
        ));
        tokio::time::timeout(std::time::Duration::from_secs(2), registered)
            .await
            .expect("the healthy connector registered before the stalled refresh completed")
            .unwrap();
        assert!(!jobs.is_finished());
        release.send(()).unwrap();
        jobs.await.unwrap();
    }

    #[test]
    fn a_late_refresh_failure_does_not_follow_a_disconnected_or_replaced_binding() {
        let operations = PluginFolderOperations::default();
        let connector_id = "plugin:acme:issues";
        let before_refresh = Uuid::new_v4();
        let after_refresh = Uuid::new_v4();
        let attempt = operations
            .begin_refresh(connector_id, "approved".into(), before_refresh)
            .unwrap();
        let (checking, failure) = operations
            .refresh_status(connector_id, "approved", Some(before_refresh), true)
            .unwrap();
        assert!(checking);
        assert!(failure.is_none());
        let (checking, failure) = operations
            .refresh_status(connector_id, "approved", Some(after_refresh), true)
            .unwrap();
        assert!(checking);
        assert!(failure.is_none());
        operations
            .finish_refresh(
                connector_id,
                attempt,
                after_refresh,
                &Err(BridgeFailure::coded(
                    "unavailable",
                    "Registration failed".into(),
                )),
            )
            .unwrap();
        assert_eq!(
            operations
                .refresh_status(connector_id, "approved", Some(after_refresh), false)
                .unwrap()
                .1
                .unwrap()
                .code,
            "unavailable"
        );
        assert!(
            operations
                .refresh_status(connector_id, "approved", Some(before_refresh), false)
                .unwrap()
                .1
                .is_none()
        );
        assert!(
            operations
                .refresh_status(connector_id, "approved", None, false)
                .unwrap()
                .1
                .is_none()
        );
        assert!(
            operations
                .refresh_status(connector_id, "approved", Some(Uuid::new_v4()), false)
                .unwrap()
                .1
                .is_none()
        );
    }

    #[test]
    fn desktop_file_opens_only_accept_plugin_bundles_in_argument_order() {
        let cwd = std::env::temp_dir();
        let absolute = cwd.join("one.ticketd-plugin");
        let encoded = cwd.join("two #2.ticketd-plugin");
        let url = tauri::Url::from_file_path(&encoded).unwrap();
        let args = [
            "executable.ticketd-plugin",
            "--flag=ignored.ticketd-plugin",
            "ordinary.zip",
            absolute.to_str().unwrap(),
            "https://example.com/remote.ticketd-plugin",
            "file://remote.example.com/share/plugin.ticketd-plugin",
            url.as_str(),
            "three.ticketd-plugin",
        ];
        assert_eq!(
            bundle_arguments(args, &cwd).collect::<Vec<_>>(),
            [absolute, encoded, cwd.join("three.ticketd-plugin")]
        );
    }

    #[test]
    fn preparing_a_bundle_reports_its_origin_and_waits_for_approval() {
        use std::fs;
        use ticketd_core::{plugins::bundle, source::ExtensionRegistry};

        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("example");
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"example"}"#,
        )
        .unwrap();
        fs::write(
            folder.join("mcp.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"example":{"type":"stdio","command":"example-server"}}}"#,
        )
        .unwrap();
        let file = root.path().join("example.ticketd-plugin");
        bundle::pack(&folder, &file).unwrap();
        let sources = Arc::new(ExtensionRegistry::new(root.path().join("extensions")));
        let app = tauri::test::mock_builder()
            .manage(sources.clone())
            .manage(PluginFolderOperations::default())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();

        let review = plugin_folder_prepare(file.clone(), app.state(), app.state()).unwrap();
        let wire = serde_json::to_value(&review).unwrap();
        assert_eq!(wire["bundle"], true);
        assert_eq!(
            review.origin.canonicalize().unwrap(),
            file.canonicalize().unwrap()
        );
        assert!(wire.get("update").is_none());
        assert!(sources.plugins().look().unwrap().is_empty());
        plugin_folder_cancel(review.id, app.state()).unwrap();
        assert!(sources.plugins().look().unwrap().is_empty());
    }

    #[test]
    fn only_an_added_folder_is_reported_as_already_added() {
        assert_eq!(
            failure(FolderError::AlreadyAdded("Sentry".into())).code,
            "plugin_already_added"
        );
        assert_eq!(
            failure(FolderError::NameTaken("sentry".into())).code,
            "rejected"
        );
    }

    #[test]
    fn cli_folder_requests_are_taken_in_arrival_order() {
        let operations = PluginFolderOperations::default();
        let root = std::env::temp_dir();
        let first = root.join("first");
        let second = root.join("second");
        operations.queue_request(first.clone()).unwrap();
        operations.queue_request(second.clone()).unwrap();

        assert_eq!(operations.take_request().unwrap(), Some(first));
        assert_eq!(operations.take_request().unwrap(), Some(second));
        assert_eq!(operations.take_request().unwrap(), None);
    }
}
