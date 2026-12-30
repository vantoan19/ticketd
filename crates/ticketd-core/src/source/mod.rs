//! Ticket sources: the adapter contract, the engine that runs adapters,
//! and the persisted source configuration.
//!
//! Layering, outermost last:
//! - [`contract`]: provider-neutral types and the [`TicketSource`] trait.
//! - [`schema`]: configuration fields, selectors and validation.
//! - [`engine`]: runs adapters, pages, bounds and de-duplicates.
//! - [`github`]: the built-in adapter and its GitHub CLI transport.
//! - this module: `Workspace` workflows that persist configuration. They call
//!   the engine first and write in one short transaction afterwards, so no
//!   network I/O ever happens while the database is locked.

use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "publication_connections",
        "device-local publication connection binding",
        Unchanged,
    ),
    Table::omitted(
        "source_connection_id_reservations",
        "device-local connection IDs reserved to isolate credentials",
        Unchanged,
    ),
    Table::omitted(
        "source_connection_removals",
        "device-local tickets paused after removing a connection",
        Moves,
    ),
    Table::omitted(
        "source_connection_status",
        "device-local refresh scheduling and coverage",
        Moves,
    ),
    Table::omitted(
        "source_connection_tickets",
        "device-local discovery affinity",
        Moves,
    ),
    Table::omitted(
        "source_connections",
        "device-local settings and credential references",
        Moves,
    ),
    Table::omitted(
        "source_credential_env_reservations",
        "device-local reserved credential override names",
        Unchanged,
    ),
    Table::omitted(
        "source_presentations",
        "device-local copies of installed ticket source descriptions",
        Unchanged,
    ),
]);

mod configured_storage;
mod connection;
use configured_storage::{
    bind_ticket, clear_discovery_matches, configured_source, configured_sources,
    refresh_sources_configuration, selected_connection,
};
mod conformance;
mod connect_source;
mod contract;
pub(crate) mod conversation;
mod plugin_sign_in;
pub(crate) mod plugin_tickets;
#[cfg(test)]
mod plugin_tickets_tests;
pub use plugin_sign_in::PluginSignInChoice;
pub(crate) use plugin_sign_in::SharedSourceOrigin;
pub(crate) mod credentials;
mod engine;
mod extension;
pub(crate) mod freshness;
pub(crate) mod github;
pub(crate) mod github_integration;
mod presentation;
pub(crate) mod publication;
mod refresh_activity;
mod refresh_control;
mod repository_routes;
mod schedule;
mod schema;
mod takeover;
pub(crate) mod tracking;

fn builtin_sources() -> Vec<std::sync::Arc<dyn TicketSource>> {
    vec![std::sync::Arc::new(github::GithubSource::ambient())]
}

use std::{borrow::Cow, collections::BTreeMap};

use crate::keys::{Key, References};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(crate) use crate::keys::migrate_source_references as migrate_source_secret_references;
pub use conformance::{
    ClosureProbes, ConformanceCheck, ConformanceOptions, ConformanceOutcome, ConformanceReport,
};
pub use connect_source::{
    ConnectSourceAction, ConnectSourceMatchCount, ConnectSourceOutcome, ConnectSourcePreview,
    ProjectSourceCandidate,
};
pub use connection::{SourceConnection, SourceKey};
pub use contract::{
    Asking, CONTRACT_VERSION, Capability, ConnectionCheck, ConnectionInfo, Conversation,
    Conversations, DerivedConfiguration, DestinationRules, DestinationValidation, DiscoveryPage,
    ErrorClass, ExternalComment, ExternalEvent, ExternalEventKind, ExternalIdentity, ExternalIssue,
    ExternalRef, ExternalState, Facts, New, PublicationCandidates, PublicationSearch,
    PublishRequest, SkippedPartition, SourceDescriptor, SourceError, StateCategory, Surface,
    TicketSource, Which,
};
#[doc(hidden)]
pub use contract::{ExtensionLifecycleFailure, FetchedIssue};
pub use conversation::ConversationEntry;
pub use credentials::{CredentialEnvironment, CredentialOverrideNames};
pub use engine::{DiscoveryPreview, DiscoverySummary, Engine, PreviewIssue};
pub use extension::{
    AddError, ExtensionAction, ExtensionConsent, ExtensionRegistry, ExtensionState, FolderRefusal,
    PendingConsent, PendingExtensions, PreparedExtension, RegisteredExtension,
    check_extension_folder, contract_schema,
};
pub(crate) use extension::{RESERVED_IDS, inherited_env, valid_id};
pub use freshness::{SourceHealth, SourceStatus, SourceUnavailable};
pub(crate) use github::{
    issue_id_site as github_issue_id_site, issue_site_from_url as github_issue_site_from_url,
    legacy_issue_origin_matches, unverified_issue_id as unverified_github_issue_id,
};
pub(crate) use github_integration::migrate as migrate_github_integration;
pub use github_integration::{
    GITHUB_INTEGRATION, GithubHost, GithubIntegration, GithubMigrationNotice, GithubProjectSite,
    GithubReadiness, GithubReadinessSnapshot, GithubRepository, GithubRepositoryRule,
    GithubSavedRepositories, VerifiedGithubLogin, sign_in_github,
};
pub use presentation::{
    ConnectionLink, FieldPresentation, IssueName, PullRequestLink, SignInGuidance,
    SourceDescription, SourcePresentation, SummaryPart, TargetPresentation,
};
pub use publication::{
    ActionKind, AttemptState, CandidateReason, CommandPublication, ContentDifference, Eligibility,
    IneligibleReason, PublicationApprovalFailure, PublicationAttachmentLink, PublicationAttempt,
    PublicationCaller, PublicationCandidate, PublicationCommand, PublicationConfirmation,
    PublicationError, PublicationLocalData, PublicationPreview, PublicationReview,
    PublicationStart, PublishOptions, PublishOutcome, PublishedIssue, Resolution, ResolutionAction,
    ResolveOptions,
};
pub use refresh_activity::SourceRefreshActivity;
pub use refresh_control::{RefreshControl, RefreshProgress};
pub use repository_routes::{SourceRepositoryProject, SourceRepositoryRoute};
pub use schedule::{Clock, RefreshCoordinator, RefreshPolicy, Run, Skip, SystemClock};
pub use schema::{
    ChoiceOption, ConfigSchema, ConfigValues, FieldIssue, FieldKind, FieldPattern, OptionSource,
    SchemaField, ValueFormat,
};
pub(crate) use tracking::duplicate_target;
pub use tracking::{
    DuplicateTarget, ExternalSource, FailureScope, Origin, Ownership, RefreshFailure,
    RefreshOptions, RefreshReport, SourceAvailability, SourceCounts, SourceFailure, SourceFilter,
    TargetProblem,
};

use crate::{Error, Workspace};

const REPOSITORIES: &str = "repositories";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A source's validated configuration as saved in the workspace.
///
/// Saving a source records only how to discover issues. It does not import
/// tickets and holds no credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSource {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub config: ConfigValues,
    /// The account the connection was validated as when the configuration was saved.
    pub account: String,
    pub saved_at: String,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_fields: Vec<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_secret_fields: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Display data from the last verified connection configuration.
#[derive(Clone, Default, Serialize)]
pub struct SourceConnectionPresentation {
    pub target_labels: std::collections::BTreeMap<String, String>,
    pub open_url: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_label: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_plural: Option<String>,
}

/// Saved settings with the current names of credential overrides, never their values.
#[derive(Serialize)]
pub struct SourceConnectionDetails {
    #[serde(flatten)]
    pub saved: SavedSource,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub credential_overrides: std::collections::BTreeMap<String, CredentialOverrideNames>,
}

/// The result of saving: what was stored and the discovery preview it was
/// validated against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveOutcome {
    pub source: SavedSource,
    pub preview: DiscoveryPreview,
}

pub(crate) fn migrate(connection: &rusqlite::Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE source_configurations (provider TEXT PRIMARY KEY, configuration TEXT NOT NULL, account TEXT NOT NULL, contract_version INTEGER NOT NULL, saved_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));",
    )?;
    Ok(())
}

/// Step 23: external identity, ownership and synchronization state.
pub(crate) fn migrate_tracking(connection: &rusqlite::Connection) -> Result<(), Error> {
    tracking::migrate(connection)
}

/// Step 24: retrieved source comments and timeline events.
pub(crate) fn migrate_conversation(connection: &rusqlite::Connection) -> Result<(), Error> {
    conversation::migrate(connection)
}

pub(crate) use conversation::present as conversation_entries;

/// Step 25: failure streaks and per-source status.
pub(crate) fn migrate_freshness(connection: &rusqlite::Connection) -> Result<(), Error> {
    freshness::migrate(connection)
}

/// Format version 85: who opened each tracked issue at the source, and when.
pub(crate) fn migrate_issue_opening(connection: &rusqlite::Connection) -> Result<(), Error> {
    tracking::migrate_issue_opening(connection)
}

pub(crate) use tracking::provider_refresh::{migrate_github_issue_hosts, migrate_issue_repository};

pub(crate) fn migrate_github_issue_sites(connection: &Connection) -> Result<(), Error> {
    tracking::provider_refresh::migrate_github_issue_sites(connection)?;
    publication::migrate_destination_sites(connection)
}

/// Derive a repository from existing external identity without an adapter or network access.
pub(crate) fn repository_from_saved_issue(
    provider: &str,
    locator: &str,
    url: &str,
) -> Option<String> {
    match provider {
        github::PROVIDER => github::repository_from_issue_url(locator, url),
        _ => None,
    }
}

/// Older Drive records still carry bare numeric GitHub IDs; normalize those
/// before comparing them to identities in the upgraded Workspace.
pub(crate) fn scope_saved_issue_identity(
    provider: &str,
    id: &str,
    locator: &str,
    url: &str,
) -> Option<String> {
    if provider != github::PROVIDER {
        return None;
    }
    let site = github::issue_site_from_url(locator, url);
    github::scope_legacy_issue_id(id, site.as_deref())
        .or_else(|| github::scope_host_only_issue_id(id, site.as_deref()?))
        .filter(|scoped| scoped != id)
}

/// Format version 82: the parts of each source that have been read.
pub(crate) fn migrate_read_partitions(connection: &rusqlite::Connection) -> Result<(), Error> {
    freshness::migrate_read_partitions(connection)
}

/// Step 29: preserve the count belonging to the last accepted provider run.
pub(crate) fn migrate_run_counts(connection: &rusqlite::Connection) -> Result<(), Error> {
    freshness::migrate_run_counts(connection)
}

/// Step 26: publication attempts.
pub(crate) fn migrate_publication(connection: &rusqlite::Connection) -> Result<(), Error> {
    publication::migrate(connection)
}

pub(crate) fn migrate_publication_destination_host(
    connection: &rusqlite::Connection,
) -> Result<(), Error> {
    publication::migrate_destination_host(connection)
}

/// Format version 90: device-local presentation cached from registered sources.
pub(crate) fn migrate_presentations(connection: &rusqlite::Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS source_presentations (provider TEXT PRIMARY KEY, description TEXT NOT NULL);",
    )?;
    Ok(())
}

/// Format version 91: derived answers from source connection checks and the
/// part carried in each observed issue reference.
pub(crate) fn migrate_contract_data(connection: &Connection) -> Result<(), Error> {
    for (table, column, definition) in [
        ("source_configurations", "derived_configuration", "TEXT"),
        (
            "source_configurations",
            "revision",
            "TEXT NOT NULL DEFAULT ''",
        ),
        ("source_configurations", "derived_checked_at", "TEXT"),
        ("external_identities", "partition", "TEXT"),
        ("publication_attempts", "partition", "TEXT"),
    ] {
        if table == "source_configurations" && !crate::backup::table_exists(connection, table)? {
            continue;
        }
        crate::format::add_column_if_missing(connection, table, column, definition)?;
    }
    Ok(())
}

/// Device-local connection settings, affinity and connection-specific refresh state.
pub(crate) fn migrate_connections(connection: &Connection) -> Result<(), Error> {
    if crate::backup::table_exists(connection, "source_connections")? {
        return Ok(());
    }
    connection.execute_batch(
        "CREATE TABLE source_connections (
             id TEXT PRIMARY KEY, name TEXT NOT NULL, provider TEXT NOT NULL, site TEXT NOT NULL,
             configuration TEXT NOT NULL, account TEXT NOT NULL, account_key TEXT NOT NULL,
             contract_version INTEGER NOT NULL, saved_at TEXT NOT NULL, derived_configuration TEXT,
             revision TEXT NOT NULL, derived_checked_at TEXT,
             UNIQUE(provider, site, account_key)
         );
         CREATE TABLE source_connection_status (
             connection_id TEXT PRIMARY KEY REFERENCES source_connections(id) ON DELETE CASCADE,
             last_attempt_at TEXT, last_refreshed_at TEXT, error_code TEXT, error_message TEXT,
             failing_since TEXT, retry_after TEXT, partial_message TEXT, last_checked_tickets INTEGER,
             read_partitions TEXT
         );
         CREATE TABLE source_connection_tickets (
             ticket_id TEXT PRIMARY KEY REFERENCES external_identities(ticket_id) ON UPDATE CASCADE ON DELETE CASCADE,
             connection_id TEXT NOT NULL REFERENCES source_connections(id) ON DELETE CASCADE
         );
         CREATE INDEX source_connection_tickets_by_connection ON source_connection_tickets(connection_id);
         CREATE TABLE publication_connections (
             attempt_id TEXT PRIMARY KEY REFERENCES publication_attempts(id) ON DELETE CASCADE,
             connection_id TEXT NOT NULL REFERENCES source_connections(id) ON DELETE CASCADE
         );",
    )?;
    let mut old = connection.prepare(
        "SELECT provider FROM source_configurations ORDER BY provider <> 'github', provider",
    )?;
    let providers = old
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(old);
    for provider in providers {
        let id = next_connection_id(connection, &provider)?;
        let name = provider_display_name(connection, &provider)?;
        let site = if provider == "github" {
            let mut query = connection.prepare(
                "SELECT DISTINCT url FROM external_identities WHERE provider = ?1
                 UNION SELECT DISTINCT url FROM publication_attempts WHERE provider = ?1 AND url IS NOT NULL",
            )?;
            let urls = query
                .query_map([&provider], |row| row.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            github::legacy_site(&urls)
        } else {
            String::new()
        };
        connection.execute(
            "INSERT INTO source_connections
                (id, name, provider, site, configuration, account, account_key,
                 contract_version, saved_at, derived_configuration, revision, derived_checked_at)
             SELECT ?2, ?3, provider, ?4, configuration, account,
                 CASE WHEN provider = 'github' THEN lower(account) ELSE account END,
                 contract_version, saved_at, derived_configuration, revision, derived_checked_at
             FROM source_configurations WHERE provider = ?1",
            params![provider, id, name, site],
        )?;
        connection.execute(
            "INSERT INTO source_connection_status
             SELECT ?2, last_attempt_at, last_refreshed_at, error_code, error_message,
                    failing_since, retry_after, partial_message, last_checked_tickets, read_partitions
             FROM source_status WHERE provider = ?1",
            params![provider, id],
        )?;
        connection.execute(
            "INSERT INTO source_connection_tickets
             SELECT ticket_id, ?2 FROM external_identities WHERE provider = ?1",
            params![provider, id],
        )?;
        connection.execute(
            "INSERT INTO publication_connections (attempt_id, connection_id)
             SELECT a.id, ?2 FROM publication_attempts a
             JOIN source_configurations c ON c.provider = a.provider
             WHERE a.provider = ?1 AND a.status IN ('in_flight', 'unresolved')
               AND julianday(c.saved_at) <= julianday(a.started_at)",
            params![provider, id],
        )?;
    }
    connection.execute_batch("DROP TABLE source_configurations")?;
    for table in [
        "source_connections",
        "source_connection_status",
        "source_connection_tickets",
    ] {
        crate::change_token::track(connection, table)?;
    }
    Ok(())
}

/// Format 96: retain verified dates and keep retired environment names device-local.
pub(crate) fn migrate_recovery_safety(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE publication_connections ADD COLUMN tracker_started_at TEXT;
         CREATE TABLE source_connection_id_reservations (
             id TEXT PRIMARY KEY,
             env_id TEXT NOT NULL UNIQUE
         );
         CREATE TABLE source_credential_env_reservations (
             name TEXT PRIMARY KEY,
             connection_id TEXT NOT NULL REFERENCES source_connection_id_reservations(id)
         );
         CREATE INDEX source_credential_env_by_connection
             ON source_credential_env_reservations(connection_id);",
    )?;
    let mut statement =
        connection.prepare("SELECT id, provider FROM source_connections ORDER BY rowid")?;
    let sources = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, provider) in sources {
        let names = cached_description(connection, &provider)?
            .map(|description| credentials::env_keys(&description.descriptor.schema, &id))
            .unwrap_or_default();
        reserve_credential_environment(connection, &id, &names)?;
    }
    Ok(())
}

/// Format 94: device-local removal state and portable ticket presentation.
pub(crate) fn migrate_connection_lifecycle(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE external_identities ADD COLUMN provider_name TEXT;
         ALTER TABLE external_identities ADD COLUMN provider_icon_svg TEXT;
         CREATE TABLE source_connection_removals (
             ticket_id TEXT PRIMARY KEY REFERENCES external_identities(ticket_id)
                 ON UPDATE CASCADE ON DELETE CASCADE,
             removed_at TEXT NOT NULL
         );",
    )?;
    crate::change_token::track(connection, "source_connection_removals")?;
    let providers: Vec<String> = connection
        .prepare("SELECT DISTINCT provider FROM external_identities")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for provider in providers {
        if let Some(description) = cached_description(connection, &provider)? {
            connection.execute(
                "UPDATE external_identities SET provider_name = ?2, provider_icon_svg = ?3 WHERE provider = ?1",
                params![
                    provider,
                    ticket_provider_name(Some(&description.descriptor.name)),
                    ticket_provider_icon(description.presentation.icon_svg.as_deref()),
                ],
            )?;
        }
    }
    Ok(())
}

pub(super) const CONNECTION_REMOVED: &str = "connection_removed";

pub(crate) fn ticket_provider_name(name: Option<&str>) -> Option<&str> {
    name.filter(|name| !name.is_empty() && name.len() <= 400 && !name.chars().any(char::is_control))
}

pub(crate) fn ticket_provider_icon(icon: Option<&str>) -> Option<&str> {
    // The desktop displays this as an inert SVG image, with no inline markup.
    icon.filter(|icon| !icon.is_empty() && icon.len() <= 16_384)
}

pub(crate) fn store_ticket_presentation(
    connection: &Connection,
    ticket_id: &str,
    name: Option<&str>,
    icon: Option<&str>,
) -> Result<(), Error> {
    let name = ticket_provider_name(name);
    let icon = ticket_provider_icon(icon);
    connection
        .prepare_cached(
            "UPDATE external_identities SET provider_name = ?2, provider_icon_svg = ?3
             WHERE ticket_id = ?1 AND (provider_name IS NOT ?2 OR provider_icon_svg IS NOT ?3)",
        )?
        .execute(params![ticket_id, name, icon])?;
    Ok(())
}

fn connection_removed_at(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT removed_at FROM source_connection_removals WHERE ticket_id = ?1")?
        .query_row([ticket_id], |row| row.get(0))
        .optional()?)
}

/// Format version 92: preserve the last typed observation and source label
/// independently of the local ticket's status and workflow history.
pub(crate) fn migrate_state_categories(connection: &rusqlite::Connection) -> Result<(), Error> {
    let legacy: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('source_sync') WHERE name = 'external_state')",
        [],
        |row| row.get(0),
    )?;
    if !legacy {
        return Ok(());
    }
    connection.execute_batch(
        "ALTER TABLE source_sync ADD COLUMN state_category TEXT NOT NULL DEFAULT 'unknown'
             CHECK (state_category IN ('open', 'completed', 'not_planned', 'duplicate', 'unknown'));
         ALTER TABLE source_sync ADD COLUMN state_name TEXT;
         UPDATE source_sync SET state_category = CASE
             WHEN external_state = 'open' THEN 'open'
             WHEN closure_reason IN ('completed', 'not_planned', 'duplicate') THEN closure_reason
             ELSE 'unknown' END,
             state_name = CASE (SELECT provider FROM external_identities i WHERE i.ticket_id = source_sync.ticket_id)
                 WHEN 'github' THEN CASE external_state WHEN 'open' THEN 'Open' ELSE 'Closed' END
             END;
         ALTER TABLE source_sync DROP COLUMN closure_reason;
         ALTER TABLE source_sync DROP COLUMN external_state;",
    )?;
    let legacy: Vec<(String, String, String)> = connection
        .prepare("SELECT ticket_id, external_id, locator FROM external_identities WHERE provider = 'github' AND partition IS NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (ticket_id, external_id, locator) in legacy {
        if let Some(partition) =
            github::legacy_reference_partition("github", &external_id, &locator)
        {
            connection.execute(
                "UPDATE external_identities SET partition = ?2 WHERE ticket_id = ?1",
                rusqlite::params![ticket_id, partition],
            )?;
        }
    }
    conversation::migrate_state_categories(connection)
}

/// Older Workspace sync files carry the locator but no part. GitHub was the
/// only source that could create them and its locator names the repository.
pub(crate) fn legacy_reference_partition(
    provider: &str,
    id: &str,
    locator: &str,
) -> Option<String> {
    github::legacy_reference_partition(provider, id, locator)
}

/// Convert the state tuple saved before typed categories and display names.
pub(crate) fn legacy_state(provider: &str, state: &str, reason: Option<&str>) -> ExternalState {
    let category = if state == "open" {
        StateCategory::Open
    } else {
        StateCategory::from_closure(reason)
    };
    ExternalState {
        category,
        name: github::legacy_state_name(provider, state).map(str::to_owned),
    }
}

fn cache_description(
    connection: &Connection,
    provider: &str,
    description: &str,
) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO source_presentations (provider, description) VALUES (?1, ?2) ON CONFLICT(provider) DO UPDATE SET description = excluded.description",
        params![provider, description],
    )?;
    Ok(())
}

/// Describes a provider from the device-local cache, or its built-in
/// registration when the cache has never been filled.
pub(crate) fn cached_description(
    connection: &rusqlite::Connection,
    provider: &str,
) -> Result<Option<Cow<'static, SourceDescription>>, Error> {
    let raw: Option<String> = connection
        .prepare_cached("SELECT description FROM source_presentations WHERE provider = ?1")?
        .query_row([provider], |row| row.get(0))
        .optional()?;
    match raw {
        Some(raw) => Ok(Some(Cow::Owned(serde_json::from_str(&raw)?))),
        None => Ok(Engine::builtin_description(provider).map(Cow::Borrowed)),
    }
}

/// Source presentation for all providers represented in a Ticket page.
pub(crate) fn cached_descriptions<'a>(
    connection: &Connection,
    providers: impl Iterator<Item = &'a str>,
) -> Result<std::collections::HashMap<String, Cow<'static, SourceDescription>>, Error> {
    let providers: std::collections::HashSet<_> = providers.collect();
    if providers.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let mut statement = connection.prepare_cached(
        "SELECT provider, description FROM source_presentations
         WHERE provider IN (SELECT value FROM json_each(?1))",
    )?;
    let mut descriptions = std::collections::HashMap::new();
    for row in statement.query_map([serde_json::to_string(&providers)?], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })? {
        let (provider, description) = row?;
        descriptions.insert(provider, Cow::Owned(serde_json::from_str(&description)?));
    }
    for provider in providers {
        if !descriptions.contains_key(provider)
            && let Some(description) = Engine::builtin_description(provider)
        {
            descriptions.insert(provider.to_owned(), Cow::Borrowed(description));
        }
    }
    Ok(descriptions)
}

pub(crate) fn display_parts(
    description: Option<&SourceDescription>,
    provider: &str,
    locator: &str,
    display: &str,
) -> (String, String, String, String) {
    let Some(description) = description else {
        return (
            provider.to_owned(),
            String::new(),
            display.to_owned(),
            String::new(),
        );
    };
    let naming = &description.presentation.issue_name;
    let (place, number) = naming.parts(locator, display);
    let place_label = naming.place_label(&place);
    (
        description.descriptor.name.clone(),
        place,
        number,
        place_label,
    )
}

/// What a person calls a provider: its display name where it has one.
pub(crate) fn provider_display_name(
    connection: &rusqlite::Connection,
    provider: &str,
) -> Result<String, Error> {
    Ok(cached_description(connection, provider)?.map_or_else(
        || provider.to_owned(),
        |description| description.descriptor.name.clone(),
    ))
}

/// The effective "now" of a write: the caller's RFC 3339 time when given, else the
/// database clock. Every source workflow reads time through this one function.
pub(crate) fn clock(connection: &rusqlite::Connection, now: Option<&str>) -> Result<String, Error> {
    Ok(match now {
        Some(now) => now.to_owned(),
        None => connection
            .prepare_cached("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')")?
            .query_row([], |row| row.get(0))?,
    })
}

/// Step 27: conversation read failures kept apart from refresh failures, the
/// skipped-repository note of a source run, and the link and certainty of an
/// external duplicate target. Each column is added only when missing, so a
/// workspace reopened after its tables were rebuilt still migrates.
pub(crate) fn migrate_details(connection: &rusqlite::Connection) -> Result<(), Error> {
    for (table, column, definition) in [
        ("source_sync", "conversation_error_code", "TEXT"),
        ("source_sync", "conversation_error_message", "TEXT"),
        ("source_status", "partial_message", "TEXT"),
        ("external_duplicate_targets", "url", "TEXT"),
        (
            "external_duplicate_targets",
            "last_known",
            "INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        let present: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |row| row.get(0),
        )?;
        if !present {
            connection.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    Ok(())
}

pub(crate) use tracking::{availability_projections, guard_change, guard_duplicate, held_sql};

/// Fills the external side of a batch of tickets at `indices`.
pub(crate) fn populate_tracking_batch(
    connection: &rusqlite::Connection,
    tickets: &mut [crate::Ticket],
    indices: &[usize],
) -> Result<(), Error> {
    tracking::populate_batch(connection, tickets, indices)
}

/// Fills the open publication attempt for each ticket at `indices`, querying full
/// attempt details only for tickets that currently have an open attempt.
pub(crate) fn populate_publication_batch(
    connection: &rusqlite::Connection,
    tickets: &mut [crate::Ticket],
    indices: &[usize],
) -> Result<(), Error> {
    if indices.is_empty() {
        return Ok(());
    }
    if let &[index] = indices {
        let has_open: bool = connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM publication_attempts \
                 WHERE ticket_id = ?1 AND status IN ('in_flight', 'unresolved'))",
            )?
            .query_row([&tickets[index].id], |row| row.get(0))?;
        if has_open {
            publication::populate(connection, &mut tickets[index])?;
        } else {
            tickets[index].publication = None;
        }
        return Ok(());
    }
    let ids: Vec<&str> = indices
        .iter()
        .map(|&index| tickets[index].id.as_str())
        .collect();
    let open_ids: std::collections::HashSet<String> = connection
        .prepare_cached(
            "SELECT a.ticket_id FROM json_each(?1) ids \
             JOIN publication_attempts a ON a.ticket_id = ids.value \
             WHERE a.status IN ('in_flight', 'unresolved')",
        )?
        .query_map([serde_json::to_string(&ids)?], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for &index in indices {
        if open_ids.contains(&tickets[index].id) {
            publication::populate(connection, &mut tickets[index])?;
        } else {
            tickets[index].publication = None;
        }
    }
    Ok(())
}

impl Workspace {
    /// Reads the device-local settings for one connection.
    pub fn saved_source(&self, id: &str) -> Result<Option<SavedSource>, Error> {
        Ok(configured_source(&self.connection, id)?.map(|source| source.saved))
    }

    pub fn saved_sources(&self) -> Result<Vec<SavedSource>, Error> {
        Ok(configured_sources(&self.connection)?
            .into_iter()
            .map(|source| source.saved)
            .collect())
    }

    /// The connection revision changes even when only a credential is replaced.
    /// Approval must describe the same keys when it is confirmed.
    pub fn saved_sources_with_revisions(&self) -> Result<Vec<(SavedSource, String)>, Error> {
        Ok(configured_sources(&self.connection)?
            .into_iter()
            .map(|source| (source.saved, source.revision))
            .collect())
    }

    /// Uses the saved check result to label discovery targets without contacting the tracker.
    pub fn source_connections_with_presentation(
        &self,
        engine: &Engine,
    ) -> Result<Vec<(SavedSource, SourceConnectionPresentation, String)>, Error> {
        Ok(configured_sources(&self.connection)?
            .into_iter()
            .map(|source| {
                let target_labels = source.derived.publication.destination_labels;
                let presentation = engine.connection_presentation(
                    &source.saved.provider,
                    &source.site,
                    &source.saved.config,
                    target_labels,
                );
                (source.saved, presentation, source.revision)
            })
            .collect())
    }

    /// Display metadata for a saved connection whose provider is no longer installed.
    pub fn unavailable_source_description(
        &self,
        provider: &str,
    ) -> Result<SourceDescription, Error> {
        let mut description = cached_description(&self.connection, provider)?.map_or_else(
            || SourceDescription {
                descriptor: SourceDescriptor {
                    provider: provider.to_owned(),
                    name: provider.to_owned(),
                    contract_version: CONTRACT_VERSION,
                    capabilities: Vec::new(),
                    schema: ConfigSchema { fields: Vec::new() },
                },
                presentation: SourcePresentation::default(),
            },
            Cow::into_owned,
        );
        description.descriptor.capabilities.clear();
        Ok(description)
    }

    pub fn source_connection(&self, id: &str) -> Result<SavedSource, Error> {
        Ok(self.source_connection_with_revision(id)?.0)
    }

    /// Capture the revision together with the settings before asking for credentials.
    pub fn source_connection_with_revision(
        &self,
        id: &str,
    ) -> Result<(SavedSource, String), Error> {
        let source =
            configured_source(&self.connection, id)?.ok_or_else(|| unknown_connection(id))?;
        Ok((source.saved, source.revision))
    }

    /// Inspect the connection without starting an extension or resolving its credentials.
    pub fn source_connection_details(&self, id: &str) -> Result<SourceConnectionDetails, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let source =
                configured_source(connection, id)?.ok_or_else(|| unknown_connection(id))?;
            let environment = source.permitted_env;
            let env_id = credentials::env_id(id, environment.namespace.as_deref());
            let mut credential_overrides = std::collections::BTreeMap::new();
            if let Some(description) = cached_description(connection, &source.saved.provider)? {
                credential_overrides.extend(
                    credentials::override_names(&description.descriptor.schema, &env_id).filter(
                        |(_, names)| {
                            environment.names.contains(&names.variable)
                                && environment.names.contains(&names.command)
                        },
                    ),
                );
            }
            Ok(SourceConnectionDetails {
                saved: source.saved,
                credential_overrides,
            })
        })
    }

    /// Check the saved account and record a credential rejection as source health.
    pub fn test_source_connection(
        &mut self,
        engine: &Engine,
        id: &str,
    ) -> Result<ConnectionInfo, Error> {
        let saved =
            configured_source(&self.connection, id)?.ok_or_else(|| unknown_connection(id))?;
        self.test_saved_source(engine, &saved)
    }

    /// Check the account for a setup draft. A draft matching a saved
    /// connection also checks its account binding and records auth failures.
    /// Omit the connection ID to check a new connection.
    pub fn check_source_connection(
        &mut self,
        engine: &Engine,
        provider: &str,
        connection: Option<&str>,
        raw: &ConfigValues,
    ) -> Result<ConnectionInfo, Error> {
        let saved = connection
            .map(|id| configured_source(&self.connection, id))
            .transpose()?
            .flatten()
            .filter(|source| source.saved.provider == provider);
        if let Some(saved) = &saved
            && &saved.saved.config == raw
        {
            return self.test_saved_source(engine, saved);
        }
        let (scoped, _) = self.source_draft_engine(engine, provider, connection, raw)?;
        if provider == github::PROVIDER
            && let Some(saved) = &saved
        {
            saved.verify_effective_site(&scoped)?;
            let actual =
                scoped.check_connection(provider, &saved.account_check_configuration(raw))?;
            saved.verify_account(&actual)?;
            return Ok(actual);
        }
        Ok(scoped.check_connection(provider, raw)?)
    }

    fn test_saved_source(
        &mut self,
        engine: &Engine,
        saved: &ConfiguredSource,
    ) -> Result<ConnectionInfo, Error> {
        let started = clock(&self.connection, None)?;
        let key_revision = std::sync::Arc::new(std::sync::OnceLock::new());
        let scoped = engine.with_key_recheck(key_revision.clone());
        match saved.check(&scoped) {
            Ok((_, checked)) => {
                if saved.needs_account_upgrade(&checked.connection) {
                    crate::write_scope::run(&self.connection, |tx| {
                        record_verified_account(tx, saved, &checked.connection)
                    })?;
                }
                Ok(checked.connection)
            }
            Err(error) => {
                if error.class() == ErrorClass::Auth
                    && engine
                        .descriptor(&saved.saved.provider)?
                        .schema
                        .fields
                        .iter()
                        .any(|field| matches!(field.kind, FieldKind::Secret))
                {
                    let _approval = engine
                        .lock_extension_approval(&saved.saved.provider, Some(&saved.saved.id))?;
                    crate::write_scope::run(&self.connection, |transaction| {
                        transaction.execute(
                            "INSERT INTO source_connection_status (connection_id, last_attempt_at, error_code, error_message, failing_since)
                             SELECT id, ?2, ?3, ?4, ?2 FROM source_connections WHERE id = ?1 AND revision = ?5
                             ON CONFLICT(connection_id) DO UPDATE SET last_attempt_at = ?2, error_code = ?3, error_message = ?4,
                                failing_since = COALESCE(failing_since, ?2), partial_message = NULL
                             WHERE source_connection_status.last_attempt_at IS NULL OR source_connection_status.last_attempt_at <= ?2",
                            params![saved.saved.id, started, error.code(), error.to_string(), key_revision.get().unwrap_or(&saved.revision)],
                        )?;
                        Ok(())
                    })?;
                }
                Err(error.into())
            }
        }
    }

    // Bind the draft to its prospective or saved ID so credentials come from
    // the same place they will when it is saved.
    fn source_draft_engine(
        &self,
        engine: &Engine,
        provider: &str,
        id: Option<&str>,
        raw: &ConfigValues,
    ) -> Result<(Engine, Option<String>), Error> {
        let (id, references, environment, binding) =
            crate::read_scope::run(&self.connection, |connection| {
                let id = match id {
                    Some(id) => Cow::Borrowed(id),
                    None => Cow::Owned(next_connection_id(connection, provider)?),
                };
                let saved = configured_source(connection, &id)?;
                let namespace = saved
                    .as_ref()
                    .and_then(|source| source.permitted_env.namespace.clone());
                let names = check_credential_environment(
                    connection,
                    engine,
                    provider,
                    &id,
                    namespace.as_deref(),
                )?;
                let (references, binding) = if let Some(saved) = saved {
                    if saved.saved.provider != provider {
                        return Err(wrong_source_provider(&id, &saved.saved.provider));
                    }
                    if let (Some(plugin), Some(binding)) =
                        (engine.plugin_source(provider), &saved.credential_binding)
                    {
                        binding.verify_plugin(&plugin.plugin, &plugin.sign_in_target)?;
                    }
                    if credentials::check_draft_address(
                        &engine.descriptor(provider)?.schema,
                        engine.plugin_source_name(provider).is_some(),
                        &saved,
                        raw,
                    )? {
                        // No existing credential source is eligible for the new destination.
                        let environment = CredentialEnvironment {
                            namespace: Some(uuid::Uuid::new_v4().simple().to_string()),
                            names: Default::default(),
                        };
                        return Ok((id, Default::default(), environment, None));
                    }
                    (saved.credentials, saved.credential_binding)
                } else {
                    (References::new(), None)
                };
                Ok((
                    id,
                    references,
                    CredentialEnvironment { namespace, names },
                    binding,
                ))
            })?;
        let scoped = engine.for_connection_with_secret_refs(
            provider,
            &id,
            raw,
            &references,
            Some(&environment),
            binding.as_ref(),
        );
        Ok((scoped, environment.namespace))
    }

    /// Look up choices using the credentials and settings for a setup draft.
    /// Omit the connection ID to use the next available ID for this provider.
    pub fn source_options(
        &self,
        engine: &Engine,
        provider: &str,
        connection: Option<&str>,
        field: &str,
        query: &str,
        raw: &ConfigValues,
    ) -> Result<Vec<ChoiceOption>, Error> {
        let (scoped, _) = self.source_draft_engine(engine, provider, connection, raw)?;
        if let Some(id) = connection
            && let Some(saved) = configured_source(&self.connection, id)?
        {
            saved.verify_effective_site(&scoped)?;
        }
        Ok(scoped.options(provider, field, query, raw)?)
    }

    /// The ID an add operation will use unless another connection is added first.
    pub fn next_source_connection_id(&self, provider: &str) -> Result<String, Error> {
        next_connection_id(&self.connection, provider)
    }

    pub fn rename_source(&mut self, id: &str, name: &str) -> Result<SavedSource, Error> {
        let name = connection_name(name)?;
        let _writer = crate::keys::lock_writer(&self.connection)?;
        crate::write_scope::run(&self.connection, |transaction| {
            if transaction.execute(
                "UPDATE source_connections SET name = ?2 WHERE id = ?1",
                params![id, name],
            )? == 0
            {
                return Err(unknown_connection(id));
            }
            configured_source(transaction, id)?
                .map(|source| source.saved)
                .ok_or_else(|| unknown_connection(id))
        })
    }

    /// Removes one device-local connection and pauses its tickets until rediscovery.
    pub fn remove_source_connection(&mut self, id: &str) -> Result<(), Error> {
        // Owned plugin rows must go through the registry to stop live programs.
        if configured_source(&self.connection, id)?
            .and_then(|source| source.credential_binding)
            .is_some_and(|binding| binding.plugin_owner.is_some())
        {
            return Err(SourceError::Unavailable(
                "Disconnect this plugin connection through its source registry.".into(),
            )
            .into());
        }
        self.forget_source_connection(id)
    }

    /// Retire just this connection's programs before releasing its key references.
    pub fn remove_source_connection_with_registry(
        &mut self,
        registry: &ExtensionRegistry,
        id: &str,
    ) -> Result<(), Error> {
        if configured_source(&self.connection, id)?.is_none() {
            return Err(unknown_connection(id));
        }
        let _retirement = registry
            .plugins()
            .retire_ticket_programs(id)
            .map_err(|error| {
                SourceError::shutdown_unconfirmed(
                    ExtensionLifecycleFailure::ShutdownUnconfirmed,
                    "Could not confirm the ticket source program stopped",
                    std::sync::Arc::new(error),
                )
            })?;
        self.forget_source_connection(id)
    }

    fn forget_source_connection(&self, id: &str) -> Result<(), Error> {
        self.keys.forget(&self.connection, id, |transaction| {
            if configured_source(transaction, id)?.is_none() {
                return Err(unknown_connection(id));
            }
            remove_connections(transaction, &[id])
        })
    }

    /// Previews discovery against the workspace's stable external identities.
    /// Retained identities and trashed tickets are already here as well.
    /// Omit the connection ID to preview a new connection.
    pub fn preview_source(
        &self,
        engine: &Engine,
        provider: &str,
        connection: Option<&str>,
        raw: &ConfigValues,
    ) -> Result<DiscoveryPreview, Error> {
        let (scoped, _) = self.source_draft_engine(engine, provider, connection, raw)?;
        let saved = if provider == github::PROVIDER {
            connection
                .map(|id| configured_source(&self.connection, id))
                .transpose()?
                .flatten()
                .filter(|source| source.saved.provider == provider)
        } else {
            None
        };
        if let Some(saved) = &saved {
            saved.verify_effective_site(&scoped)?;
        }
        let scoped = scoped.with_workflow_credentials(provider, raw)?;
        let config = scoped.normalize_draft(provider, raw)?;
        let check_config = saved.as_ref().map_or(Cow::Borrowed(&config), |source| {
            source.account_check_configuration(&config)
        });
        let (preview, _, verified) =
            self.preview_source_with_config(&scoped, provider, &check_config)?;
        if let Some(saved) = &saved {
            saved.verify_account(&verified)?;
        }
        Ok(preview)
    }

    fn preview_source_with_config(
        &self,
        engine: &Engine,
        provider: &str,
        config: &ConfigValues,
    ) -> Result<(DiscoveryPreview, DerivedConfiguration, ConnectionInfo), Error> {
        let mut statement = self.connection.prepare("SELECT i.external_id, t.reference FROM external_identities i JOIN tickets t ON t.id = i.ticket_id WHERE i.provider = ?1")?;
        let known = statement
            .query_map([provider], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<std::collections::HashMap<_, _>, _>>()?;
        Ok(engine.preview_with(provider, config, |identity| {
            known.get(&identity.id).cloned()
        })?)
    }

    /// Validates and saves a new connection, without importing its issues.
    pub fn add_source_connection(
        &mut self,
        engine: &Engine,
        provider: &str,
        expected_id: Option<&str>,
        name: Option<&str>,
        raw: &ConfigValues,
    ) -> Result<SaveOutcome, Error> {
        let id = self.next_source_connection_id(provider)?;
        if expected_id.is_some_and(|expected| expected != id) {
            return Err(connection_id_changed());
        }
        let default_name = engine.descriptor(provider)?.name;
        let name = connection_name(name.unwrap_or(&default_name))?;
        self.write_source(engine, &id, Some((provider, name)), None, None, raw)
    }

    pub fn update_source_connection(
        &mut self,
        engine: &Engine,
        id: &str,
        raw: &ConfigValues,
    ) -> Result<SaveOutcome, Error> {
        let previous = configured_source(&self.connection, id)?;
        self.write_source(engine, id, None, previous.as_ref(), None, raw)
    }

    /// Updates an existing connection only when it belongs to `provider`.
    pub fn update_source_connection_for_provider(
        &mut self,
        engine: &Engine,
        provider: &str,
        id: &str,
        raw: &ConfigValues,
    ) -> Result<SaveOutcome, Error> {
        let previous =
            configured_source(&self.connection, id)?.ok_or_else(|| unknown_connection(id))?;
        if previous.saved.provider != provider {
            return Err(wrong_source_provider(id, &previous.saved.provider));
        }
        self.write_source(engine, id, None, Some(&previous), Some(provider), raw)
    }

    /// Build an edit from the saved settings and reject it if the connection
    /// changes before the edit can be saved.
    pub fn edit_source_connection(
        &mut self,
        engine: &Engine,
        id: &str,
        edit: impl FnOnce(&SavedSource) -> Result<ConfigValues, SourceError>,
    ) -> Result<SaveOutcome, Error> {
        let previous =
            configured_source(&self.connection, id)?.ok_or_else(|| unknown_connection(id))?;
        let values = edit(&previous.saved)?;
        self.write_source(engine, id, None, Some(&previous), None, &values)
    }

    /// Re-enter only credentials and keep discovery rules and account binding.
    pub fn update_source_credentials(
        &mut self,
        engine: &Engine,
        id: &str,
        secrets: &ConfigValues,
    ) -> Result<SavedSource, Error> {
        self.replace_source_credentials(engine, id, secrets, None)
    }

    /// A form may outlive its connection settings. Reject a changed provider
    /// or revision before resolving credentials or contacting the tracker.
    pub fn update_source_credentials_for_revision(
        &mut self,
        engine: &Engine,
        provider: &str,
        id: &str,
        revision: &str,
        secrets: &ConfigValues,
    ) -> Result<SavedSource, Error> {
        self.replace_source_credentials(engine, id, secrets, Some((provider, revision)))
    }

    fn replace_source_credentials(
        &mut self,
        engine: &Engine,
        id: &str,
        secrets: &ConfigValues,
        expected: Option<(&str, &str)>,
    ) -> Result<SavedSource, Error> {
        let previous =
            configured_source(&self.connection, id)?.ok_or_else(|| unknown_connection(id))?;
        if let Some((provider, revision)) = expected
            && (provider != previous.saved.provider || revision != previous.revision)
        {
            return Err(stale_source());
        }
        let provider = &previous.saved.provider;
        let description = engine.description(provider)?;
        let schema = &description.descriptor.schema;
        for key in secrets.keys() {
            if !schema
                .field(key)
                .is_some_and(|field| matches!(field.kind, FieldKind::Secret))
            {
                return Err(
                    SourceError::InvalidConfiguration(vec![FieldIssue::for_field(
                        key,
                        "is not a credential setting",
                    )])
                    .into(),
                );
            }
        }
        let mut raw = previous.saved.config.clone();
        raw.extend(secrets.clone());
        let (scoped, _) = self.source_draft_engine(engine, provider, Some(id), &raw)?;
        previous.verify_effective_site(&scoped)?;
        let scoped = scoped.with_workflow_credentials(provider, &raw)?;
        let normalized = scoped.normalize_draft(provider, &raw)?;
        let verified = scoped
            .account(
                provider,
                &previous.account_check_configuration(&normalized),
                true,
            )?
            .connection;
        previous.verify_account(&verified)?;
        let env_id = credentials::env_id(id, previous.permitted_env.namespace.as_deref());
        let (_, keys) = split_saved_keys(schema, normalized);
        let description = serde_json::to_string(&description)?;
        let approval = engine.lock_extension_approval(provider, Some(id))?;
        let outcome = self.keys.save(
            &self.connection,
            id,
            keys,
            |field, error| credentials::keychain_error(error, &env_id, field).into(),
            |transaction| {
                let current =
                    configured_source(transaction, id)?.ok_or_else(|| unknown_connection(id))?;
                if previous.revision != current.revision {
                    return Err(stale_source());
                }
                let names = check_credential_environment(
                    transaction,
                    engine,
                    provider,
                    id,
                    current.permitted_env.namespace.as_deref(),
                )?;
                reserve_credential_environment(transaction, id, &names)?;
                cache_description(transaction, provider, &description)?;
                record_verified_account(transaction, &current, &verified)?;
                crate::dispatch::before_authority_change(transaction)?;
                transaction.execute(
                    "UPDATE source_connections SET revision = ?2 WHERE id = ?1",
                    params![id, uuid::Uuid::new_v4().to_string()],
                )?;
                clear_source_auth_error(transaction, id)?;
                Ok(())
            },
        );
        drop(approval);
        let _writer = outcome?;
        self.source_connection(id)
    }

    /// Saves the existing connection, or creates the first one for this provider.
    /// Refuses when `id` already belongs to a different provider.
    pub fn save_source(
        &mut self,
        engine: &Engine,
        id: &str,
        raw: &ConfigValues,
    ) -> Result<SaveOutcome, Error> {
        if self.saved_source(id)?.is_some() {
            self.update_source_connection_for_provider(engine, id, id, raw)
        } else {
            self.add_source_connection(engine, id, None, None, raw)
        }
    }

    fn write_source(
        &mut self,
        engine: &Engine,
        id: &str,
        add: Option<(&str, &str)>,
        previous: Option<&ConfiguredSource>,
        expected_provider: Option<&str>,
        raw: &ConfigValues,
    ) -> Result<SaveOutcome, Error> {
        let provider = match add {
            Some((provider, _)) => provider,
            None => {
                &previous
                    .ok_or_else(|| unknown_connection(id))?
                    .saved
                    .provider
            }
        };
        let prepared = self.prepare_source_write(engine, provider, id, previous, raw)?;
        self.persist_source(add.map(|(_, name)| name), expected_provider, prepared)
    }

    fn prepare_source_write<'a>(
        &self,
        engine: &'a Engine,
        provider: &'a str,
        id: &'a str,
        previous: Option<&'a ConfiguredSource>,
        raw: &ConfigValues,
    ) -> Result<PreparedSource<'a>, Error> {
        self.prepare_source_write_with_sign_in(engine, provider, id, previous, raw, None)
    }

    fn prepare_source_write_with_sign_in<'a>(
        &self,
        engine: &'a Engine,
        provider: &'a str,
        id: &'a str,
        previous: Option<&'a ConfiguredSource>,
        raw: &ConfigValues,
        shared: Option<crate::connector_setup::SharedProgramOrigin>,
    ) -> Result<PreparedSource<'a>, Error> {
        let (scoped, namespace) = if let Some(origin) = &shared {
            (
                self.bind_plugin_sign_in(engine, provider, id, raw, origin)?,
                None,
            )
        } else {
            self.source_draft_engine(engine, provider, Some(id), raw)?
        };
        if let Some(previous) = previous {
            previous.verify_effective_site(&scoped)?;
        }
        let scoped = scoped.with_workflow_credentials(provider, raw)?;
        let config = scoped.normalize_draft(provider, raw)?;
        let check_config = previous.map_or(Cow::Borrowed(&config), |source| {
            source.account_check_configuration(&config)
        });
        let (preview, derived, verified) =
            self.preview_source_with_config(&scoped, provider, &check_config)?;
        if let Some(origin) = &shared {
            origin.verify_account(&verified)?;
        }
        let borrowed_inventory = scoped.borrowed_program_tools(provider);
        let (config, keys) = split_saved_keys(&scoped.descriptor(provider)?.schema, config);
        let description = serde_json::to_string(&engine.description(provider)?)?;
        Ok(PreparedSource {
            engine,
            provider,
            id,
            previous,
            config,
            namespace,
            keys,
            description,
            preview,
            derived,
            verified,
            shared,
            borrowed_inventory,
        })
    }

    fn persist_source(
        &self,
        new_name: Option<&str>,
        expected_provider: Option<&str>,
        prepared: PreparedSource<'_>,
    ) -> Result<SaveOutcome, Error> {
        let PreparedSource {
            engine,
            provider,
            id,
            previous,
            config,
            namespace,
            keys,
            description,
            preview,
            derived,
            verified,
            shared,
            borrowed_inventory,
        } = prepared;
        let account_key = verified.account_key();
        // A completed discovery still needs approval at the Workspace commit.
        let approval = engine.lock_extension_approval(provider, Some(id))?;
        let env_id = credentials::env_id(id, namespace.as_deref());
        let outcome = self.keys.save(
            &self.connection,
            id,
            keys,
            |field, error| credentials::keychain_error(error, &env_id, field).into(),
            |transaction| {
            let names = check_credential_environment(
                transaction,
                engine,
                provider,
                id,
                namespace.as_deref(),
            )?;
            if let Some(name) = new_name {
                if next_connection_id(transaction, provider)? != id {
                    return Err(connection_id_changed());
                }
                let duplicate: bool = transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM source_connections
                     WHERE provider = ?1 AND site = ?2
                       AND (account_key = ?3 OR (?1 = 'github' AND account_key = lower(?4))))",
                    params![provider, verified.site, account_key, verified.account],
                    |row| row.get(0),
                )?;
                if duplicate {
                    return Err(SourceError::InvalidConfiguration(vec![FieldIssue::for_form(
                        format!("{} is already connected to this site", verified.account),
                    )])
                    .into());
                }
                transaction.execute(
                    "INSERT INTO source_connections
                        (id, name, provider, site, configuration, account, account_key, contract_version, saved_at, derived_configuration, revision)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, strftime('%Y-%m-%dT%H:%M:%fZ','now'), ?9, ?10)",
                    params![id, name, provider, verified.site, serde_json::to_string(&config)?, verified.account,
                        account_key, CONTRACT_VERSION, derived_with_plugin(&derived, engine.plugin_source(provider))?, uuid::Uuid::new_v4().to_string()],
                )?;
            } else {
                let current =
                    configured_source(transaction, id)?.ok_or_else(|| unknown_connection(id))?;
                if let Some(expected_provider) = expected_provider
                    && current.saved.provider != expected_provider
                {
                    return Err(wrong_source_provider(id, &current.saved.provider));
                }
                if previous.is_none_or(|previous| previous.revision != current.revision) {
                    return Err(stale_source());
                }
                update_saved_configuration(
                    transaction,
                    &current,
                    &config,
                    &derived,
                    &verified,
                    namespace.as_deref(),
                )?;
            }
            if let Some(origin) = &shared {
                origin.recheck(transaction)?;
                crate::keys::Keys::link_source_references(transaction, id, origin.references())?;
            }
            reserve_credential_environment(transaction, id, &names)?;
            cache_description(transaction, provider, &description)?;
            clear_source_auth_error(transaction, id)?;
            Ok(())
        });
        drop(approval);
        let writer = outcome?;
        let source = self.source_connection(id)?;
        drop(writer);
        if let (Some(plugin), Some(inventory)) =
            (engine.plugin_source(provider), borrowed_inventory)
        {
            plugin.remember_saved_inventory(&source, &inventory);
        }
        Ok(SaveOutcome { source, preview })
    }
}

struct PreparedSource<'a> {
    engine: &'a Engine,
    provider: &'a str,
    id: &'a str,
    previous: Option<&'a ConfiguredSource>,
    config: ConfigValues,
    namespace: Option<String>,
    keys: BTreeMap<String, Key>,
    description: String,
    preview: DiscoveryPreview,
    derived: DerivedConfiguration,
    verified: ConnectionInfo,
    shared: Option<crate::connector_setup::SharedProgramOrigin>,
    borrowed_inventory: Option<Vec<rmcp::model::Tool>>,
}

fn update_saved_configuration(
    transaction: &Connection,
    current: &ConfiguredSource,
    config: &ConfigValues,
    derived: &DerivedConfiguration,
    verified: &ConnectionInfo,
    namespace: Option<&str>,
) -> Result<(), Error> {
    crate::dispatch::before_authority_change(transaction)?;
    current.verify_account(verified)?;
    record_verified_account(transaction, current, verified)?;
    if &current.saved.config != config || !same_discovery(&current.derived, derived) {
        clear_discovery_matches(transaction, current)?;
    }
    transaction.execute(
        "UPDATE source_connections SET configuration = ?2, account = ?3, contract_version = ?4,
             saved_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'),
             derived_configuration = json_set(?5, '$.ticketd_plugin_owner',
                 json_extract(derived_configuration, '$.ticketd_plugin_owner'),
                 '$.ticketd_plugin_server',
                 json_extract(derived_configuration, '$.ticketd_plugin_server')),
             revision = ?6, derived_checked_at = NULL, credential_namespace = ?7 WHERE id = ?1",
        params![
            current.saved.id,
            serde_json::to_string(config)?,
            verified.account,
            CONTRACT_VERSION,
            serde_json::to_string(derived)?,
            uuid::Uuid::new_v4().to_string(),
            namespace,
        ],
    )?;
    Ok(())
}

fn check_credential_environment(
    connection: &Connection,
    engine: &Engine,
    provider: &str,
    id: &str,
    namespace: Option<&str>,
) -> Result<std::collections::HashSet<String>, Error> {
    let names = credentials::env_keys(
        &engine.descriptor(provider)?.schema,
        &credentials::env_id(id, namespace),
    );
    let owner: Option<String> = connection
        .query_row(
            "SELECT provider FROM source_connections WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    if owner.as_ref().is_some_and(|owner| owner != provider) {
        return Err(unknown_connection(id));
    }
    let collision: bool = connection.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM source_connection_id_reservations
             WHERE env_id = ?1 AND (id <> ?2 OR ?3)
         )",
        params![credentials::env_part(id), id, owner.is_none()],
        |row| row.get(0),
    )?;
    if collision {
        return Err(credential_environment_collision());
    }
    let mut lookup = connection.prepare_cached(
        "SELECT EXISTS(
             SELECT 1 FROM source_credential_env_reservations WHERE name = ?1 AND connection_id <> ?2
         )",
    )?;
    for name in &names {
        if lookup.query_row(params![name, id], |row| row.get::<_, bool>(0))? {
            return Err(credential_environment_collision());
        }
    }
    Ok(names)
}

fn credential_environment_collision() -> Error {
    SourceError::InvalidConfiguration(vec![FieldIssue::for_form(
        "this connection shares a credential environment variable with another or retired connection",
    )])
    .into()
}

fn reserve_credential_environment(
    connection: &Connection,
    id: &str,
    names: &std::collections::HashSet<String>,
) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO source_connection_id_reservations (id, env_id) VALUES (?1, ?2)
         ON CONFLICT(id) DO NOTHING",
        params![id, credentials::env_part(id)],
    )?;
    let mut insert = connection.prepare_cached(
        "INSERT INTO source_credential_env_reservations (name, connection_id) VALUES (?1, ?2)
         ON CONFLICT(name) DO NOTHING",
    )?;
    for name in names {
        // Existing conflicts can only come from older formats built before names
        // were reserved. The first recorded owner keeps the override.
        insert.execute(params![name, id])?;
    }
    Ok(())
}

fn split_saved_keys(
    schema: &ConfigSchema,
    mut config: ConfigValues,
) -> (ConfigValues, BTreeMap<String, Key>) {
    let mut keys = BTreeMap::new();
    for field in &schema.fields {
        if matches!(field.kind, FieldKind::Secret)
            && let Some(serde_json::Value::String(secret)) = config.remove(&field.key)
        {
            keys.insert(field.key.clone(), Key::new(secret));
        }
    }
    (config, keys)
}

fn clear_source_auth_error(connection: &Connection, id: &str) -> Result<(), Error> {
    connection.execute(
        "UPDATE source_connection_status
         SET error_code = NULL, error_message = NULL, failing_since = NULL
         WHERE connection_id = ?1 AND error_code IN ('unauthenticated', 'forbidden')",
        [id],
    )?;
    Ok(())
}

fn stale_source() -> Error {
    SourceError::InvalidConfiguration(vec![FieldIssue::for_form(
        "this connection changed while it was being checked; load it again",
    )])
    .into()
}

fn wrong_source_provider(id: &str, actual: &str) -> Error {
    SourceError::InvalidConfiguration(vec![FieldIssue::for_form(format!(
        "Connection '{id}' belongs to a different source provider ('{actual}')"
    ))])
    .into()
}

fn connection_name(name: &str) -> Result<&str, Error> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(
            SourceError::InvalidConfiguration(vec![FieldIssue::for_field(
                "name",
                "must be one line of 1 to 100 characters",
            )])
            .into(),
        );
    }
    Ok(name)
}

fn unknown_connection(id: &str) -> Error {
    SourceError::InvalidConfiguration(vec![FieldIssue::for_field(
        "connection",
        format!("no saved source connection named {id}"),
    )])
    .into()
}

fn connection_id_changed() -> Error {
    SourceError::InvalidConfiguration(vec![FieldIssue::for_form(
        "another connection was added while this one was being set up; start again",
    )])
    .into()
}

fn next_connection_id(connection: &Connection, provider: &str) -> Result<String, Error> {
    let slug: String = provider
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let prefix = if slug.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
        slug
    } else {
        format!("source-{slug}").trim_end_matches('-').to_owned()
    };
    let sql = if crate::backup::table_exists(connection, "source_connection_id_reservations")? {
        "SELECT id FROM source_connection_id_reservations UNION SELECT id FROM source_connections"
    } else {
        "SELECT id FROM source_connections"
    };
    let mut statement = connection.prepare_cached(sql)?;
    let used = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<std::collections::HashSet<_>, _>>()?;
    for number in 1.. {
        let id = if number == 1 {
            prefix.clone()
        } else {
            format!("{prefix}-{number}")
        };
        if !used.contains(&id)
            && !matches!(
                id.as_str(),
                "add"
                    | "list"
                    | "show"
                    | "test"
                    | "options"
                    | "preview"
                    | "save"
                    | "edit"
                    | "rename"
                    | "remove"
                    | "status"
                    | "refresh"
                    | "sign-in"
                    | "take-ownership"
                    | "reconcile-github"
                    | "publish"
                    | "resolve"
                    | "extension"
                    | "conformance"
                    | "help"
            )
        {
            return Ok(id);
        }
    }
    Err(Error::NotFound("an unused source connection ID".into()))
}

fn connection_tickets(db: &rusqlite::Connection, ids: &[&str]) -> Result<Vec<String>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sources = configured_sources(db)?;
    let router = configured_storage::SourceRouter::new(&sources);
    Ok(configured_storage::tracked(db, None)?
        .into_iter()
        .filter(|ticket| {
            router
                .connection(ticket)
                .is_some_and(|source| ids.contains(&source.saved.id.as_str()))
        })
        .map(|ticket| ticket.ticket_id)
        .collect())
}

fn remove_connections(db: &rusqlite::Connection, ids: &[&str]) -> Result<(), Error> {
    let now = clock(db, None)?;
    for ticket in connection_tickets(db, ids)? {
        db.execute(
            "INSERT INTO source_connection_removals (ticket_id, removed_at) VALUES (?1, ?2)",
            params![ticket, now],
        )?;
        db.execute(
            "UPDATE source_sync SET discovery_matches = NULL WHERE ticket_id = ?1",
            [&ticket],
        )?;
    }
    if !ids.is_empty() {
        crate::dispatch::before_authority_change(db)?;
    }
    // Publication attempts survive along with the imported tickets.
    for id in ids {
        db.execute("DELETE FROM source_connections WHERE id = ?1", [id])?;
    }
    Ok(())
}

// The owner is local Workspace metadata, never supplied by a source program.
fn derived_with_plugin(
    derived: &DerivedConfiguration,
    plugin: Option<&plugin_tickets::PluginSource>,
) -> Result<String, serde_json::Error> {
    #[derive(serde::Serialize)]
    struct SavedDerived<'a> {
        #[serde(flatten)]
        derived: &'a DerivedConfiguration,
        #[serde(skip_serializing_if = "Option::is_none")]
        ticketd_plugin_owner: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ticketd_plugin_server: Option<&'a str>,
    }
    serde_json::to_string(&SavedDerived {
        derived,
        ticketd_plugin_owner: plugin.map(|plugin| plugin.plugin.as_str()),
        ticketd_plugin_server: plugin.map(|plugin| plugin.sign_in_target.as_str()),
    })
}

pub(crate) fn has_foreign_plugin_sources(
    db: &rusqlite::Connection,
    plugin: &str,
    provider: &str,
) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM source_connections WHERE provider = ?1
         AND json_extract(derived_configuration, '$.ticketd_plugin_owner') IS NOT ?2)",
        params![provider, plugin],
        |row| row.get(0),
    )?)
}

fn plugin_source_ids(
    db: &rusqlite::Connection,
    plugin: &str,
    providers: &[String],
) -> Result<Vec<String>, Error> {
    // Older rows may have been created by another source that used the same ID.
    // Preserve such rows unless this Workspace explicitly recorded ownership.
    let mut statement = db.prepare(
        "SELECT id FROM source_connections WHERE provider = ?1
         AND json_extract(derived_configuration, '$.ticketd_plugin_owner') = ?2 ORDER BY id",
    )?;
    let mut ids = Vec::new();
    for provider in providers {
        ids.extend(
            statement
                .query_map(params![provider, plugin], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    Ok(ids)
}

pub(crate) fn plugin_retained_tickets(
    db: &rusqlite::Connection,
    plugin: &str,
    providers: &[String],
) -> Result<usize, Error> {
    let ids = plugin_source_ids(db, plugin, providers)?;
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    Ok(connection_tickets(db, &ids)?.len())
}

pub(crate) fn remove_plugin_sources(
    db: &rusqlite::Connection,
    plugin: &str,
    providers: &[String],
) -> Result<Vec<uuid::Uuid>, Error> {
    let ids = plugin_source_ids(db, plugin, providers)?;
    let mut references = Vec::new();
    for id in &ids {
        references.extend(crate::keys::Keys::source_references(db, id)?.into_values());
    }
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    remove_connections(db, &ids)?;
    Ok(references)
}

// The public settings omit device-local check answers and the compare-and-write revision.
#[derive(Clone)]
struct ConfiguredSource {
    saved: SavedSource,
    derived: DerivedConfiguration,
    revision: String,
    site: String,
    credentials: References,
    credential_binding: Option<credentials::CredentialBinding>,
    permitted_env: CredentialEnvironment,
    account_key: String,
    github_integration: bool,
}

/// The saved authorization and settings used when checking a shared Linear key.
#[derive(PartialEq, Eq)]
pub(crate) struct LinearSourceSignIn {
    pub(crate) source: SavedSource,
    pub(crate) revision: String,
    pub(crate) site: String,
    pub(crate) account_id: String,
    pub(crate) reference: uuid::Uuid,
}

pub(crate) fn linear_source_sign_ins(
    db: &Connection,
    id: Option<&str>,
) -> Result<Vec<LinearSourceSignIn>, Error> {
    let sources = match id {
        Some(id) => configured_source(db, id)?.into_iter().collect(),
        None => configured_sources(db)?,
    };
    Ok(sources
        .into_iter()
        .filter_map(|source| {
            if source.saved.provider != "linear" {
                return None;
            }
            Some(LinearSourceSignIn {
                source: source.saved,
                revision: source.revision,
                site: source.site,
                account_id: source.account_key,
                reference: *source.credentials.get("api_key")?,
            })
        })
        .collect())
}

impl ConfiguredSource {
    fn bind(&self, engine: &Engine) -> Engine {
        let config = if self.github_integration {
            let mut config = self.saved.config.clone();
            config.insert(
                github::SITE_CONFIG.into(),
                serde_json::Value::String(self.github_site().into()),
            );
            Cow::Owned(config)
        } else {
            Cow::Borrowed(&self.saved.config)
        };
        engine.for_connection_with_secret_refs(
            &self.saved.provider,
            &self.saved.id,
            &config,
            &self.credentials,
            Some(&self.permitted_env),
            self.credential_binding.as_ref(),
        )
    }
    fn github_site(&self) -> &str {
        if self.site.is_empty() {
            "github.com"
        } else {
            &self.site
        }
    }
    fn verify_effective_site(&self, engine: &Engine) -> Result<(), SourceError> {
        if engine
            .effective_site(&self.saved.provider)?
            .is_some_and(|site| site != self.site)
        {
            return Err(SourceError::InvalidConfiguration(vec![
                FieldIssue::for_field(
                    "site",
                    format!(
                        "the provider's current site differs from the site saved for {}",
                        self.saved.name
                    ),
                ),
            ]));
        }
        Ok(())
    }

    fn check(&self, engine: &Engine) -> Result<(Engine, ConnectionCheck), SourceError> {
        if self.github_integration
            && github::account_database_id(&self.account_key).is_some()
            && self.saved.config.contains_key("account")
        {
            // Environment-only credentials have no named gh login. The
            // ambient workflow is safe only if it proves the recorded account ID.
            let mut ambient = self.clone();
            ambient.saved.config.remove("account");
            if let Ok(checked) = ambient.check_credentials(engine) {
                return Ok(checked);
            }
        }
        self.check_credentials(engine)
    }

    fn check_credentials(&self, engine: &Engine) -> Result<(Engine, ConnectionCheck), SourceError> {
        let scoped = self.bind(engine);
        self.verify_effective_site(&scoped)?;
        let scoped = scoped.with_workflow_credentials(&self.saved.provider, &self.saved.config)?;
        let config = self.account_check_configuration(&self.saved.config);
        let checked = scoped.check(&self.saved.provider, &config)?;
        if !github_integration::is_integration_target(self) || !self.account_key.is_empty() {
            self.verify_account(&checked.connection)?;
        }
        Ok((scoped, checked))
    }

    fn account_check_configuration<'a>(&self, config: &'a ConfigValues) -> Cow<'a, ConfigValues> {
        // The saved selector still chooses the credential. For a bound ID, an
        // unchanged selector may still contain the login the user used to have.
        if self.saved.provider == github::PROVIDER
            && github::account_database_id(&self.account_key).is_some()
            && config.get("account").is_some()
            && self.saved.config.get("account") == config.get("account")
        {
            let mut check = config.clone();
            check.remove("account");
            Cow::Owned(check)
        } else {
            Cow::Borrowed(config)
        }
    }

    fn needs_account_upgrade(&self, actual: &ConnectionInfo) -> bool {
        // Only the exact login on the saved site can establish the ID for an
        // older connection. Once pinned, a matching login cannot replace it.
        self.saved.provider == github::PROVIDER
            && actual.site == self.site
            && github::account_database_id(&self.account_key).is_none()
            && self.account_key.eq_ignore_ascii_case(&actual.account)
            && github::account_database_id(actual.account_key()).is_some()
    }

    fn verify_account(&self, actual: &ConnectionInfo) -> Result<(), SourceError> {
        if actual.site == self.site
            && (actual.account_key() == self.account_key || self.needs_account_upgrade(actual))
        {
            return Ok(());
        }
        Err(SourceError::Unauthenticated(format!(
            "sign in as {} at the site saved for {}",
            self.saved.account, self.saved.name
        )))
    }
}

fn record_verified_account(
    connection: &Connection,
    source: &ConfiguredSource,
    actual: &ConnectionInfo,
) -> Result<(), Error> {
    if github_integration::is_integration_target(source)
        || actual.account_key() == source.account_key
    {
        return Ok(());
    }
    let current = configured_source(connection, &source.saved.id)?
        .filter(|current| current.revision == source.revision)
        .ok_or_else(stale_source)?;
    current.verify_account(actual)?;
    if !current.needs_account_upgrade(actual) {
        return Ok(());
    }
    let used: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM source_connections
         WHERE provider = ?1 AND site = ?2 AND account_key = ?3 AND id <> ?4)",
        params![
            source.saved.provider,
            source.site,
            actual.account_key(),
            source.saved.id
        ],
        |row| row.get(0),
    )?;
    if used {
        return Err(
            SourceError::InvalidConfiguration(vec![FieldIssue::for_form(format!(
                "{} is already connected to this site",
                actual.account
            ))])
            .into(),
        );
    }
    crate::dispatch::before_authority_change(connection)?;
    connection.execute(
        "UPDATE source_connections SET account_key = ?2 WHERE id = ?1",
        params![source.saved.id, actual.account_key()],
    )?;
    Ok(())
}

fn same_discovery(previous: &DerivedConfiguration, current: &DerivedConfiguration) -> bool {
    previous.partitions == current.partitions && previous.discovery_scope == current.discovery_scope
}

/// Erases device-local routing from a staged copy, including the SQLite pages
/// which could otherwise retain deleted credential references.
pub(crate) fn forget_connections(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch("PRAGMA secure_delete = ON")?;
    publication::forget_program_recovery(connection)?;
    github_integration::forget_device_settings(connection)?;
    crate::keys::forget_backup_rows(connection)?;
    if crate::backup::table_exists(connection, "source_connection_removals")? {
        connection.execute_batch(
            "DELETE FROM source_connection_removals;
             DELETE FROM source_presentations;",
        )?;
    }
    if crate::backup::table_exists(connection, "source_connection_id_reservations")? {
        connection.execute_batch(
            "DELETE FROM source_credential_env_reservations;
             DELETE FROM source_connection_id_reservations;",
        )?;
    }
    if crate::backup::table_exists(connection, "source_connections")? {
        connection.execute_batch(
            "DELETE FROM publication_connections;
             DELETE FROM source_connection_tickets;
             DELETE FROM source_connection_status;
             DELETE FROM source_connections;",
        )?;
    } else if crate::backup::table_exists(connection, "source_configurations")? {
        connection.execute_batch("DELETE FROM source_configurations")?;
    }
    if crate::backup::table_exists(connection, "source_status")? {
        connection.execute_batch("DELETE FROM source_status")?;
    }
    let has_discovery_matches: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('source_sync') WHERE name = 'discovery_matches')",
        [],
        |row| row.get(0),
    )?;
    if has_discovery_matches {
        connection.execute_batch(
            "UPDATE source_sync SET discovery_matches = NULL WHERE discovery_matches IS NOT NULL",
        )?;
    }
    connection.execute_batch("VACUUM")?;
    Ok(())
}

/// Keeps this device's settings when a portable copy replaces its ticket data.
pub(crate) fn retain_connections(
    restored: &mut Connection,
    current: &Connection,
) -> Result<(), Error> {
    publication::retain_program_recovery(restored, current)?;
    if !crate::backup::table_exists(current, "github_repository_rules")? {
        let has_connections = crate::backup::table_exists(current, "source_connections")?;
        let has_legacy_connections = crate::backup::table_exists(current, "source_configurations")?
            && current.query_row(
                "SELECT EXISTS(SELECT 1 FROM source_configurations)",
                [],
                |row| row.get::<_, bool>(0),
            )?;
        if !has_connections && !has_legacy_connections {
            return Ok(());
        }
        let mut upgraded = Connection::open_in_memory()?;
        crate::backup::copy(current, &mut upgraded)?;
        let version = upgraded.pragma_query_value(None, "user_version", |row| row.get(0))?;
        crate::workspace_storage::SCHEMA.migrate(&mut upgraded, version)?;
        return retain_connections(restored, &upgraded);
    }
    let has_connections: bool = current.query_row(
        "SELECT EXISTS(SELECT 1 FROM source_connections)",
        [],
        |row| row.get(0),
    )?;
    let has_removals = crate::backup::table_exists(current, "source_connection_removals")?
        && current.query_row(
            "SELECT EXISTS(SELECT 1 FROM source_connection_removals)",
            [],
            |row| row.get::<_, bool>(0),
        )?;
    let has_secret_references = crate::backup::table_exists(current, "source_secret_references")?
        && current.query_row(
            "SELECT EXISTS(SELECT 1 FROM source_secret_references)",
            [],
            |row| row.get::<_, bool>(0),
        )?;
    let has_reservations: bool = current.query_row(
        "SELECT EXISTS(SELECT 1 FROM source_connection_id_reservations)",
        [],
        |row| row.get(0),
    )?;
    let has_github_settings = current.query_row(
        "SELECT EXISTS(SELECT 1 FROM github_repository_rules UNION SELECT 1 FROM github_legacy_accounts UNION SELECT 1 FROM github_project_logins UNION SELECT 1 FROM github_ticket_bindings)",
        [], |row| row.get::<_, bool>(0),
    )?;
    if !has_connections && !has_removals && !has_reservations && !has_github_settings {
        return Ok(());
    }
    if !configured_storage::has_hold_order(restored)?
        || !configured_storage::has_credential_namespace(restored)?
        || (has_removals && !crate::backup::table_exists(restored, "source_connection_removals")?)
        || (has_secret_references
            && !crate::backup::table_exists(restored, "source_secret_references")?)
    {
        let version = restored.pragma_query_value(None, "user_version", |row| row.get(0))?;
        crate::workspace_storage::SCHEMA.migrate(restored, version)?;
    }
    if has_github_settings {
        github_integration::forget_device_settings(restored)?;
        github_integration::retain_device_settings(restored, current)?;
    }
    for (select, insert) in [
        (
            "SELECT id, env_id FROM source_connection_id_reservations",
            "INSERT INTO source_connection_id_reservations (id, env_id) VALUES (?1, ?2)",
        ),
        (
            "SELECT name, connection_id FROM source_credential_env_reservations",
            "INSERT INTO source_credential_env_reservations (name, connection_id) VALUES (?1, ?2)",
        ),
    ] {
        let mut statement = current.prepare(select)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            restored.execute(
                insert,
                params![row.get::<_, String>(0)?, row.get::<_, String>(1)?],
            )?;
        }
    }
    if has_removals {
        let mut statement = current.prepare(
            "SELECT r.ticket_id, r.removed_at, i.provider, i.external_id
             FROM source_connection_removals r
             JOIN external_identities i ON i.ticket_id = r.ticket_id",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let values = (0..4)
                .map(|index| row.get::<_, String>(index))
                .collect::<Result<Vec<_>, _>>()?;
            restored.execute(
                "INSERT INTO source_connection_removals
                 SELECT i.ticket_id, ?2 FROM external_identities i
                 JOIN external_ownership o ON o.ticket_id = i.ticket_id
                 WHERE i.ticket_id = ?1 AND i.provider = ?3 AND i.external_id = ?4 AND o.authority = 'external'",
                rusqlite::params_from_iter(values),
            )?;
        }
    }
    let mut descriptions =
        current.prepare("SELECT provider, description FROM source_presentations")?;
    let mut rows = descriptions.query([])?;
    while let Some(row) = rows.next()? {
        restored.execute(
            "INSERT INTO source_presentations (provider, description) VALUES (?1, ?2)
             ON CONFLICT(provider) DO UPDATE SET description = excluded.description",
            params![row.get::<_, String>(0)?, row.get::<_, String>(1)?],
        )?;
    }
    let namespace = if configured_storage::has_credential_namespace(current)? {
        "credential_namespace"
    } else {
        "NULL"
    };
    let mut statement = current.prepare(&format!(
        "SELECT id, name, provider, site, configuration, account, account_key,
                contract_version, saved_at, derived_configuration, revision, derived_checked_at, {namespace}
         FROM source_connections ORDER BY rowid"
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let values = (0..13)
            .map(|index| row.get::<_, rusqlite::types::Value>(index))
            .collect::<Result<Vec<_>, _>>()?;
        restored.execute(
            "INSERT INTO source_connections
                 (id, name, provider, site, configuration, account, account_key,
                  contract_version, saved_at, derived_configuration, revision, derived_checked_at, credential_namespace)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            rusqlite::params_from_iter(values),
        )?;
    }
    let retry_attempt = if configured_storage::has_hold_order(current)? {
        "retry_attempt_at"
    } else {
        "NULL"
    };
    let mut holds = current.prepare(&format!(
        "SELECT connection_id, retry_after, {retry_attempt}
         FROM source_connection_status WHERE retry_after IS NOT NULL"
    ))?;
    let holds = holds.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    for hold in holds {
        let (id, retry_after, retry_attempt_at) = hold?;
        restored.execute(
            "INSERT INTO source_connection_status (connection_id, retry_after, retry_attempt_at)
             VALUES (?1, ?2, ?3)",
            params![id, retry_after, retry_attempt_at],
        )?;
    }
    let mut ticket_bindings = current.prepare(
        "SELECT a.ticket_id, a.connection_id, i.provider, i.external_id, i.url
         FROM source_connection_tickets a
         JOIN source_connections c ON c.id = a.connection_id
         JOIN external_identities i ON i.ticket_id = a.ticket_id AND i.provider = c.provider
         JOIN external_ownership o ON o.ticket_id = i.ticket_id AND o.authority = 'external'
         WHERE NOT EXISTS (SELECT 1 FROM source_connection_removals r WHERE r.ticket_id = a.ticket_id)",
    )?;
    let mut rows = ticket_bindings.query([])?;
    while let Some(row) = rows.next()? {
        let ticket: String = row.get(0)?;
        let source: String = row.get(1)?;
        let provider: String = row.get(2)?;
        let external: String = row.get(3)?;
        let current_url: String = row.get(4)?;
        let restored_url: Option<String> = restored
            .query_row(
                "SELECT i.url FROM external_identities i
                 JOIN external_ownership o ON o.ticket_id = i.ticket_id AND o.authority = 'external'
                 WHERE i.ticket_id = ?1 AND i.provider = ?2 AND i.external_id = ?3",
                params![ticket, provider, external],
                |row| row.get(0),
            )
            .optional()?;
        if restored_url
            .is_some_and(|url| legacy_issue_origin_matches(&provider, &current_url, &url))
        {
            bind_ticket(restored, &ticket, &source)?;
        }
    }
    if has_secret_references {
        let mut statement = current
            .prepare("SELECT connection_id, field, reference FROM source_secret_references")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            restored.execute(
                "INSERT INTO source_secret_references (connection_id, field, reference) VALUES (?1, ?2, ?3)",
                params![row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?],
            )?;
        }
    }
    let mut bindings = current.prepare(
        "SELECT p.attempt_id, p.connection_id, a.provider, a.destination, a.started_at, a.title, a.body,
                p.tracker_started_at
         FROM publication_connections p JOIN publication_attempts a ON p.attempt_id = a.id",
    )?;
    let mut rows = bindings.query([])?;
    while let Some(row) = rows.next()? {
        let values = (0..8)
            .map(|index| row.get::<_, rusqlite::types::Value>(index))
            .collect::<Result<Vec<_>, _>>()?;
        restored.execute(
            "INSERT INTO publication_connections (attempt_id, connection_id, tracker_started_at)
             SELECT id, ?2, ?8 FROM publication_attempts WHERE id = ?1 AND provider = ?3 AND destination = ?4 AND started_at = ?5 AND title = ?6 AND body = ?7",
            rusqlite::params_from_iter(values),
        )?;
    }
    Ok(())
}
