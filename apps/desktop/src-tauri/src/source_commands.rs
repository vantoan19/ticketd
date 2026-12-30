use crate::command_dispatch::blocking;
use crate::{BridgeFailure, open_workspace, wake};
use ticketd_core::{
    Project, Ticket, TicketFilter, WriteRequest, WriteResult,
    source::{ExtensionRegistry, RefreshControl, RefreshProgress},
};

#[tauri::command]
fn project_source_candidates(
    project_id: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<ticketd_core::source::ProjectSourceCandidate>, BridgeFailure> {
    let engine = cached_engine(&sources).map_err(ticketd_core::Error::from)?;
    Ok(open_workspace()?.project_source_candidates(&engine, &project_id)?)
}

#[tauri::command]
fn preview_connect_source(
    source: String,
    project_id: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::ConnectSourcePreview, BridgeFailure> {
    let engine = cached_engine(&sources).map_err(ticketd_core::Error::from)?;
    Ok(open_workspace()?.preview_connect_source(&engine, &source, &project_id)?)
}

#[tauri::command]
fn connect_source_match_count(
    source: String,
    project_id: String,
    expected_fingerprint: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Option<ticketd_core::source::ConnectSourceMatchCount>, BridgeFailure> {
    let engine = cached_engine(&sources).map_err(ticketd_core::Error::from)?;
    Ok(open_workspace()?.connect_source_match_count(
        &engine,
        &source,
        &project_id,
        &expected_fingerprint,
    )?)
}

#[tauri::command]
fn connect_source(
    source: String,
    project_id: String,
    expected_fingerprint: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::ConnectSourceOutcome, BridgeFailure> {
    let engine = cached_engine(&sources).map_err(ticketd_core::Error::from)?;
    let outcome =
        open_workspace()?.connect_source(&engine, &source, &project_id, &expected_fingerprint)?;
    wake::CHANGED.notify();
    Ok(outcome)
}

/// The source's comments and events retrieved for a ticket (read-only).
#[tauri::command]
fn source_conversation(
    reference: String,
) -> Result<Vec<ticketd_core::source::ConversationEntry>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.source_conversation(&reference))
        .map_err(BridgeFailure::from)
}

/// How many tickets each source filter (All, a provider, Local) would show.
#[tauri::command]
fn count_by_source(
    filter: TicketFilter,
) -> Result<ticketd_core::source::SourceCounts, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.count_by_source(&filter))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn take_ownership(reference: String, request_id: String) -> Result<Ticket, BridgeFailure> {
    let result = open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::TakeOwnership {
                    reference,
                    agent: None,
                },
            )
        })
        .map_err(BridgeFailure::from)?;
    match result {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected write result".into()),
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DesktopSourceFailure"))]
/// A source operation that failed. `code` is the core's stable kind, and
/// `fields` carries per-field validation problems when the settings were invalid.
#[derive(Debug, serde::Serialize)]
pub(super) struct SourceFailure {
    code: &'static str,
    message: String,
    fields: Vec<ticketd_core::source::FieldIssue>,
}

impl SourceFailure {
    pub(super) fn failed(message: String) -> Self {
        Self {
            code: "failed",
            message,
            fields: Vec::new(),
        }
    }
}

impl From<ticketd_core::Error> for SourceFailure {
    fn from(error: ticketd_core::Error) -> Self {
        match error {
            ticketd_core::Error::Source(source) => Self {
                code: source.code(),
                fields: source.issues().to_vec(),
                message: source.message_for(ticketd_core::source::Surface::Desktop),
            },
            ticketd_core::Error::Publication(publication) => Self {
                code: publication.code(),
                fields: Vec::new(),
                message: publication.to_string(),
            },
            other => Self {
                code: "failed",
                message: other.to_string(),
                fields: Vec::new(),
            },
        }
    }
}

impl From<ticketd_core::source::AddError> for SourceFailure {
    fn from(error: ticketd_core::source::AddError) -> Self {
        use ticketd_core::source::AddError;
        match error {
            AddError::Refused(refusal) => Self {
                code: refusal.code(),
                message: refusal.to_string(),
                fields: Vec::new(),
            },
            AddError::Expired => Self {
                code: "expired",
                message: error.to_string(),
                fields: Vec::new(),
            },
            AddError::Source(source) => source.into(),
        }
    }
}

impl From<ticketd_core::source::SourceError> for SourceFailure {
    fn from(error: ticketd_core::source::SourceError) -> Self {
        ticketd_core::Error::from(error).into()
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(serde::Serialize)]
pub(super) struct SourceEntry {
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    development: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unavailable: bool,
    connector: ticketd_core::source::SourceDescription,
    saved: Option<ticketd_core::source::SavedSource>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    integration_revision: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    connection_presentation: Option<ticketd_core::source::SourceConnectionPresentation>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    next_id: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// The program behind a source a person added: what it runs and where from.
    #[serde(skip_serializing_if = "Option::is_none")]
    extension: Option<ticketd_core::source::ExtensionState>,
}

pub(super) type SourceRegistry = std::sync::Arc<ExtensionRegistry>;

const REGISTRY_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(PartialEq, Eq)]
struct ExtensionsDirStamp {
    folder: std::path::PathBuf,
    exists: bool,
    dir_modified: Option<std::time::SystemTime>,
    manifests: Vec<(std::ffi::OsString, u64, Option<std::time::SystemTime>)>,
}

struct CachedEngine {
    registry_ptr: usize,
    stamp: ExtensionsDirStamp,
    engine: ticketd_core::source::Engine,
    checked_at: std::time::Instant,
}

struct CachedStates {
    registry_ptr: usize,
    stamp: ExtensionsDirStamp,
    states: Vec<ticketd_core::source::ExtensionState>,
    checked_at: std::time::Instant,
}

#[derive(Default)]
struct RegistryMetadataCache {
    engine: Option<CachedEngine>,
    states: Option<CachedStates>,
}

static REGISTRY_CACHE: std::sync::OnceLock<std::sync::Mutex<RegistryMetadataCache>> =
    std::sync::OnceLock::new();

fn registry_cache() -> &'static std::sync::Mutex<RegistryMetadataCache> {
    REGISTRY_CACHE.get_or_init(|| std::sync::Mutex::new(RegistryMetadataCache::default()))
}

fn extensions_folder() -> Option<std::path::PathBuf> {
    let workspace = ticketd_core::default_workspace_path().ok()?;
    let folder = workspace
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    #[cfg(debug_assertions)]
    {
        Some(
            std::env::var_os("TICKETD_SOURCE_EXTENSIONS_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| folder.join("extensions")),
        )
    }
    #[cfg(not(debug_assertions))]
    {
        Some(folder.join("extensions"))
    }
}

fn read_extensions_stamp() -> Option<ExtensionsDirStamp> {
    let folder = extensions_folder()?;
    let metadata = match std::fs::metadata(&folder) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(ExtensionsDirStamp {
                folder,
                exists: false,
                dir_modified: None,
                manifests: Vec::new(),
            });
        }
        Err(_) => return None,
    };
    let dir_modified = metadata.modified().ok();
    let entries = std::fs::read_dir(&folder).ok()?;
    let mut manifests = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name();
        if std::path::Path::new(&name)
            .extension()
            .is_some_and(|ext| ext == "json")
        {
            let file_meta = entry.metadata().ok()?;
            manifests.push((name, file_meta.len(), file_meta.modified().ok()));
        }
    }
    manifests.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Some(ExtensionsDirStamp {
        folder,
        exists: true,
        dir_modified,
        manifests,
    })
}

fn invalidate_registry_cache() {
    let mut cache = registry_cache()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    cache.engine = None;
    cache.states = None;
}

pub(crate) fn cached_engine(
    registry: &ExtensionRegistry,
) -> Result<ticketd_core::source::Engine, ticketd_core::source::SourceError> {
    crate::ensure_bundled_sources_installed();
    let registry_ptr = std::ptr::from_ref(registry) as usize;
    let stamp = read_extensions_stamp();
    if let Some(stamp) = &stamp {
        let cache = registry_cache()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = &cache.engine
            && entry.registry_ptr == registry_ptr
            && entry.checked_at.elapsed() < REGISTRY_CACHE_TTL
            && entry.stamp == *stamp
        {
            return Ok(entry.engine.clone());
        }
    }
    let engine = registry.engine()?;
    if let Some(stamp) = stamp {
        let mut cache = registry_cache()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache.engine = Some(CachedEngine {
            registry_ptr,
            stamp,
            engine: engine.clone(),
            checked_at: std::time::Instant::now(),
        });
    }
    Ok(engine)
}

fn cached_states(
    registry: &ExtensionRegistry,
) -> Result<Vec<ticketd_core::source::ExtensionState>, ticketd_core::source::SourceError> {
    crate::ensure_bundled_sources_installed();
    let registry_ptr = std::ptr::from_ref(registry) as usize;
    let stamp = read_extensions_stamp();
    if let Some(stamp) = &stamp {
        let cache = registry_cache()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = &cache.states
            && entry.registry_ptr == registry_ptr
            && entry.checked_at.elapsed() < REGISTRY_CACHE_TTL
            && entry.stamp == *stamp
        {
            return Ok(entry.states.clone());
        }
    }
    let states = registry.states()?;
    if let Some(stamp) = stamp {
        let mut cache = registry_cache()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache.states = Some(CachedStates {
            registry_ptr,
            stamp,
            states: states.clone(),
            checked_at: std::time::Instant::now(),
        });
    }
    Ok(states)
}

pub(super) async fn source_task<T: Send + 'static>(
    sources: tauri::State<'_, SourceRegistry>,
    operation: impl FnOnce(&ExtensionRegistry) -> Result<T, SourceFailure> + Send + 'static,
) -> Result<T, SourceFailure> {
    let registry = sources.inner().clone();
    blocking(move || operation(&registry))
        .await
        .map_err(|error| SourceFailure {
            code: "failed",
            message: error.to_string(),
            fields: Vec::new(),
        })?
}

/// The available connectors and each of their device-local connections.
#[tauri::command]
fn list_sources(
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<SourceEntry>, SourceFailure> {
    let workspace = open_workspace()?;
    let engine = cached_engine(&sources)?;
    let saved = workspace.source_connections_with_presentation(&engine)?;
    let extensions = cached_states(&sources)?;
    let mut entries = Vec::new();
    for connector in engine.descriptions() {
        let provider = &connector.descriptor.provider;
        let builtin = provider == ticketd_core::source::GITHUB_INTEGRATION;
        let next_id = (!builtin)
            .then(|| workspace.next_source_connection_id(provider))
            .transpose()?;
        let integration_revision = if builtin {
            workspace.github_integration_revision()?
        } else {
            None
        };
        let development = sources.is_development(provider);
        // A source whose files changed stays listed, stopped, until it is added again.
        let extension = extensions
            .iter()
            .find(|state| &state.extension.id == provider && !state.bundled)
            .cloned();
        let unavailable = extension.as_ref().is_some_and(|state| state.stopped);
        let first = entries.len();
        entries.extend(
            saved
                .iter()
                .filter(|(source, _)| &source.provider == provider)
                .map(|(source, presentation)| SourceEntry {
                    development,
                    unavailable,
                    connector: connector.clone(),
                    saved: Some(source.clone()),
                    connection_presentation: Some(presentation.clone()),
                    next_id: next_id.clone(),
                    integration_revision: None,
                    extension: extension.clone(),
                }),
        );
        if entries.len() == first {
            entries.push(SourceEntry {
                development,
                unavailable,
                connector,
                saved: None,
                connection_presentation: None,
                next_id,
                integration_revision,
                extension,
            });
        }
    }
    for (source, presentation) in saved {
        if engine.description(&source.provider).is_err() {
            entries.push(SourceEntry {
                development: false,
                unavailable: true,
                connector: workspace.unavailable_source_description(&source.provider)?,
                connection_presentation: Some(presentation),
                saved: Some(source),
                next_id: None,
                integration_revision: None,
                extension: None,
            });
        }
    }
    Ok(entries)
}

/// A folder to add as a source, copied and read but not run: what the person
/// is asked to approve. A folder that cannot be added fails here with the reason.
#[tauri::command]
fn source_extension_prepare(
    path: String,
    sources: tauri::State<'_, SourceRegistry>,
    pending: tauri::State<'_, std::sync::Arc<ticketd_core::source::PendingExtensions>>,
) -> Result<ticketd_core::source::PendingConsent, SourceFailure> {
    pending
        .prepare(&sources, std::path::Path::new(&path))
        .map_err(SourceFailure::from)
}

/// Approves what `source_extension_prepare` showed, as `ticketd source extension add` does.
#[tauri::command]
fn source_extension_add(
    token: String,
    sources: tauri::State<'_, SourceRegistry>,
    pending: tauri::State<'_, std::sync::Arc<ticketd_core::source::PendingExtensions>>,
) -> Result<ticketd_core::source::RegisteredExtension, SourceFailure> {
    let registered = pending
        .approve(&sources, &token)
        .map_err(SourceFailure::from)?;
    invalidate_registry_cache();
    wake::CHANGED.notify();
    Ok(registered)
}

/// Drops a prepared folder the person did not approve.
#[tauri::command]
fn source_extension_cancel(
    token: String,
    pending: tauri::State<'_, std::sync::Arc<ticketd_core::source::PendingExtensions>>,
) {
    pending.cancel(&token);
}

/// Removes the program of a source a person added. Its connections stay saved, stopped.
#[tauri::command]
fn source_extension_remove(
    id: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<(), SourceFailure> {
    sources.remove(&id).map_err(SourceFailure::from)?;
    invalidate_registry_cache();
    wake::CHANGED.notify();
    Ok(())
}

#[tauri::command]
fn source_repository_routes(
    connection: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<ticketd_core::source::SourceRepositoryRoute>, BridgeFailure> {
    let engine = cached_engine(&sources).map_err(ticketd_core::Error::from)?;
    Ok(open_workspace()?.source_repository_routes(&engine, &connection)?)
}

#[tauri::command]
fn link_source_repository_project(
    connection: String,
    repository: String,
    project_id: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Project, BridgeFailure> {
    let engine = cached_engine(&sources).map_err(ticketd_core::Error::from)?;
    Ok(open_workspace()?.link_source_repository_project(
        &engine,
        &connection,
        &repository,
        &project_id,
    )?)
}

#[tauri::command]
fn create_source_repository_project(
    connection: String,
    repository: String,
    name: String,
    path: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Project, BridgeFailure> {
    let engine = cached_engine(&sources).map_err(ticketd_core::Error::from)?;
    Ok(open_workspace()?.create_source_repository_project(
        &engine,
        &connection,
        &repository,
        &name,
        &path,
    )?)
}

#[tauri::command]
async fn source_check_connection(
    provider: String,
    config: ticketd_core::source::ConfigValues,
    connection: Option<String>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::ConnectionInfo, SourceFailure> {
    source_task(sources, move |registry| {
        let engine = cached_engine(registry)?;
        let mut workspace = open_workspace()?;
        Ok(
            workspace.check_source_connection(
                &engine,
                &provider,
                connection.as_deref(),
                &config,
            )?,
        )
    })
    .await
}

#[tauri::command]
async fn source_options(
    provider: String,
    field: String,
    query: String,
    config: ticketd_core::source::ConfigValues,
    connection: Option<String>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<ticketd_core::source::ChoiceOption>, SourceFailure> {
    source_task(sources, move |registry| {
        let engine = cached_engine(registry)?;
        let workspace = open_workspace()?;
        Ok(workspace.source_options(
            &engine,
            &provider,
            connection.as_deref(),
            &field,
            &query,
            &config,
        )?)
    })
    .await
}

#[tauri::command]
fn source_configuration_summary(
    provider: String,
    config: ticketd_core::source::ConfigValues,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<ticketd_core::source::SummaryPart>, SourceFailure> {
    Ok(cached_engine(&sources)?.configuration_summary(&provider, &config)?)
}

#[tauri::command]
async fn source_preview(
    provider: String,
    config: ticketd_core::source::ConfigValues,
    connection: Option<String>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::DiscoveryPreview, SourceFailure> {
    source_task(sources, move |registry| {
        let engine = cached_engine(registry)?;
        let workspace = open_workspace()?;
        Ok(workspace.preview_source(&engine, &provider, connection.as_deref(), &config)?)
    })
    .await
}

#[tauri::command]
async fn save_source(
    provider: String,
    config: ticketd_core::source::ConfigValues,
    connection: Option<String>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::SaveOutcome, SourceFailure> {
    if provider == ticketd_core::source::GITHUB_INTEGRATION {
        return Err(
            ticketd_core::source::SourceError::InvalidConfiguration(vec![
                ticketd_core::source::FieldIssue::for_form(
                    "Save repositories on the GitHub integration page.",
                ),
            ])
            .into(),
        );
    }
    source_task(sources, move |registry| {
        let mut workspace = open_workspace()?;
        let engine = cached_engine(registry)?;
        let outcome = match connection {
            Some(id) => {
                workspace.update_source_connection_for_provider(&engine, &provider, &id, &config)?
            }
            None => workspace.add_source_connection(&engine, &provider, None, None, &config)?,
        };
        wake::CHANGED.notify();
        Ok(outcome)
    })
    .await
}

#[tauri::command]
async fn add_source_connection(
    provider: String,
    connection: String,
    name: String,
    config: ticketd_core::source::ConfigValues,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::SaveOutcome, SourceFailure> {
    if provider == ticketd_core::source::GITHUB_INTEGRATION {
        return Err(
            ticketd_core::source::SourceError::InvalidConfiguration(vec![
                ticketd_core::source::FieldIssue::for_form(
                    "Save repositories on the GitHub integration page.",
                ),
            ])
            .into(),
        );
    }
    source_task(sources, move |registry| {
        let outcome = open_workspace()?.add_source_connection(
            &cached_engine(registry)?,
            &provider,
            Some(&connection),
            Some(&name),
            &config,
        )?;
        wake::CHANGED.notify();
        Ok(outcome)
    })
    .await
}

#[tauri::command]
async fn update_source_credentials(
    connection: String,
    credentials: ticketd_core::source::ConfigValues,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::SavedSource, SourceFailure> {
    source_task(sources, move |registry| {
        let saved = open_workspace()?.update_source_credentials(
            &cached_engine(registry)?,
            &connection,
            &credentials,
        )?;
        wake::CHANGED.notify();
        Ok(saved)
    })
    .await
}

#[tauri::command]
fn rename_source_connection(
    connection: String,
    name: String,
) -> Result<ticketd_core::source::SavedSource, SourceFailure> {
    Ok(open_workspace()?.rename_source(&connection, &name)?)
}

#[tauri::command]
async fn remove_source_connection(
    connection: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<(), SourceFailure> {
    source_task(sources, move |_| {
        open_workspace()?.remove_source_connection(&connection)?;
        wake::CHANGED.notify();
        Ok(())
    })
    .await
}

/// The one refresh coordinator of this process: the startup and periodic runs and
/// every explicit refresh go through it, so they never overlap or retry in a tight loop.
pub(super) struct Refresher(
    std::sync::Arc<ticketd_core::source::RefreshCoordinator>,
    ActiveRefreshes,
);

impl Refresher {
    pub(super) fn new(
        coordinator: std::sync::Arc<ticketd_core::source::RefreshCoordinator>,
    ) -> Self {
        Self(coordinator, ActiveRefreshes::default())
    }
}

type ActiveRefreshes = std::sync::Mutex<std::collections::HashMap<String, RefreshControl>>;

struct RegisteredRefresh<'a> {
    id: String,
    active: &'a ActiveRefreshes,
    control: RefreshControl,
}

impl<'a> RegisteredRefresh<'a> {
    fn start(id: String, active: &'a ActiveRefreshes) -> Result<Self, SourceFailure> {
        use std::collections::hash_map::Entry;
        let mut running = active.lock().unwrap_or_else(|error| error.into_inner());
        if uuid::Uuid::parse_str(&id).is_ok()
            && let Entry::Vacant(entry) = running.entry(id.clone())
        {
            let control = RefreshControl::default();
            entry.insert(control.clone());
            return Ok(Self {
                id,
                active,
                control,
            });
        }
        Err(SourceFailure {
            code: "failed",
            message: "Invalid or already active source refresh ID".into(),
            fields: Vec::new(),
        })
    }
}

impl Drop for RegisteredRefresh<'_> {
    fn drop(&mut self) {
        self.active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.id);
        self.control.cancel();
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum RefreshUpdate {
    Started,
    Progress(RefreshProgress),
}

/// Imports matching issues and refreshes every externally owned ticket (or just `ticket`).
/// Provider calls finish before the workspace is written; per-ticket failures come back
/// in the report so the saved content stays visible beside the warning. An explicit
/// refresh waits for a running one instead of overlapping it.
#[tauri::command]
async fn refresh_sources(
    webview: tauri::Webview,
    ticket: Option<String>,
    connection: Option<String>,
    retry: Option<bool>,
    refresh_id: Option<String>,
    updates: Option<tauri::ipc::JavaScriptChannelId>,
    refresher: tauri::State<'_, Refresher>,
) -> Result<ticketd_core::source::RefreshReport, SourceFailure> {
    use tauri::Manager;

    let updates = updates.map(|channel| channel.channel_on(webview.clone()));
    let registration = refresh_id
        .map(|id| RegisteredRefresh::start(id, &refresher.1))
        .transpose()?;
    let coordinator = refresher.0.clone();
    let control = registration.as_ref().map(|run| run.control.clone());
    let progress = control.as_ref().map(RefreshControl::progress);
    let operation = source_task(webview.state(), move |registry| {
        if retry.unwrap_or(false) {
            let id = match (&connection, &ticket) {
                (Some(id), _) => Some(id.clone()),
                (None, Some(ticket)) => open_workspace()?.ticket_source_connection(ticket)?,
                (None, None) => None,
            };
            if let Some(id) = id {
                registry.retry(&id);
            }
            invalidate_registry_cache();
        }
        let engine = cached_engine(registry)?;
        let engine = if let Some(control) = control {
            engine.with_refresh_control(control)
        } else {
            engine
        };
        Ok(coordinator.refresh_connection_now(
            &engine,
            &open_workspace,
            connection.as_deref(),
            ticket.as_deref(),
        )?)
    });
    let (Some(updates), Some(mut progress)) = (updates, progress) else {
        return operation.await;
    };
    let _ = updates.send(RefreshUpdate::Started);
    tokio::pin!(operation);
    loop {
        tokio::select! {
            biased;
            Ok(()) = progress.changed() => {
                let update = *progress.borrow_and_update();
                if let Some(progress) = update {
                    let _ = updates.send(RefreshUpdate::Progress(progress));
                }
            }
            result = &mut operation => return result,
        }
    }
}

#[tauri::command]
fn cancel_source_refresh(refresh_id: String, refresher: tauri::State<'_, Refresher>) -> bool {
    let active = refresher
        .1
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(control) = active.get(&refresh_id) {
        control.cancel();
        return true;
    }
    false
}

/// What publishing would send, and whether it is allowed. No network, no write.
#[tauri::command]
fn preview_publication(
    reference: String,
    provider: String,
    destination: Option<String>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::PublicationPreview, SourceFailure> {
    let workspace = open_workspace()?;
    Ok(workspace.preview_publication(
        &cached_engine(&sources)?,
        &reference,
        &provider,
        destination.as_deref(),
    )?)
}

/// Publishes a local ticket once. The attempt is saved before the provider is called and
/// no database handle is held while waiting; an unknown outcome comes back as a
/// `publication_unresolved` failure and stays on the ticket.
#[tauri::command]
async fn publish_ticket(
    reference: String,
    provider: String,
    destination: Option<String>,
    expected_fingerprint: Option<String>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::PublishOutcome, SourceFailure> {
    source_task(sources, move |registry| {
        let mut workspace = open_workspace()?;
        Ok(workspace.publish_ticket(
            &cached_engine(registry)?,
            &reference,
            &ticketd_core::source::PublishOptions {
                connection: Some(provider),
                destination,
                now: None,
                expected_fingerprint,
                agent: None,
            },
        )?)
    })
    .await
}

/// What is known and unknown about an unresolved publication and which actions are
/// safe. With `search`, asks the source for issues that may be the one created; a
/// failed search is reported in the review, never read as "none".
#[tauri::command]
async fn review_publication(
    reference: String,
    search: bool,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::PublicationReview, SourceFailure> {
    source_task(sources, move |registry| {
        let workspace = open_workspace()?;
        Ok(workspace.review_publication(&cached_engine(registry)?, &reference, search)?)
    })
    .await
}

/// Settles an unresolved publication: attach a verified issue, or confirm that
/// nothing was created. Evidence the source cannot give leaves it unresolved.
#[tauri::command]
async fn resolve_publication(
    reference: String,
    resolution: ticketd_core::source::Resolution,
    accept_different_content: Option<bool>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::PublishOutcome, SourceFailure> {
    source_task(sources, move |registry| {
        let mut workspace = open_workspace()?;
        Ok(workspace.resolve_publication(
            &cached_engine(registry)?,
            &reference,
            &ticketd_core::source::ResolveOptions {
                resolution,
                now: None,
                agent: None,
                accept_different_content: accept_different_content.unwrap_or(false),
            },
        )?)
    })
    .await
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DesktopSourceHealth"))]
#[derive(serde::Serialize)]
pub(super) struct SourceHealth {
    /// A refresh is running now (startup, periodic or explicit).
    refreshing: bool,
    sources: Vec<ticketd_core::source::SourceStatus>,
    /// How often the periodic refresh runs while the app is open, in seconds.
    interval_secs: u64,
}

/// What the interface needs to say how fresh each source is: persisted status plus
/// whether a refresh is running. It does no network I/O.
#[tauri::command]
fn source_health(refresher: tauri::State<'_, Refresher>) -> Result<SourceHealth, SourceFailure> {
    let sources = open_workspace()?.source_statuses()?;
    Ok(SourceHealth {
        refreshing: refresher.0.is_refreshing(),
        sources,
        interval_secs: ticketd_core::source::RefreshPolicy::default().interval_secs,
    })
}

#[tauri::command]
fn source_refresh_activity(
    refresher: tauri::State<'_, Refresher>,
) -> ticketd_core::source::SourceRefreshActivity {
    refresher.0.activity().borrow().clone().for_client()
}

pub(super) fn publish_source_refresh_activity(
    app: tauri::AppHandle,
    mut updates: tokio::sync::watch::Receiver<ticketd_core::source::SourceRefreshActivity>,
) {
    use tauri::Emitter;
    tauri::async_runtime::spawn(async move {
        while updates.changed().await.is_ok() {
            let activity = updates.borrow_and_update().clone().for_client();
            let _ = app.emit("source-refresh-activity", activity);
        }
    });
}

/// Starts the periodic refresh while the desktop runs. It sleeps until the next
/// refresh is due or a workspace/source change wakes it; nothing outlives the app.
pub(super) fn start_periodic_refresh(
    coordinator: std::sync::Arc<ticketd_core::source::RefreshCoordinator>,
    sources: SourceRegistry,
    startup: crate::StartupGate,
) {
    const WORKSPACE_WAKE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(200);
    let spawned = std::thread::Builder::new()
        .name("source-refresh".into())
        .spawn(move || {
            startup.wait_staggered_blocking(std::time::Duration::from_millis(800));
            let mut reported: Option<String> = None;
            let mut seen = 0;
            loop {
                // A source that fails is recorded per source by the refresh itself,
                // and the coordinator spaces the next attempt. What it cannot record
                // (the workspace would not open, the hold could not be read) is said
                // once on stderr, and again only if it changes or comes back.
                let tick = cached_engine(&sources)
                    .map_err(ticketd_core::Error::from)
                    .and_then(|engine| coordinator.tick(&engine, &open_workspace));
                // Sleep until the next refresh is due (waking reactively on workspace or
                // source changes); a refresh that ran or failed tries again after ten seconds.
                let wait = match &tick {
                    Ok(ticketd_core::source::Run::Skipped(
                        ticketd_core::source::Skip::NotDue { in_secs },
                    )) => std::time::Duration::from_secs((*in_secs).max(1)),
                    _ => std::time::Duration::from_secs(10),
                };
                match tick {
                    Ok(_) => reported = None,
                    Err(error) => {
                        let message = error.to_string();
                        if reported.as_deref() != Some(message.as_str()) {
                            tracing::warn!(
                                error_kind = error.diagnostic_name(),
                                "periodic source refresh could not run"
                            );
                            reported = Some(message);
                        }
                    }
                }
                wake::CHANGED.wait_coalesced(&mut seen, wait, WORKSPACE_WAKE_DEBOUNCE);
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not start periodic source refresh");
    }
}

command_family![
    list_sources: blocking,
    source_extension_prepare: blocking,
    source_extension_add: blocking,
    source_extension_cancel: blocking,
    source_extension_remove: blocking,
    source_repository_routes: blocking,
    link_source_repository_project: blocking,
    create_source_repository_project: blocking,
    refresh_sources,
    cancel_source_refresh,
    take_ownership: blocking,
    source_health: blocking,
    source_refresh_activity,
    preview_publication: blocking,
    publish_ticket,
    review_publication,
    resolve_publication,
    count_by_source: blocking,
    source_check_connection,
    source_options,
    source_configuration_summary: blocking,
    source_preview,
    save_source,
    add_source_connection,
    update_source_credentials,
    rename_source_connection: blocking,
    remove_source_connection,
    project_source_candidates: blocking,
    preview_connect_source: blocking,
    connect_source_match_count: blocking,
    connect_source: blocking,
    source_conversation: blocking,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_failure_crosses_the_bridge_with_the_public_message() {
        use ticketd_core::source::SourceError;

        let error = SourceError::Unavailable("GitHub could not be reached".into())
            .with_detail("synthetic transport diagnostic");
        let failure = serde_json::to_value(SourceFailure::from(error)).expect("serializable");
        assert_eq!(
            failure,
            serde_json::json!({
                "code": "unavailable",
                "message": "GitHub could not be reached",
                "fields": [],
            })
        );
    }
}
