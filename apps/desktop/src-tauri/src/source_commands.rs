use crate::command_dispatch::blocking;
use crate::{BridgeFailure, open_workspace, wake};
use ticketd_core::{
    Project, Ticket, TicketFilter, WriteRequest, WriteResult,
    source::{ExtensionRegistry, RefreshControl, RefreshProgress, SourceError},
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
/// A source operation that failed. The desktop distinguishes host lifecycle
/// outcomes from other source errors and passes through per-field validation.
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
            ticketd_core::Error::Source(source) => source.into(),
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

impl From<SourceError> for SourceFailure {
    fn from(error: SourceError) -> Self {
        Self {
            code: error.desktop_code(),
            fields: error.issues().to_vec(),
            message: error.message_for(ticketd_core::source::Surface::Desktop),
        }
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
    #[serde(rename = "connector")]
    source: ticketd_core::source::SourceDescription,
    saved: Option<ticketd_core::source::SavedSource>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    integration_revision: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    connection_revision: Option<String>,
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
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    plugin_name: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    plugin_approval_revision: Option<String>,
}

pub(super) type SourceRegistry = std::sync::Arc<ExtensionRegistry>;

pub(crate) fn cached_engine(
    registry: &ExtensionRegistry,
) -> Result<ticketd_core::source::Engine, ticketd_core::source::SourceError> {
    crate::ensure_bundled_sources_installed();
    registry.cached_engine()
}

pub(super) async fn source_task<T: Send + 'static>(
    sources: tauri::State<'_, SourceRegistry>,
    operation: impl FnOnce(&ExtensionRegistry) -> Result<T, SourceFailure> + Send + 'static,
) -> Result<T, SourceFailure> {
    let registry = sources.inner().clone();
    blocking(move || {
        crate::ensure_bundled_sources_installed();
        operation(&registry)
    })
    .await
    .map_err(|error| SourceFailure {
        code: "failed",
        message: error.to_string(),
        fields: Vec::new(),
    })?
}

/// The available ticket sources and each of their device-local connections.
#[tauri::command]
fn list_sources(
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<SourceEntry>, SourceFailure> {
    let engine = cached_engine(&sources)?;
    let workspace = open_workspace()?;
    let saved = workspace.source_connections_with_presentation(&engine)?;
    let mut entries = Vec::new();
    for description in engine.descriptions() {
        let provider = &description.descriptor.provider;
        let builtin = provider == ticketd_core::source::GITHUB_INTEGRATION;
        let next_id = (!builtin)
            .then(|| workspace.next_source_connection_id(provider))
            .transpose()?;
        let integration_revision = if builtin {
            workspace.github_integration_revision()?
        } else {
            None
        };
        // A source whose files changed stays listed, stopped, until it is added again.
        let extension = engine
            .extension_state(provider)?
            .filter(|state| !state.bundled);
        let development = extension
            .as_ref()
            .is_some_and(|state| state.extension.development);
        let unavailable = extension.as_ref().is_some_and(|state| state.stopped);
        let plugin_name = engine.plugin_source_name(provider).map(str::to_owned);
        let plugin_approval_revision = engine.plugin_source_revision(provider).map(str::to_owned);
        let first = entries.len();
        for (source, presentation, revision) in saved
            .iter()
            .filter(|(source, _, _)| &source.provider == provider)
        {
            entries.push(SourceEntry {
                development,
                unavailable,
                source: engine.saved_description(source)?,
                saved: Some(source.clone()),
                connection_revision: Some(revision.clone()),
                connection_presentation: Some(presentation.clone()),
                next_id: next_id.clone(),
                integration_revision: None,
                extension: extension.clone(),
                plugin_name: plugin_name.clone(),
                plugin_approval_revision: plugin_approval_revision.clone(),
            });
        }
        if entries.len() == first {
            entries.push(SourceEntry {
                development,
                unavailable,
                source: description,
                saved: None,
                connection_revision: None,
                connection_presentation: None,
                next_id,
                integration_revision,
                extension,
                plugin_name,
                plugin_approval_revision,
            });
        }
    }
    for (source, presentation, revision) in saved {
        if engine.description(&source.provider).is_err() {
            entries.push(SourceEntry {
                development: false,
                unavailable: true,
                source: workspace.unavailable_source_description(&source.provider)?,
                connection_presentation: Some(presentation),
                connection_revision: Some(revision),
                saved: Some(source),
                next_id: None,
                integration_revision: None,
                extension: None,
                plugin_name: None,
                plugin_approval_revision: None,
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
    crate::ensure_bundled_sources_installed();
    let saved = open_workspace()?.saved_sources_with_revisions()?;
    pending
        .prepare(&sources, std::path::Path::new(&path), &saved)
        .map_err(SourceFailure::from)
}

#[tauri::command]
fn source_extension_pending(
    pending: tauri::State<'_, std::sync::Arc<ticketd_core::source::PendingExtensions>>,
) -> Option<ticketd_core::source::PendingConsent> {
    pending.command()
}

/// Only the main window can approve the held folder.
#[tauri::command]
fn source_extension_add(
    token: String,
    sources: tauri::State<'_, SourceRegistry>,
    pending: tauri::State<'_, std::sync::Arc<ticketd_core::source::PendingExtensions>>,
) -> Result<ticketd_core::source::RegisteredExtension, SourceFailure> {
    crate::ensure_bundled_sources_installed();
    let saved = open_workspace()?.saved_sources_with_revisions()?;
    let registered = pending
        .approve(&sources, &token, &saved)
        .map_err(SourceFailure::from)?;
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
    approval_revision: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<(), SourceFailure> {
    crate::ensure_bundled_sources_installed();
    sources
        .remove_if_current(&id, &approval_revision)
        .map_err(SourceFailure::from)?;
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
    approval_revision: Option<String>,
    config: ticketd_core::source::ConfigValues,
    connection: Option<String>,
    shared_sign_in: Option<uuid::Uuid>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::ConnectionInfo, SourceFailure> {
    source_task(sources, move |registry| {
        if let Some(revision) = shared_sign_in {
            if connection.is_some() {
                return Err(SourceError::Rejected(
                    "Choose a new ticket source connection to share a sign-in.".into(),
                )
                .into());
            }
            let approval = approval_revision
                .as_deref()
                .ok_or_else(|| SourceError::Rejected("Choose the plugin sign-in again.".into()))?;
            return Ok(open_workspace()?.check_plugin_source_with_sign_in(
                registry, &provider, approval, revision, &config,
            )?);
        }
        let engine = registry.engine_for_approval(&provider, approval_revision.as_deref())?;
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
fn plugin_source_connector_sign_in(
    provider: String,
    approval_revision: String,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Option<ticketd_core::source::PluginSignInChoice>, SourceFailure> {
    Ok(
        open_workspace()?.plugin_source_connector_choice(
            &sources,
            &provider,
            &approval_revision,
        )?,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Tauri decodes the named bridge arguments separately"
)]
#[tauri::command]
async fn source_options(
    provider: String,
    approval_revision: Option<String>,
    field: String,
    query: String,
    config: ticketd_core::source::ConfigValues,
    connection: Option<String>,
    shared_sign_in: Option<uuid::Uuid>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<ticketd_core::source::ChoiceOption>, SourceFailure> {
    source_task(sources, move |registry| {
        if let Some(revision) = shared_sign_in {
            if connection.is_some() {
                return Err(SourceError::Rejected(
                    "Choose a new ticket source connection to share a sign-in.".into(),
                )
                .into());
            }
            let approval = approval_revision
                .as_deref()
                .ok_or_else(|| SourceError::Rejected("Choose the plugin sign-in again.".into()))?;
            return Ok(open_workspace()?.plugin_source_options_with_sign_in(
                registry, &provider, approval, revision, &field, &query, &config,
            )?);
        }
        let engine = registry.engine_for_approval(&provider, approval_revision.as_deref())?;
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
    approval_revision: Option<String>,
    config: ticketd_core::source::ConfigValues,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<Vec<ticketd_core::source::SummaryPart>, SourceFailure> {
    crate::ensure_bundled_sources_installed();
    Ok(sources
        .engine_for_approval(&provider, approval_revision.as_deref())?
        .configuration_summary(&provider, &config)?)
}

#[tauri::command]
async fn source_preview(
    provider: String,
    approval_revision: Option<String>,
    config: ticketd_core::source::ConfigValues,
    connection: Option<String>,
    shared_sign_in: Option<uuid::Uuid>,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::DiscoveryPreview, SourceFailure> {
    source_task(sources, move |registry| {
        if let Some(revision) = shared_sign_in {
            if connection.is_some() {
                return Err(SourceError::Rejected(
                    "Choose a new ticket source connection to share a sign-in.".into(),
                )
                .into());
            }
            let approval = approval_revision
                .as_deref()
                .ok_or_else(|| SourceError::Rejected("Choose the plugin sign-in again.".into()))?;
            return Ok(open_workspace()?.preview_plugin_source_with_sign_in(
                registry, &provider, approval, revision, &config,
            )?);
        }
        let engine = registry.engine_for_approval(&provider, approval_revision.as_deref())?;
        let workspace = open_workspace()?;
        Ok(workspace.preview_source(&engine, &provider, connection.as_deref(), &config)?)
    })
    .await
}

#[tauri::command]
async fn save_source(
    provider: String,
    approval_revision: Option<String>,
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
        let engine = registry.engine_for_approval(&provider, approval_revision.as_deref())?;
        let mut workspace = open_workspace()?;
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
    approval_revision: Option<String>,
    connection: String,
    name: String,
    config: ticketd_core::source::ConfigValues,
    shared_sign_in: Option<uuid::Uuid>,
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
        if let Some(revision) = shared_sign_in {
            let approval = approval_revision
                .as_deref()
                .ok_or_else(|| SourceError::Rejected("Choose the plugin sign-in again.".into()))?;
            let outcome = open_workspace()?.add_plugin_source_with_sign_in(
                registry,
                &provider,
                approval,
                revision,
                Some(&connection),
                Some(&name),
                &config,
            )?;
            wake::CHANGED.notify();
            return Ok(outcome);
        }
        let engine = registry.engine_for_approval(&provider, approval_revision.as_deref())?;
        let outcome = open_workspace()?.add_source_connection(
            &engine,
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
    provider: String,
    approval_revision: Option<String>,
    connection: String,
    connection_revision: String,
    credentials: ticketd_core::source::ConfigValues,
    sources: tauri::State<'_, SourceRegistry>,
) -> Result<ticketd_core::source::SavedSource, SourceFailure> {
    source_task(sources, move |registry| {
        let engine = registry.engine_for_approval(&provider, approval_revision.as_deref())?;
        let saved = open_workspace()?.update_source_credentials_for_revision(
            &engine,
            &provider,
            &connection,
            &connection_revision,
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
    source_task(sources, move |registry| {
        open_workspace()?.remove_source_connection_with_registry(registry, &connection)?;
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
        let engine = registry.engine()?;
        if retry.unwrap_or(false) {
            let id = match (&connection, &ticket) {
                (Some(id), _) => Some(id.clone()),
                (None, Some(ticket)) => open_workspace()?.ticket_source_connection(ticket)?,
                (None, None) => None,
            };
            if let Some(id) = id {
                registry.retry(&open_workspace()?, &engine, &id)?;
            }
        }
        let engine = if let Some(control) = control {
            engine.with_refresh_control(control)
        } else {
            engine
        };
        Ok(coordinator.refresh_connection_now(
            &engine,
            &|| {
                let workspace = open_workspace()?;
                if retry.unwrap_or(false) {
                    let id = match (&connection, &ticket) {
                        (Some(id), _) => Some(id.clone()),
                        (None, Some(ticket)) => workspace.ticket_source_connection(ticket)?,
                        (None, None) => None,
                    };
                    if let Some(id) = id {
                        registry.retry(&workspace, &engine, &id)?;
                    }
                }
                Ok(workspace)
            },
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
    let engine = cached_engine(&sources)?;
    let workspace = open_workspace()?;
    Ok(workspace.preview_publication(&engine, &reference, &provider, destination.as_deref())?)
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
        let engine = cached_engine(registry)?;
        let mut workspace = open_workspace()?;
        Ok(workspace.publish_ticket(
            &engine,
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
        let engine = cached_engine(registry)?;
        let workspace = open_workspace()?;
        Ok(workspace.review_publication(&engine, &reference, search)?)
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
        let engine = cached_engine(registry)?;
        let mut workspace = open_workspace()?;
        Ok(workspace.resolve_publication(
            &engine,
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
    /// Saved ticket sources whose plugin programs are paused until Try again.
    paused_program_connections: Vec<String>,
    /// How often the periodic refresh runs while the app is open, in seconds.
    interval_secs: u64,
}

/// What the interface needs to say how fresh each source is: persisted status plus
/// whether a refresh is running. It does no network I/O.
#[tauri::command]
fn source_health(
    refresher: tauri::State<'_, Refresher>,
    registry: tauri::State<'_, SourceRegistry>,
) -> Result<SourceHealth, SourceFailure> {
    let sources = open_workspace()?.source_statuses()?;
    let engine = cached_engine(&registry)?;
    let paused_program_connections = sources
        .iter()
        .filter_map(|status| {
            let id = status.connection_id.as_ref()?;
            engine
                .plugin_source_program_stopped(&status.provider, id)
                .then(|| id.clone())
        })
        .collect();
    Ok(SourceHealth {
        refreshing: refresher.0.is_refreshing(),
        sources,
        paused_program_connections,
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

const SOURCE_SHUTDOWN_EVENT: &str = "source-extension-shutdown-unconfirmed";
const SOURCE_SHUTDOWN_LISTENING: &str = "source-extension-shutdown-listening";

pub(super) fn publish_source_shutdown_notices(app: tauri::AppHandle, sources: SourceRegistry) {
    use tauri::Listener;

    let (ready, mut subscriptions) = tokio::sync::watch::channel(());
    app.listen(SOURCE_SHUTDOWN_LISTENING, move |_| {
        let _ = ready.send(());
    });
    tauri::async_runtime::spawn(async move {
        let mut publisher = SourceShutdownNotices::new(app);
        loop {
            tokio::select! {
                ready = subscriptions.changed() => {
                    if ready.is_err() {
                        break;
                    }
                    publisher.replay();
                }
                notices = sources.next_shutdown_notices() => {
                    let Some(notices) = notices else { break };
                    for notice in notices {
                        publisher.record(notice);
                    }
                }
            }
        }
    });
}

#[derive(serde::Serialize)]
struct SourceShutdownNotice {
    id: usize,
    message: String,
}

struct SourceShutdownNotices<R: tauri::Runtime> {
    app: tauri::AppHandle<R>,
    notices: Vec<SourceShutdownNotice>,
    listening: bool,
}

impl<R: tauri::Runtime> SourceShutdownNotices<R> {
    fn new(app: tauri::AppHandle<R>) -> Self {
        Self {
            app,
            notices: Vec::new(),
            listening: false,
        }
    }

    fn record(&mut self, notice: SourceError) {
        use tauri::Emitter;

        let notice = SourceShutdownNotice {
            id: self.notices.len() + 1,
            message: notice.message_for(ticketd_core::source::Surface::Desktop),
        };
        if self.listening {
            let _ = self.app.emit(SOURCE_SHUTDOWN_EVENT, &notice);
        }
        self.notices.push(notice);
    }

    fn replay(&mut self) {
        use tauri::Emitter;

        // The Host reports each approval once. Keep its notices for the first
        // listener and any later WebView subscription within this app session.
        self.listening = true;
        for notice in &self.notices {
            let _ = self.app.emit(SOURCE_SHUTDOWN_EVENT, notice);
        }
    }
}

/// Starts the periodic refresh while the desktop runs. It sleeps until the next
/// refresh is due or a workspace/source change wakes it; nothing outlives the app.
pub(super) fn start_periodic_refresh(
    coordinator: std::sync::Arc<ticketd_core::source::RefreshCoordinator>,
    sources: SourceRegistry,
    startup: crate::StartupGate,
) {
    use ticketd_core::source::{Run, Skip};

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
                // (the workspace would not open, the hold could not be read) is logged
                // only when the failure changes or comes back.
                let tick = cached_engine(&sources)
                    .map_err(ticketd_core::Error::from)
                    .and_then(|engine| coordinator.tick(&engine, &open_workspace));
                // Sleep until the next refresh is due (waking reactively on workspace or
                // source changes); a refresh that ran or failed tries again after ten seconds.
                let wait = match &tick {
                    Ok(Run::Skipped(Skip::NotDue { in_secs })) => {
                        std::time::Duration::from_secs((*in_secs).max(1)).min(wake::IDLE)
                    }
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
    source_extension_pending: blocking,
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
    plugin_source_connector_sign_in: blocking,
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
    use ticketd_core::source::ExtensionLifecycleFailure;

    #[test]
    fn a_source_failure_crosses_the_bridge_with_the_public_message() {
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

    #[test]
    fn desktop_source_failures_distinguish_approval_and_shutdown_from_transport() {
        for (failure, code) in [
            (
                ExtensionLifecycleFailure::ApprovalRetired,
                "extension_approval_retired",
            ),
            (
                ExtensionLifecycleFailure::ShutdownUnconfirmed,
                "extension_shutdown_unconfirmed",
            ),
            (
                ExtensionLifecycleFailure::RegistrationChanged,
                "extension_registration_changed",
            ),
        ] {
            let error = SourceError::ExtensionLifecycle {
                failure,
                message: "synthetic host outcome".into(),
                source: None,
            };
            assert_eq!(error.code(), "unavailable");
            assert_eq!(SourceFailure::from(error).code, code);
        }
    }

    #[test]
    fn shutdown_notices_reach_the_bridge_before_and_after_subscribing() {
        use tauri::Listener;

        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        let mut publisher = SourceShutdownNotices::new(app.handle().clone());
        let message = "host could not confirm shutdown";
        let notice = || SourceError::ExtensionLifecycle {
            failure: ExtensionLifecycleFailure::ShutdownUnconfirmed,
            message: message.into(),
            source: None,
        };
        publisher.record(notice());

        let (sent, received) = std::sync::mpsc::channel();
        app.listen(SOURCE_SHUTDOWN_EVENT, move |event| {
            let notice = serde_json::from_str::<serde_json::Value>(event.payload())
                .expect("shutdown notice payload");
            sent.send(notice).expect("listener is active");
        });
        let early = serde_json::json!({ "id": 1, "message": message });
        let live = serde_json::json!({ "id": 2, "message": message });
        publisher.replay();
        assert_eq!(received.try_recv().expect("early shutdown event"), early);

        publisher.record(notice());
        assert_eq!(received.try_recv().expect("live shutdown event"), live);

        publisher.replay();
        assert_eq!(received.try_recv().expect("replayed early notice"), early);
        assert_eq!(received.try_recv().expect("replayed live notice"), live);
        assert_eq!(
            received.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        );
    }
}
