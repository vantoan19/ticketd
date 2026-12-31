//! The ticketd-owned engine that runs adapters.
//!
//! The engine validates configuration against each adapter's schema, drives
//! paging, enforces bounds, and de-duplicates by external identity. It is the
//! caller of [`TicketSource`] methods and holds no database handle: workflows
//! on [`crate::Workspace`] fetch through the engine first and then apply the
//! result in a short transaction.

use std::{
    collections::HashSet,
    ops::ControlFlow,
    sync::{Arc, OnceLock},
};

use serde::{Deserialize, Serialize};

use super::{
    Asking, Facts, New, SourceConnection, SourceDescription, SummaryPart, TicketSource, Which,
    connection,
    contract::{
        CONTRACT_VERSION, Capability, ConnectionCheck, ConnectionInfo, Conversation,
        DerivedConfiguration, ExternalIdentity, ExternalIssue, ExternalRef, ExternalState,
        FetchedIssue, PublicationCandidates, PublicationSearch, PublishRequest, SkippedPartition,
        SourceDescriptor, SourceError, StateCategory,
    },
    extension::{ExtensionApprovals, RegistryApprovals},
    schema::{ChoiceOption, ConfigValues, FieldKind, OptionSource},
};

/// Issues requested per provider call.
const PAGE_SIZE: usize = 100;
/// An adapter that keeps returning continuations is stopped after this many pages.
const MAX_PAGES: usize = 200;
/// Issues a preview examines before it stops counting.
const PREVIEW_SCAN_LIMIT: usize = 200;
/// Issues a preview lists.
const PREVIEW_LIST_LIMIT: usize = 25;
/// Most options returned for a selector.
const OPTION_LIMIT: usize = 50;

/// An issue as listed in a preview. It carries no description, so a preview
/// never renders more of the external record than it needs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewIssue {
    pub display: String,
    /// Short name for the preview table, with the place omitted only as
    /// directed by the adapter.
    pub label: String,
    pub url: String,
    pub title: String,
    /// Existing ticket with this external identity, including retained provenance.
    pub ticket: Option<String>,
    pub state: ExternalState,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    pub updated_at: String,
}

/// What discovery would find. Previewing imports nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryPreview {
    pub provider: String,
    pub account: String,
    /// The first matches, at most [`PREVIEW_LIST_LIMIT`].
    pub issues: Vec<PreviewIssue>,
    /// Matches counted so far.
    pub matched: usize,
    pub new: usize,
    pub already_here: usize,
    /// False when counting stopped at the scan limit, so more matches exist.
    pub complete: bool,
}

/// How a full discovery walk ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverySummary {
    /// Distinct issues passed to the visitor.
    pub seen: usize,
    /// False when the visitor stopped the walk early.
    pub complete: bool,
    /// Parts of the discovery rules the adapter skipped because they could not
    /// be read (a repository that is gone, for example).
    pub skipped: Vec<SkippedPartition>,
}

#[derive(Clone)]
struct Registered {
    provider: String,
    source: Arc<dyn TicketSource>,
    connection: Option<Arc<SourceConnection>>,
    github: Option<Arc<super::github::Workflow>>,
}

impl Registered {
    fn new(source: Arc<dyn TicketSource>) -> Self {
        let provider = source
            .facts(&ConfigValues::new())
            .description
            .descriptor
            .provider;
        Self {
            provider,
            source,
            connection: None,
            github: None,
        }
    }

    fn facts(&self) -> Facts {
        match &self.connection {
            Some(connection) => self.source.facts(&connection.settings),
            None => self.source.facts(&ConfigValues::new()),
        }
    }

    fn connection(&self, raw: &ConfigValues) -> Arc<SourceConnection> {
        self.connection
            .as_ref()
            .map(|bound| bound.for_request(raw))
            .unwrap_or_else(|| {
                Arc::new(SourceConnection::open(
                    self.facts().description.descriptor.schema,
                    None,
                    raw,
                    Default::default(),
                    None,
                    crate::keys::Keys::default(),
                    None,
                ))
            })
    }
}

#[derive(Clone, Default)]
pub struct Engine {
    sources: Vec<Registered>,
    refresh: Option<super::RefreshControl>,
    publication_preflight: Option<super::publication::PublicationSend>,
    key_replacement_revision: Option<Arc<OnceLock<String>>>,
    extension_approvals: Option<std::sync::Arc<RegistryApprovals>>,
    keys: crate::keys::Keys,
}

impl Engine {
    pub(super) fn with_publication_preflight(
        &self,
        preflight: Option<super::publication::PublicationSend>,
    ) -> Self {
        let mut scoped = self.clone();
        scoped.publication_preflight = preflight;
        scoped
    }

    pub(super) fn using_keys(mut self, keys: crate::keys::Keys) -> Self {
        self.keys = keys;
        self
    }

    /// An engine using the credential associated with one local connection.
    pub fn for_connection(&self, provider: &str, id: &str, config: &ConfigValues) -> Self {
        self.for_connection_with_secret_refs(
            provider,
            id,
            config,
            &crate::keys::References::new(),
            None,
            None,
        )
    }

    pub(super) fn for_connection_with_secret_refs(
        &self,
        provider: &str,
        id: &str,
        config: &ConfigValues,
        references: &crate::keys::References,
        permitted_env: Option<&super::CredentialEnvironment>,
        binding: Option<&super::credentials::CredentialBinding>,
    ) -> Self {
        let mut scoped = self.clone();
        if let Some(entry) = scoped
            .sources
            .iter_mut()
            .find(|entry| entry.provider == provider)
        {
            let schema = entry.facts().description.descriptor.schema;
            let mut connection = SourceConnection::open(
                schema,
                Some(id),
                config,
                references.clone(),
                permitted_env.cloned(),
                self.keys.clone(),
                binding.cloned(),
            )
            .with_key_replacement_revision(self.key_replacement_revision.clone());
            // The integration selects a host outside the editable settings schema.
            if provider == super::github::PROVIDER
                && let Some(site) = config.get(super::github::SITE_CONFIG)
            {
                connection
                    .settings
                    .insert(super::github::SITE_CONFIG.into(), site.clone());
            }
            entry.connection = Some(Arc::new(connection));
            entry.github = None;
        }
        scoped
    }

    pub(super) fn with_borrowed_program_sign_in(
        mut self,
        provider: &str,
        current: crate::plugins::programs::BindingCurrent,
    ) -> Result<Self, SourceError> {
        let connection = self
            .sources
            .iter_mut()
            .find(|entry| entry.provider == provider)
            .and_then(|entry| entry.connection.as_mut())
            .and_then(Arc::get_mut)
            .ok_or_else(|| {
                SourceError::Protocol("missing exclusive source setup connection".into())
            })?;
        connection.set_borrowed_program_sign_in(current);
        Ok(self)
    }

    pub(super) fn borrowed_program_tools(&self, provider: &str) -> Option<Vec<rmcp::model::Tool>> {
        let borrowed = self
            .entry(provider)
            .ok()?
            .connection
            .as_ref()?
            .borrowed_program_sign_in()?;
        Some(borrowed.trial.get()?.program().tools())
    }

    pub(super) fn with_workflow_credentials(
        &self,
        provider: &str,
        config: &ConfigValues,
    ) -> Result<Self, SourceError> {
        self.check_refresh_canceled()?;
        let mut scoped = self.clone();
        let entry = scoped
            .sources
            .iter_mut()
            .find(|entry| entry.provider == provider)
            .ok_or_else(|| SourceError::UnknownProvider(provider.to_owned()))?;
        let facts = entry.facts();
        let connection = self.checked_connection(entry, config)?;
        if connection::has_key(&facts.description.descriptor.schema) {
            with_guidance(&facts, connection.keys())?;
        }
        entry.connection = Some(connection);
        if provider == super::github::PROVIDER {
            entry.github = Some(Arc::new(super::github::Workflow::shared()));
        }
        Ok(scoped)
    }

    fn checked_connection(
        &self,
        entry: &Registered,
        raw: &ConfigValues,
    ) -> Result<Arc<SourceConnection>, SourceError> {
        let connection = entry.connection(raw);
        if let Some(plugin) = self.plugin_source(&entry.provider) {
            connection.verify_plugin_binding(plugin)?;
        }
        Ok(connection)
    }

    pub(super) fn with_key_recheck(&self, revision: Arc<OnceLock<String>>) -> Self {
        let mut scoped = self.clone();
        scoped.key_replacement_revision = Some(revision);
        scoped
    }

    /// Scopes progress and cancellation to this refresh and its connection calls.
    pub fn with_refresh_control(mut self, control: super::RefreshControl) -> Self {
        self.refresh = Some(control);
        self
    }

    pub(super) fn observe_connection(
        &self,
        progress: impl Fn(Option<super::RefreshProgress>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            refresh: Some(
                self.refresh
                    .clone()
                    .unwrap_or_default()
                    .observe_connection(progress),
            ),
            ..self.clone()
        }
    }

    pub(super) fn sharing_github_workflow(mut self, checked: &Self) -> Self {
        if let Some(entry) = self
            .sources
            .iter_mut()
            .find(|entry| entry.provider == super::github::PROVIDER)
        {
            entry.github = checked
                .entry(super::github::PROVIDER)
                .ok()
                .and_then(|entry| entry.github.clone());
        }
        self
    }

    pub(super) fn refresh_control(&self) -> Option<&super::RefreshControl> {
        self.refresh.as_ref()
    }

    pub(super) fn check_refresh_canceled(&self) -> Result<(), SourceError> {
        if let Some(refresh) = &self.refresh {
            refresh.check()?;
        }
        Ok(())
    }

    pub(super) fn effective_site(&self, provider: &str) -> Result<Option<String>, SourceError> {
        Ok(self.entry(provider)?.facts().site)
    }

    /// An engine with no adapters.
    pub fn new() -> Self {
        Self::default()
    }

    /// An engine with every adapter built into ticketd, using ambient
    /// credentials and the real network.
    pub fn builtin() -> Self {
        // The built-in adapter speaks the current contract by construction (a
        // test registers it through `register_source` to prove it), so it is added directly
        // rather than through a check whose failure could only be ignored.
        Self {
            sources: super::builtin_sources()
                .into_iter()
                .map(Registered::new)
                .collect(),
            ..Self::default()
        }
    }

    pub(super) fn set_extension_approvals(&mut self, approvals: RegistryApprovals) {
        self.extension_approvals = Some(approvals.into());
    }

    pub(super) fn extension_approvals(&self) -> Option<&RegistryApprovals> {
        self.extension_approvals.as_deref()
    }

    // Workflows use the guard that belongs to the engine that gathered
    // the results.
    pub(super) fn lock_extension_approval(
        &self,
        provider: &str,
        source_id: Option<&str>,
    ) -> Result<ExtensionApprovals<'_>, SourceError> {
        self.lock_extension_approvals_for([provider])
            .require(provider, source_id)
    }

    pub(super) fn lock_extension_approvals_for<'a>(
        &self,
        providers: impl IntoIterator<Item = &'a str>,
    ) -> ExtensionApprovals<'_> {
        ExtensionApprovals::lock(self.extension_approvals(), providers)
    }

    /// Adds an adapter, refusing one that speaks another contract version or
    /// reuses a provider id.
    pub fn register_source(&mut self, source: Box<dyn TicketSource>) -> Result<(), SourceError> {
        let descriptor = source.facts(&ConfigValues::new()).description.descriptor;
        if descriptor.contract_version != CONTRACT_VERSION {
            return Err(SourceError::IncompatibleContract {
                provider: descriptor.provider,
                found: descriptor.contract_version,
            });
        }
        descriptor
            .schema
            .check_definition()
            .map_err(SourceError::InvalidConfiguration)?;
        if self
            .sources
            .iter()
            .any(|entry| entry.provider == descriptor.provider)
        {
            return Err(SourceError::Protocol(format!(
                "source '{}' is registered twice",
                descriptor.provider
            )));
        }
        self.sources.push(Registered {
            provider: descriptor.provider,
            source: source.into(),
            connection: None,
            github: None,
        });
        Ok(())
    }

    pub fn descriptors(&self) -> Vec<SourceDescriptor> {
        self.sources
            .iter()
            .map(|entry| entry.facts().description.descriptor)
            .collect()
    }

    pub fn descriptions(&self) -> Vec<SourceDescription> {
        self.sources
            .iter()
            .map(|entry| entry.facts().description)
            .collect()
    }

    pub fn description(&self, provider: &str) -> Result<SourceDescription, SourceError> {
        let entry = self.entry(provider)?;
        let mut description = entry.facts().description;
        if let Some(plugin) = self.plugin_source(provider)
            && let Some(connection) = &entry.connection
            && let Some(id) = &connection.id
        {
            description
                .descriptor
                .capabilities
                .extend(plugin.cached_capabilities(id, &connection.settings));
        }
        Ok(description)
    }

    pub fn saved_description(
        &self,
        saved: &super::SavedSource,
    ) -> Result<SourceDescription, SourceError> {
        self.for_connection(&saved.provider, &saved.id, &saved.config)
            .description(&saved.provider)
    }

    /// Metadata available for old workspaces and issues synced from another
    /// device before there was any cached presentation data.
    pub(crate) fn builtin_description(provider: &str) -> Option<&'static SourceDescription> {
        static DESCRIPTIONS: OnceLock<Vec<SourceDescription>> = OnceLock::new();
        DESCRIPTIONS
            .get_or_init(|| Self::builtin().descriptions())
            .iter()
            .find(|description| description.descriptor.provider == provider)
    }

    pub fn configuration_summary(
        &self,
        provider: &str,
        config: &ConfigValues,
    ) -> Result<Vec<SummaryPart>, SourceError> {
        self.entry(provider)?;
        Ok(if provider == super::github::PROVIDER {
            super::github::configuration_summary(config)
        } else {
            Vec::new()
        })
    }

    pub fn descriptor(&self, provider: &str) -> Result<SourceDescriptor, SourceError> {
        Ok(self.description(provider)?.descriptor)
    }

    /// Normalizes `raw` against the adapter's schema.
    pub fn validate(
        &self,
        provider: &str,
        raw: &ConfigValues,
    ) -> Result<ConfigValues, SourceError> {
        let descriptor = self.descriptor(provider)?;
        descriptor
            .schema
            .validate(raw)
            .map_err(SourceError::InvalidConfiguration)
    }

    /// Checks both the schema and the provider's rules for a complete draft.
    pub fn validate_configuration(
        &self,
        provider: &str,
        raw: &ConfigValues,
    ) -> Result<ConfigValues, SourceError> {
        let scoped = self.with_workflow_credentials(provider, raw)?;
        let config = scoped.normalize_draft(provider, raw)?;
        scoped.account(provider, &config, true)?;
        Ok(config)
    }

    /// The preview checks the account next, so it needs only the normalized form here.
    pub(super) fn normalize_draft(
        &self,
        provider: &str,
        raw: &ConfigValues,
    ) -> Result<ConfigValues, SourceError> {
        let entry = self.entry(provider)?;
        let connection = self.checked_connection(entry, raw)?;
        with_guidance(&entry.facts(), connection.checked(raw))
    }

    /// Verifies credentials and permissions for validated or unvalidated values.
    pub fn check_connection(
        &self,
        provider: &str,
        raw: &ConfigValues,
    ) -> Result<ConnectionInfo, SourceError> {
        Ok(self.check(provider, raw)?.connection)
    }

    pub(crate) fn check(
        &self,
        provider: &str,
        raw: &ConfigValues,
    ) -> Result<ConnectionCheck, SourceError> {
        self.account(provider, raw, false)
    }

    pub(super) fn account(
        &self,
        provider: &str,
        raw: &ConfigValues,
        saving: bool,
    ) -> Result<ConnectionCheck, SourceError> {
        self.ask(provider, raw, false, |source, by| {
            // Saving already checked the full form. GitHub binds its host
            // separately and accepts settings outside the editable schema.
            if saving || provider == super::github::PROVIDER {
                return source.account(by, saving);
            }
            let settings = by.connection.account_settings(raw)?;
            source.account(
                Asking {
                    settings: &settings,
                    ..by
                },
                saving,
            )
        })
    }

    /// Dynamic options for a selector, narrowed by what the person typed.
    pub fn options(
        &self,
        provider: &str,
        field: &str,
        query: &str,
        raw: &ConfigValues,
    ) -> Result<Vec<ChoiceOption>, SourceError> {
        let descriptor = self.descriptor(provider)?;
        let known = descriptor.schema.field(field).map(|f| &f.kind);
        match known {
            Some(FieldKind::MultiSelect {
                options: OptionSource::Dynamic { .. },
                ..
            }) => {}
            _ => {
                return Err(SourceError::InvalidConfiguration(vec![
                    super::schema::FieldIssue::for_field(field, "does not offer dynamic options"),
                ]));
            }
        }
        let mut options = self.ask(provider, raw, false, |source, by| {
            source.choices(by, field, query.trim())
        })?;
        options.truncate(OPTION_LIMIT);
        Ok(options)
    }

    /// Walks every page of discovery results, passing each distinct issue to
    /// `visit` until it returns `Break`. This is the entry point import and
    /// refresh build on; it performs no persistence itself.
    pub fn discover(
        &self,
        provider: &str,
        raw: &ConfigValues,
        mut visit: impl FnMut(ExternalIssue) -> ControlFlow<()>,
    ) -> Result<DiscoverySummary, SourceError> {
        let descriptor = self.descriptor(provider)?;
        if !descriptor.capabilities.contains(&Capability::Discover) {
            return Err(SourceError::Unsupported("discovery"));
        }
        self.ask(provider, raw, true, |source, by| {
            let mut seen_identities = HashSet::new();
            let mut seen_cursors = HashSet::new();
            let mut cursor: Option<String> = None;
            let mut seen = 0;
            let mut skipped = Vec::new();
            for _ in 0..MAX_PAGES {
                self.check_refresh_canceled()?;
                let page = source.list(by, cursor.as_deref(), PAGE_SIZE)?;
                skipped.extend(page.skipped);
                for issue in page.issues {
                    verify_issue(provider, &issue)?;
                    if !seen_identities.insert(issue.reference.identity.clone()) {
                        continue;
                    }
                    seen += 1;
                    if visit(issue).is_break() {
                        return Ok(DiscoverySummary {
                            seen,
                            complete: false,
                            skipped,
                        });
                    }
                }
                match page.next_cursor {
                    None => {
                        return Ok(DiscoverySummary {
                            seen,
                            complete: true,
                            skipped,
                        });
                    }
                    Some(next) => {
                        if !seen_cursors.insert(next.clone()) {
                            return Err(SourceError::Protocol(
                                "paging did not make progress".into(),
                            ));
                        }
                        cursor = Some(next);
                    }
                }
            }
            Err(SourceError::Protocol(
                if self.plugin_source_name(provider).is_some() {
                    "Discovery reached 200 pages. Choose fewer places or narrow the scope in the plugin's settings."
                } else {
                    "discovery returned too many pages"
                }.into(),
            ))
        })
    }

    /// Reports what discovery would match, after confirming the connection.
    /// Nothing is imported or stored.
    pub fn preview(
        &self,
        provider: &str,
        raw: &ConfigValues,
    ) -> Result<DiscoveryPreview, SourceError> {
        let scoped = self.with_workflow_credentials(provider, raw)?;
        let config = scoped.normalize_draft(provider, raw)?;
        scoped
            .preview_with(provider, &config, |_| None)
            .map(|(preview, _, _)| preview)
    }

    pub(crate) fn preview_with(
        &self,
        provider: &str,
        config: &ConfigValues,
        mut existing: impl FnMut(&ExternalIdentity) -> Option<String>,
    ) -> Result<(DiscoveryPreview, DerivedConfiguration, ConnectionInfo), SourceError> {
        let ConnectionCheck {
            connection,
            derived,
        } = self.account(provider, config, true)?;
        let issue_name = self.description(provider)?.presentation.issue_name;
        let mut issues = Vec::new();
        let mut matched = 0;
        let mut already_here = 0;
        let discovery_config = super::configured_storage::discovery_configuration(
            provider,
            config,
            &connection.account,
        );
        let summary = self.discover(provider, &discovery_config, |issue| {
            matched += 1;
            let ticket = existing(&issue.reference.identity);
            already_here += usize::from(ticket.is_some());
            if issues.len() < PREVIEW_LIST_LIMIT {
                issues.push(PreviewIssue {
                    ticket,
                    label: issue_name.preview_label(&issue.reference.locator, &issue.display),
                    display: issue.display,
                    url: issue.url,
                    title: issue.title,
                    state: issue.state,
                    assignees: issue.assignees,
                    labels: issue.labels,
                    updated_at: issue.updated_at,
                });
            }
            if matched >= PREVIEW_SCAN_LIMIT {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })?;
        // Saving rules that name a repository nobody can read is a mistake the
        // person should hear about now; a refresh tolerates it later.
        if let Some(part) = summary.skipped.first() {
            // Name the setting, once, so the person is pointed at the field.
            if let Some(field) = &part.field {
                return Err(SourceError::InvalidConfiguration(vec![
                    super::schema::FieldIssue::for_field(
                        field,
                        format!("cannot be used: {}", part.message),
                    ),
                ]));
            }
            return Err(if part.code == "forbidden" {
                SourceError::Forbidden(part.message.clone())
            } else {
                SourceError::NotFound(part.message.clone())
            });
        }
        // Stopping exactly at the limit still proves nothing about what follows.
        let complete = summary.complete;
        let preview = DiscoveryPreview {
            provider: provider.to_owned(),
            account: connection.account.clone(),
            issues,
            matched,
            new: matched - already_here,
            already_here,
            complete,
        };
        Ok((preview, derived, connection))
    }

    /// Re-reads one issue by reference.
    pub fn fetch(
        &self,
        provider: &str,
        raw: &ConfigValues,
        reference: &ExternalRef,
    ) -> Result<ExternalIssue, SourceError> {
        let fetched = self.fetch_tracked(provider, raw, reference)?;
        if fetched.transferred_from.is_some() {
            return Err(different_issue());
        }
        Ok(fetched.issue)
    }

    /// Refresh alone can adopt verified changes to the identity of a saved issue.
    pub(super) fn fetch_tracked(
        &self,
        provider: &str,
        raw: &ConfigValues,
        reference: &ExternalRef,
    ) -> Result<FetchedIssue, SourceError> {
        verify_identity(provider, &reference.identity)?;
        if !self
            .descriptor(provider)?
            .capabilities
            .contains(&Capability::Fetch)
        {
            return Err(SourceError::Unsupported("fetching"));
        }
        let fetched = self.ask(provider, raw, true, |source, by| {
            source.get(by, Which::Known(reference))
        })?;
        verify_issue(provider, &fetched.issue)?;
        if fetched.issue.reference.identity != reference.identity
            && fetched.transferred_from.as_ref() != Some(reference)
        {
            return Err(different_issue());
        }
        Ok(fetched)
    }

    // Only GitHub encodes the web host into the issue identity.
    pub(super) fn issue_site(&self, provider: &str) -> Result<Option<String>, SourceError> {
        let entry = self.entry(provider)?;
        if provider != super::github::PROVIDER {
            return Ok(None);
        }
        Ok(entry.facts().site.map(|site| {
            if site.is_empty() {
                "github.com".into()
            } else {
                site
            }
        }))
    }

    /// Maps a configured repository or publication destination to a Project remote, offline.
    pub fn repository_for_destination(
        &self,
        provider: &str,
        destination: &str,
    ) -> Result<Option<String>, SourceError> {
        let entry = self.entry(provider)?;
        Ok(entry.facts().repository_host.and_then(|host| {
            crate::project_remote::normalize_project_remote(&format!("{host}/{destination}"))
        }))
    }

    /// Whether both spellings name the same destination under the provider's rules.
    pub(super) fn same_destination(
        &self,
        provider: &str,
        first: &str,
        second: &str,
    ) -> Result<bool, SourceError> {
        let entry = self.entry(provider)?;
        Ok(first == second
            || entry.facts().repository_host.is_some() && first.eq_ignore_ascii_case(second))
    }

    /// Whether `provider` declares the optional publication capability.
    pub fn can_publish(&self, provider: &str) -> bool {
        self.descriptor(provider)
            .is_ok_and(|d| d.capabilities.contains(&Capability::Publish))
    }

    /// Creates one issue. The caller must already have persisted the attempt:
    /// this performs the remote write, and whatever it returns, the issue may
    /// exist. A returned issue is checked to be an open issue of this provider.
    pub fn publish(
        &self,
        provider: &str,
        raw: &ConfigValues,
        request: &PublishRequest,
    ) -> Result<ExternalIssue, SourceError> {
        self.publish_before(
            provider,
            raw,
            request,
            &uuid::Uuid::new_v4().to_string(),
            None,
        )
    }

    pub(super) fn publish_before(
        &self,
        provider: &str,
        raw: &ConfigValues,
        request: &PublishRequest,
        once: &str,
        deadline: Option<std::time::Instant>,
    ) -> Result<ExternalIssue, SourceError> {
        self.publish_fenced_before(
            provider,
            raw,
            request,
            once,
            super::publication::PublicationSend {
                deadline,
                fence: None,
            },
        )
    }

    pub(super) fn publish_fenced_before(
        &self,
        provider: &str,
        raw: &ConfigValues,
        request: &PublishRequest,
        once: &str,
        send: super::publication::PublicationSend,
    ) -> Result<ExternalIssue, SourceError> {
        self.require_publication(provider)?;
        let issue = self.ask(provider, raw, true, |source, by| {
            super::contract::check_publication_deadline(send.deadline)?;
            source.create(
                by,
                New {
                    request,
                    once,
                    until: send.deadline,
                    fence: send.fence.as_ref(),
                },
            )
        })?;
        verify_issue(provider, &issue)?;
        if issue.state.category != StateCategory::Open {
            return Err(SourceError::Protocol(
                "the created issue was not reported open".into(),
            ));
        }
        Ok(issue)
    }

    /// Reads the issue the person named for `destination`, checked to be an
    /// issue of this provider.
    pub fn locate(
        &self,
        provider: &str,
        raw: &ConfigValues,
        destination: &str,
        text: &str,
    ) -> Result<ExternalIssue, SourceError> {
        self.require_publication(provider)?;
        let issue = self
            .ask(provider, raw, true, |source, by| {
                source.get(
                    by,
                    Which::Named {
                        place: destination,
                        text,
                    },
                )
            })?
            .issue;
        verify_issue(provider, &issue)?;
        Ok(issue)
    }

    /// Looks for issues an uncertain publish may have created.
    pub fn find_published(
        &self,
        provider: &str,
        raw: &ConfigValues,
        search: &PublicationSearch,
    ) -> Result<PublicationCandidates, SourceError> {
        self.require_publication(provider)?;
        let found = self.ask(provider, raw, true, |source, by| source.recent(by, search))?;
        for issue in found.matches.iter().chain(&found.recent) {
            verify_issue(provider, issue)?;
        }
        Ok(found)
    }

    fn require_publication(&self, provider: &str) -> Result<(), SourceError> {
        // Plugin reads needed for recovery do not require a create tool. A
        // plugin send checks the live tool and the original dispatch fence.
        if self.plugin_source(provider).is_some() || self.can_publish(provider) {
            Ok(())
        } else {
            self.entry(provider)?;
            Err(SourceError::Unsupported("publishing"))
        }
    }

    pub(super) fn conversations(
        &self,
        provider: &str,
        raw: &ConfigValues,
        references: &[&ExternalRef],
        mut visit: impl FnMut(usize, Result<Conversation, SourceError>) -> ControlFlow<()>,
    ) -> Result<(), SourceError> {
        let is_plugin = self.plugin_source(provider).is_some();
        if references.is_empty()
            || (!is_plugin
                && !self
                    .descriptor(provider)?
                    .capabilities
                    .contains(&Capability::Comments))
        {
            return Ok(());
        }
        let facts = self.entry(provider)?.facts();
        self.ask(provider, raw, true, |source, by| {
            let mut reads = source.conversations(by, references);
            for index in 0..references.len() {
                self.check_refresh_canceled()?;
                let read = reads.next().unwrap_or_else(|| {
                    Err(SourceError::Protocol("a conversation is missing".into()))
                });
                if is_plugin && matches!(read, Err(SourceError::Unsupported("comments"))) {
                    break;
                }
                if visit(index, with_guidance(&facts, read).map(in_order)).is_break() {
                    break;
                }
            }
            Ok(())
        })
    }

    /// Reads an issue's conversation with repeated ids dropped, and the comments and
    /// the events each sorted chronologically (they are separate lists; interleaving
    /// them is the reader's job). `None` when the adapter does not declare
    /// [`Capability::Comments`].
    pub fn conversation(
        &self,
        provider: &str,
        raw: &ConfigValues,
        reference: &ExternalRef,
    ) -> Result<Option<Conversation>, SourceError> {
        let mut answer = None;
        self.conversations(provider, raw, &[reference], |_, read| {
            answer = Some(read);
            ControlFlow::Break(())
        })?;
        answer.transpose()
    }

    pub(super) fn connection_presentation(
        &self,
        provider: &str,
        site: &str,
        config: &ConfigValues,
        target_labels: std::collections::BTreeMap<String, String>,
    ) -> super::SourceConnectionPresentation {
        let link = match self.entry(provider) {
            Ok(_) if provider == super::github::PROVIDER => {
                return super::github::connection_presentation(site, config);
            }
            Ok(entry) => entry.facts().description.presentation.connection_link,
            Err(_) => None,
        };
        let (open_url, open_label) =
            link.map_or((None, None), |link| (Some(link.url), Some(link.label)));
        super::SourceConnectionPresentation {
            target_labels,
            open_url,
            open_label,
            target_plural: None,
        }
    }

    fn entry(&self, provider: &str) -> Result<&Registered, SourceError> {
        self.sources
            .iter()
            .find(|entry| entry.provider == provider)
            .ok_or_else(|| SourceError::UnknownProvider(provider.to_owned()))
    }

    pub(super) fn ask<T>(
        &self,
        provider: &str,
        raw: &ConfigValues,
        full: bool,
        question: impl FnOnce(&dyn TicketSource, Asking<'_>) -> Result<T, SourceError>,
    ) -> Result<T, SourceError> {
        self.check_refresh_canceled()?;
        let entry = self.entry(provider)?;
        let facts = entry.facts();
        let connection = self.checked_connection(entry, raw)?;
        let settings = if full {
            let normalized = with_guidance(&facts, connection.checked(raw))?;
            connection::split(&facts.description.descriptor.schema, &normalized).0
        } else {
            connection.draft_settings(raw)
        };
        // A bound engine may serve many previews. Scope GitHub credentials to
        // one workflow or, for unprepared calls, just this one question.
        let single_call = super::github::Workflow::default();
        let by = Asking {
            github: entry.github.as_deref().unwrap_or(&single_call),
            connection: &connection,
            settings: &settings,
            refresh: self.refresh.as_ref(),
            publication_preflight: self.publication_preflight.as_ref(),
        };
        with_guidance(&facts, question(entry.source.as_ref(), by))
    }
}

fn different_issue() -> SourceError {
    SourceError::Protocol("the source returned a different issue than requested".into())
}

fn verify_issue(provider: &str, issue: &ExternalIssue) -> Result<(), SourceError> {
    verify_identity(provider, &issue.reference.identity)?;
    if let Some(repository) = &issue.repository
        && crate::project_remote::normalize_project_remote(repository).as_ref() != Some(repository)
    {
        return Err(SourceError::Protocol(
            "an issue's repository must be a normalized host/owner/name".into(),
        ));
    }
    verify_issue_timestamps(issue, false)
}

pub(super) fn verify_issue_timestamps(
    issue: &ExternalIssue,
    creation_required: bool,
) -> Result<(), SourceError> {
    // Older in-process observations use an empty creation time for unknown
    // provenance. Contract 2 process results require both timestamps.
    let created_at =
        (creation_required || !issue.created_at.is_empty()).then_some(issue.created_at.as_str());
    for (field, time) in [
        ("created_at", created_at),
        ("updated_at", Some(issue.updated_at.as_str())),
    ] {
        if time.is_some_and(|time| chrono::DateTime::parse_from_rfc3339(time).is_err()) {
            return Err(SourceError::Protocol(format!(
                "an issue's {field} must be an RFC 3339 timestamp"
            )));
        }
    }
    Ok(())
}

/// Reject malformed identities before any source result can reach a Workspace write.
pub(super) fn verify_identity(
    provider: &str,
    identity: &ExternalIdentity,
) -> Result<(), SourceError> {
    if identity.provider != provider {
        return Err(SourceError::Protocol(
            "an issue named a different provider".into(),
        ));
    }
    if identity.id.trim().is_empty() {
        return Err(SourceError::Protocol(
            "an issue must have a stable ID".into(),
        ));
    }
    Ok(())
}

fn with_guidance<T>(facts: &Facts, result: Result<T, SourceError>) -> Result<T, SourceError> {
    result.map_err(|error| error.with_sign_in(|| facts.description.presentation.sign_in.clone()))
}

fn in_order(mut conversation: Conversation) -> Conversation {
    let mut comments = HashSet::new();
    conversation
        .comments
        .retain(|comment| comments.insert(comment.id.clone()));
    let mut events = HashSet::new();
    conversation
        .events
        .retain(|event| events.insert(event.id.clone()));
    conversation
        .comments
        .sort_by_cached_key(|comment| super::conversation::chronological_key(&comment.created_at));
    conversation
        .events
        .sort_by_cached_key(|event| super::conversation::chronological_key(&event.created_at));
    conversation
}
