//! The ticketd-owned engine that runs connectors.
//!
//! The engine validates configuration against each connector's schema, drives
//! paging, enforces bounds, and de-duplicates by external identity. It is the
//! only caller of [`Connector`] methods and holds no database handle: workflows
//! on [`crate::Workspace`] fetch through the engine first and then apply the
//! result in a short transaction.

use std::{collections::HashSet, ops::ControlFlow, sync::OnceLock};

use serde::{Deserialize, Serialize};

use super::{
    SourceDescription, SummaryPart,
    contract::{
        CONTRACT_VERSION, Capability, ConnectionCheck, ConnectionInfo, Connector,
        ConnectorDescriptor, Conversation, DerivedConfiguration, DiscoveryRequest,
        ExternalIdentity, ExternalIssue, ExternalRef, ExternalState, FetchedIssue, Publication,
        PublicationCandidates, PublicationSearch, PublishRequest, SkippedPartition, SourceError,
        StateCategory,
    },
    schema::{ChoiceOption, ConfigValues, FieldKind, OptionSource},
};

/// Issues requested per provider call.
const PAGE_SIZE: usize = 100;
/// A connector that keeps returning continuations is stopped after this many pages.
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
    /// directed by the connector.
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
    /// Parts of the discovery rules the connector skipped because they could not
    /// be read (a repository that is gone, for example).
    pub skipped: Vec<SkippedPartition>,
}

#[derive(Clone, Default)]
pub struct Engine {
    connectors: Vec<std::sync::Arc<dyn Connector>>,
    refresh: Option<super::RefreshControl>,
}

impl Engine {
    /// An engine using the credential associated with one local connection.
    pub fn for_connection(&self, provider: &str, id: &str, config: &ConfigValues) -> Self {
        self.for_connection_with_secret_refs(
            provider,
            id,
            config,
            &super::credentials::References::new(),
            None,
        )
    }

    pub(super) fn for_connection_with_secret_refs(
        &self,
        provider: &str,
        id: &str,
        config: &ConfigValues,
        references: &super::credentials::References,
        permitted_env: Option<&HashSet<String>>,
    ) -> Self {
        Self {
            refresh: self.refresh.clone(),
            connectors: self
                .connectors
                .iter()
                .map(|connector| {
                    if connector.descriptor().provider != provider {
                        return connector.clone();
                    }
                    let bound = connector
                        .for_connection_with_secret_refs(
                            id,
                            config,
                            references.clone(),
                            permitted_env.cloned(),
                        )
                        .map_or_else(|| connector.clone(), std::sync::Arc::from);
                    self.refresh
                        .as_ref()
                        .and_then(|control| bound.for_refresh(control))
                        .map_or(bound, std::sync::Arc::from)
                })
                .collect(),
        }
    }

    pub(super) fn with_workflow_credentials(
        &self,
        provider: &str,
        config: &ConfigValues,
    ) -> Result<Self, SourceError> {
        self.check_refresh_canceled()?;
        let connector = self.connector(provider)?;
        let prepared = with_guidance(connector, connector.with_workflow_credentials(config))?;
        let mut scoped = self.clone();
        if let Some(prepared) = prepared
            && let Some(bound) = scoped
                .connectors
                .iter_mut()
                .find(|candidate| candidate.descriptor().provider == provider)
        {
            *bound = prepared.into();
        }
        Ok(scoped)
    }

    /// Scopes progress and cancellation to this refresh and its connection calls.
    pub fn with_refresh_control(mut self, control: super::RefreshControl) -> Self {
        for connector in &mut self.connectors {
            if let Some(scoped) = connector.for_refresh(&control) {
                *connector = scoped.into();
            }
        }
        self.refresh = Some(control);
        self
    }

    pub(super) fn observe_connection(
        &self,
        progress: impl Fn(Option<super::RefreshProgress>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            connectors: self.connectors.clone(),
            refresh: Some(
                self.refresh
                    .clone()
                    .unwrap_or_default()
                    .observe_connection(progress),
            ),
        }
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
        Ok(self.connector(provider)?.effective_site())
    }

    /// An engine with no connectors.
    pub fn new() -> Self {
        Self::default()
    }

    /// An engine with every connector built into ticketd, using ambient
    /// credentials and the real network.
    pub fn builtin() -> Self {
        // The built-in connector speaks the current contract by construction (a
        // test registers it through `register` to prove it), so it is added directly
        // rather than through a check whose failure could only be ignored.
        Self {
            connectors: super::builtin_connectors(),
            refresh: None,
        }
    }

    /// Adds a connector, refusing one that speaks another contract version or
    /// reuses a provider id.
    pub fn register(&mut self, connector: Box<dyn Connector>) -> Result<(), SourceError> {
        let descriptor = connector.descriptor();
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
        if self.find(&descriptor.provider).is_some() {
            return Err(SourceError::Protocol(format!(
                "source '{}' is registered twice",
                descriptor.provider
            )));
        }
        if descriptor.capabilities.contains(&Capability::Publish)
            != connector.publication().is_some()
        {
            return Err(SourceError::Protocol(
                "the source must declare and implement publication together".into(),
            ));
        }
        self.connectors.push(connector.into());
        Ok(())
    }

    pub fn connectors(&self) -> Vec<ConnectorDescriptor> {
        self.connectors.iter().map(|c| c.descriptor()).collect()
    }

    pub fn descriptions(&self) -> Vec<SourceDescription> {
        self.connectors
            .iter()
            .map(|connector| describe(connector.as_ref()))
            .collect()
    }

    pub fn description(&self, provider: &str) -> Result<SourceDescription, SourceError> {
        self.connector(provider).map(describe)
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
        Ok(self.connector(provider)?.configuration_summary(config))
    }

    pub fn descriptor(&self, provider: &str) -> Result<ConnectorDescriptor, SourceError> {
        self.connector(provider).map(|c| c.descriptor())
    }

    /// Normalizes `raw` against the connector's schema.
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
        let connector = self.connector(provider)?;
        with_guidance(connector, connector.validate_draft(raw))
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
        let connector = self.connector(provider)?;
        // Connection setup is allowed before the discovery rules are complete.
        with_guidance(connector, connector.check_connection(raw))
    }

    /// Dynamic options for a selector, narrowed by what the person typed.
    pub fn options(
        &self,
        provider: &str,
        field: &str,
        query: &str,
        raw: &ConfigValues,
    ) -> Result<Vec<ChoiceOption>, SourceError> {
        let connector = self.connector(provider)?;
        let descriptor = connector.descriptor();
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
        let mut options = with_guidance(connector, connector.options(field, query.trim(), raw))?;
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
        let connector = self.connector(provider)?;
        let descriptor = connector.descriptor();
        if !descriptor.capabilities.contains(&Capability::Discover) {
            return Err(SourceError::Unsupported("discovery"));
        }
        let config = connector.configuration_for_request(raw)?;
        let mut seen_identities = HashSet::new();
        let mut seen_cursors = HashSet::new();
        let mut cursor: Option<String> = None;
        let mut seen = 0;
        let mut skipped = Vec::new();
        for _ in 0..MAX_PAGES {
            self.check_refresh_canceled()?;
            let page = with_guidance(
                connector,
                connector.discover(DiscoveryRequest {
                    config: &config,
                    cursor: cursor.as_deref(),
                    page_size: PAGE_SIZE,
                }),
            )?;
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
                        return Err(SourceError::Protocol("paging did not make progress".into()));
                    }
                    cursor = Some(next);
                }
            }
        }
        Err(SourceError::Protocol(
            "discovery returned too many pages".into(),
        ))
    }

    /// Reports what discovery would match, after confirming the connection.
    /// Nothing is imported or stored.
    pub fn preview(
        &self,
        provider: &str,
        raw: &ConfigValues,
    ) -> Result<DiscoveryPreview, SourceError> {
        let scoped = self.with_workflow_credentials(provider, raw)?;
        let config = scoped.validate_configuration(provider, raw)?;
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
        } = self.check(provider, config)?;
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
        let connector = self.connector(provider)?;
        if !connector
            .descriptor()
            .capabilities
            .contains(&Capability::Fetch)
        {
            return Err(SourceError::Unsupported("fetching"));
        }
        let config = connector.configuration_for_request(raw)?;
        let fetched = with_guidance(connector, connector.fetch_tracked(&config, reference))?;
        verify_issue(provider, &fetched.issue)?;
        if fetched.issue.reference.identity != reference.identity
            && fetched.transferred_from.as_ref() != Some(reference)
        {
            return Err(different_issue());
        }
        Ok(fetched)
    }

    pub(super) fn issue_site(&self, provider: &str) -> Result<Option<&str>, SourceError> {
        Ok(self.connector(provider)?.issue_site())
    }

    /// Maps a configured repository or publication destination to a Project remote, offline.
    pub fn repository_for_destination(
        &self,
        provider: &str,
        destination: &str,
    ) -> Result<Option<String>, SourceError> {
        Ok(self
            .connector(provider)?
            .repository_for_destination(destination))
    }

    /// Whether both spellings name the same destination under the provider's rules.
    pub(super) fn same_destination(
        &self,
        provider: &str,
        first: &str,
        second: &str,
    ) -> Result<bool, SourceError> {
        Ok(self.connector(provider)?.same_destination(first, second))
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
        self.publish_before(provider, raw, request, None)
    }

    pub(super) fn publish_before(
        &self,
        provider: &str,
        raw: &ConfigValues,
        request: &PublishRequest,
        deadline: Option<std::time::Instant>,
    ) -> Result<ExternalIssue, SourceError> {
        let connector = self.connector(provider)?;
        let publication = publication(connector)?;
        let config = connector.configuration_for_request(raw)?;
        let result = match deadline {
            Some(deadline) => publication.publish_before(&config, request, deadline),
            None => publication.publish(&config, request),
        };
        let issue = with_guidance(connector, result)?;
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
        let connector = self.connector(provider)?;
        let publication = publication(connector)?;
        let config = connector.configuration_for_request(raw)?;
        let issue = with_guidance(connector, publication.locate(&config, destination, text))?;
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
        let connector = self.connector(provider)?;
        let publication = publication(connector)?;
        let config = connector.configuration_for_request(raw)?;
        let found = with_guidance(connector, publication.find_published(&config, search))?;
        for issue in found.matches.iter().chain(&found.recent) {
            verify_issue(provider, issue)?;
        }
        Ok(found)
    }

    pub(super) fn empty_conversations(
        &self,
        provider: &str,
        references: &[&ExternalRef],
    ) -> Result<HashSet<ExternalIdentity>, SourceError> {
        const BATCH_SIZE: usize = 25;
        const MAX_WORKERS: usize = 4;
        let connector = self.connector(provider)?;
        if references.is_empty() {
            return Ok(HashSet::new());
        }
        if references.len() <= BATCH_SIZE {
            self.check_refresh_canceled()?;
            return Ok(connector
                .empty_conversations(references)
                .into_iter()
                .collect());
        }
        let chunks: Vec<&[&ExternalRef]> = references.chunks(BATCH_SIZE).collect();
        let workers = chunks.len().min(MAX_WORKERS);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let canceled = std::sync::atomic::AtomicBool::new(false);
        let results: Vec<std::sync::Mutex<Option<Vec<ExternalIdentity>>>> = (0..chunks.len())
            .map(|_| std::sync::Mutex::new(None))
            .collect();
        let run_worker = || {
            loop {
                if canceled.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                if self.check_refresh_canceled().is_err() {
                    canceled.store(true, std::sync::atomic::Ordering::Release);
                    break;
                }
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(chunk) = chunks.get(index) else {
                    break;
                };
                let found = connector.empty_conversations(chunk);
                if let Ok(mut slot) = results[index].lock() {
                    *slot = Some(found);
                }
            }
        };
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for _ in 1..workers {
                handles.push(scope.spawn(run_worker));
            }
            run_worker();
            for handle in handles {
                if handle.join().is_err() {
                    return Err(SourceError::Protocol(
                        "a conversation probe worker stopped".into(),
                    ));
                }
            }
            Ok(())
        })?;
        if canceled.load(std::sync::atomic::Ordering::Acquire) {
            self.check_refresh_canceled()?;
        }
        let mut empty = HashSet::new();
        for slot in results {
            if let Ok(Some(ids)) = slot.into_inner() {
                empty.extend(ids);
            }
        }
        Ok(empty)
    }

    /// Reads an issue's conversation with repeated ids dropped, and the comments and
    /// the events each sorted chronologically (they are separate lists; interleaving
    /// them is the reader's job). `None` when the connector does not declare
    /// [`Capability::Comments`].
    pub fn conversation(
        &self,
        provider: &str,
        raw: &ConfigValues,
        reference: &ExternalRef,
    ) -> Result<Option<Conversation>, SourceError> {
        let connector = self.connector(provider)?;
        if !connector
            .descriptor()
            .capabilities
            .contains(&Capability::Comments)
        {
            return Ok(None);
        }
        let config = connector.configuration_for_request(raw)?;
        let mut conversation =
            with_guidance(connector, connector.conversation(&config, reference))?;
        let mut comments = HashSet::new();
        conversation
            .comments
            .retain(|comment| comments.insert(comment.id.clone()));
        let mut events = HashSet::new();
        conversation
            .events
            .retain(|event| events.insert(event.id.clone()));
        conversation.comments.sort_by_cached_key(|comment| {
            super::conversation::chronological_key(&comment.created_at)
        });
        conversation
            .events
            .sort_by_cached_key(|event| super::conversation::chronological_key(&event.created_at));
        Ok(Some(conversation))
    }

    fn find(&self, provider: &str) -> Option<&dyn Connector> {
        self.connectors
            .iter()
            .find(|c| c.descriptor().provider == provider)
            .map(AsRef::as_ref)
    }

    pub(super) fn connector(&self, provider: &str) -> Result<&dyn Connector, SourceError> {
        self.find(provider)
            .ok_or_else(|| SourceError::UnknownProvider(provider.to_owned()))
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

fn describe(connector: &dyn Connector) -> SourceDescription {
    SourceDescription {
        descriptor: connector.descriptor(),
        presentation: connector.presentation(),
    }
}

fn with_guidance<T>(
    connector: &dyn Connector,
    result: Result<T, SourceError>,
) -> Result<T, SourceError> {
    result.map_err(|error| error.with_sign_in(|| connector.presentation().sign_in))
}

fn publication(connector: &dyn Connector) -> Result<&dyn Publication, SourceError> {
    connector
        .publication()
        .ok_or(SourceError::Unsupported("publishing"))
}
