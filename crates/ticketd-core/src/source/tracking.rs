//! Externally sourced tickets: persisted identity, ownership and synchronization
//! state, and the workflows that import and refresh them.
//!
//! Three questions are stored apart on purpose, each in its own table keyed by
//! `ticket_id`, so later work extends one without touching the others:
//!
//! - `external_identities` is **provenance**: which external issue a ticket is
//!   (or was). It is written once when a ticket is linked and is never deleted,
//!   so discovery can always match an issue to its ticket, even after the
//!   ticket stops being externally owned.
//! - `external_ownership` is **authority**: who may change the ticket's
//!   content now (`external` or `local`). Only `external` rows are
//!   synchronized and read-only. Taking ownership flips the row to `local`.
//! - `source_sync` is **synchronization state**: the external state last
//!   observed and when the ticket was last refreshed or last failed to refresh.
//!
//! Imported title and description live in `tickets.title` / `tickets.body`, so
//! search and listing work unchanged; the core refuses local edits to them
//! while ownership is `external`.
//!
//! Refresh fetches through the [`Engine`] first and applies everything in one
//! short savepoint afterwards, so no network call happens while the database
//! is locked.

use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
    named::Migration,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[
        Table::exported_with_omissions(
            "external_duplicate_targets",
            "ticket_id, provider, external_id, locator, display",
            &[
                (
                    "url",
                    "the target's viewer address, as documented in docs/contracts/export.md",
                ),
                (
                    "last_known",
                    "its last-known flag, as documented in docs/contracts/export.md",
                ),
            ],
            Moves,
        )
        .legacy_export_order(49),
        Table::exported(
            "external_identities",
            "ticket_id, provider, external_id, locator, display, url, origin, linked_at, partition, provider_name, provider_icon_svg, repository",
            Moves,
        )
        .legacy_export_order(46),
        Table::exported(
            "external_ownership",
            "ticket_id, authority, changed_at",
            Moves,
        )
        .legacy_export_order(47),
        Table::exported_with_omissions(
            "source_sync",
            "ticket_id, state_category, state_name, external_updated_at, last_refreshed_at, last_attempt_at, last_error_code, last_error_message, conversation_updated_at, failing_since, external_author, external_created_at",
            &[
                (
                    "discovery_matches",
                    "membership depends on the local connection's settings",
                ),
                (
                    "conversation_error_code",
                    "the latest failed read of an issue's comments, as documented in docs/contracts/export.md",
                ),
                (
                    "conversation_error_message",
                    "the latest failed read of an issue's comments, as documented in docs/contracts/export.md",
                ),
            ],
            Moves,
        )
        .legacy_export_order(48),
    ],
    migrations: &[Migration {
        id: "source.refresh_order",
        requires: &[],
        apply: |transaction| {
            transaction.execute_batch(
                "CREATE TABLE IF NOT EXISTS source_refresh_counter (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    next_seq INTEGER NOT NULL DEFAULT 0
                );
                INSERT OR IGNORE INTO source_refresh_counter (id, next_seq) VALUES (1, 0);
                CREATE TABLE IF NOT EXISTS source_refresh_observations (
                    ticket_id TEXT PRIMARY KEY REFERENCES tickets(id) ON DELETE CASCADE,
                    last_attempt_seq INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS source_connection_refresh_observations (
                    connection_id TEXT PRIMARY KEY,
                    last_attempt_seq INTEGER NOT NULL
                );",
            )?;
            Ok(())
        },
        tables: &[
            Table::omitted(
                "source_refresh_counter",
                "device-local monotonic refresh sequence for ordering overlapping source refreshes",
                Unchanged,
            ),
            Table::omitted(
                "source_refresh_observations",
                "device-local sequence of the newest source refresh attempt recorded per ticket",
                Unchanged,
            ),
            Table::omitted(
                "source_connection_refresh_observations",
                "device-local sequence of the newest source refresh attempt recorded per connection",
                Unchanged,
            ),
        ],
    }],
};

use super::configured_storage::{self, RefreshRoutes, Tracked, tracked};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::ControlFlow,
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ConnectionCheck, Conversation, Engine, ExternalIdentity, ExternalIssue, ExternalRef,
    ExternalState, SourceError, StateCategory,
    contract::FailureCode,
    conversation,
    freshness::{self, ProviderRun, SourceUnavailable},
};
use crate::{Error, Status, Ticket, Workspace, duplicates, history, statuses};

#[path = "configured_storage/refresh.rs"]
pub(super) mod provider_refresh;
use provider_refresh::{
    apply_transfer, preload_unverified_github_identities, suppress_unconfirmed_transfers,
    unverified_identity_match_preloaded,
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Who may change a ticket's content now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    /// The source owns title, description and closure; ticketd synchronizes them inward.
    External,
    /// ticketd owns the ticket. Any external identity is provenance only.
    Local,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// How a ticket came to have an external identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Imported,
    Published,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A failed refresh as recorded for freshness. Never contains a credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFailure {
    pub code: String,
    pub message: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The canonical issue of an externally closed duplicate. It is information, not
/// a local relationship: nothing here points at a local ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DuplicateTarget {
    /// The source closed the issue as a duplicate without naming an accessible target.
    Unknown,
    External {
        identity: ExternalIdentity,
        locator: String,
        display: String,
        /// The local ticket this reference resolves to once discovery has imported
        /// the canonical issue, followed through duplicate designations to the final
        /// canonical ticket. Resolution is by identity at read time and never imports.
        #[serde(default)]
        ticket: Option<String>,
        /// Set when following the reference would loop back to this ticket; the
        /// reference is then shown but never resolved.
        #[serde(default)]
        problem: Option<TargetProblem>,
        /// Where the canonical issue can be opened, when the source said.
        #[serde(default)]
        url: Option<String>,
        /// The source no longer supplied this target (a failed lookup or lost
        /// access), so it is the last one it named, not a confirmed one.
        #[serde(default)]
        last_known: bool,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Why an external duplicate target was not resolved to a local ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetProblem {
    /// Following the canonical chain returns to this ticket.
    Cycle,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The external side of a ticket, as the clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketSource {
    pub provider: String,
    /// What people call the provider, as shown in settings.
    pub provider_name: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// An optional provider mark, cached with the ticket for other desktops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_icon_svg: Option<String>,
    /// Where the issue lives, such as "owner/repo" (empty when the locator has no place).
    pub place: String,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    /// Formatted place label for the state line.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place_label: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// A duplicate's short number when its target is in the same place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicate_number: Option<String>,
    /// The provider's short number for the issue, such as "#98" (empty when it has none).
    pub number: String,
    /// The provider's stable id for the issue (never a display value).
    pub id: String,
    pub locator: String,
    pub display: String,
    pub url: String,
    pub origin: Origin,
    /// Last complete discovery membership observation; unknown until a full walk succeeds.
    #[serde(default)]
    pub discovery_matches: Option<bool>,
    #[serde(default)]
    pub ownership_changed_at: Option<String>,
    pub ownership: Ownership,
    /// The external state last observed.
    pub state: ExternalState,
    /// The source identity that opened the issue. `None` until a refresh reads it.
    #[serde(default)]
    pub author: Option<String>,
    /// When the issue was opened at the source. `None` until a refresh reads it.
    #[serde(default)]
    pub created_at: Option<String>,
    /// The latest source closure time, only when the matching conversation is fresh.
    #[serde(default)]
    pub closed_at: Option<String>,
    /// The observed state category is unknown and did not change the status.
    pub closure_unrecognized: bool,
    /// The last time a refresh confirmed this ticket against the source.
    pub last_refreshed_at: Option<String>,
    pub last_attempt_at: Option<String>,
    /// Set when the most recent attempt failed; cleared by the next success.
    pub last_error: Option<SourceFailure>,
    /// Set when the latest read of the issue's comments and events failed. The
    /// issue itself was read, so this never makes the ticket unavailable; the
    /// conversation shown is what an earlier read stored.
    pub conversation_error: Option<SourceFailure>,
    /// Set while the ticket reads Source unavailable (see the `freshness` module for
    /// the exact rule): its latest attempt failed in a way that says the source
    /// cannot be read. Clients show a warning and never hide or complete the ticket.
    pub unavailable: Option<SourceUnavailable>,
    /// Title and description follow the source and cannot be edited here.
    pub content_locked: bool,
    /// Status follows the source's closure and cannot be changed here. While an
    /// externally owned issue is open, only Todo, In progress and In review are local.
    pub status_locked: bool,
    /// The statuses a person may choose for this ticket now (empty when none can be
    /// changed here), so no client repeats the rule.
    pub status_choices: Vec<Status>,
    pub duplicate_target: Option<DuplicateTarget>,
}

/// Existing source availability fields, without the rest of a source payload.
#[derive(Debug, Serialize)]
pub struct SourceAvailability {
    pub unavailable: Option<SourceUnavailable>,
}
fn unavailable_error(code: &str) -> bool {
    FailureCode::parse(code).is_some_and(FailureCode::is_unavailable)
}

fn unavailable(
    authority: &str,
    code: Option<&str>,
    message: Option<&str>,
    since: Option<&str>,
    attempted: Option<&str>,
) -> Option<SourceUnavailable> {
    code.filter(|code| authority == "external" && unavailable_error(code))
        .map(|code| SourceUnavailable {
            code: code.to_owned(),
            message: message.unwrap_or_default().to_owned(),
            since: since.or(attempted).unwrap_or_default().to_owned(),
        })
}
pub(crate) fn availability_projection(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Option<SourceAvailability>, Error> {
    Ok(availability_projections(connection, &[ticket_id])?.remove(ticket_id))
}

/// Read source availability projections for a batch of ticket IDs together, loading
/// removal state, configured connections, and active GitHub rules at most once.
pub(crate) fn availability_projections(
    connection: &Connection,
    ticket_ids: &[&str],
) -> Result<HashMap<String, SourceAvailability>, Error> {
    struct AvailabilityRow {
        id: String,
        authority: String,
        error_code: Option<String>,
        error_message: Option<String>,
        failing_since: Option<String>,
        attempted: Option<String>,
        provider: String,
        partition: String,
        linked_at: String,
        removed_at: Option<String>,
        affinity: Option<String>,
        github_bound: bool,
    }

    if ticket_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut query = connection.prepare_cached(
        "SELECT i.ticket_id, o.authority, s.last_error_code, s.last_error_message,
                s.failing_since, s.last_attempt_at, i.provider, i.locator, i.partition,
                i.linked_at, i.external_id, r.removed_at, a.connection_id,
                b.ticket_id IS NOT NULL OR l.ticket_id IS NOT NULL
         FROM json_each(?1) ids
         JOIN external_identities i ON i.ticket_id = ids.value
         JOIN external_ownership o ON o.ticket_id = i.ticket_id
         JOIN source_sync s ON s.ticket_id = i.ticket_id
         LEFT JOIN source_connection_removals r ON r.ticket_id = i.ticket_id
         LEFT JOIN source_connection_tickets a ON a.ticket_id = i.ticket_id
         LEFT JOIN github_ticket_bindings b ON b.ticket_id = i.ticket_id
         LEFT JOIN github_legacy_ticket_bindings l ON l.ticket_id = i.ticket_id",
    )?;
    let rows = query
        .query_map([serde_json::to_string(ticket_ids)?], |row| {
            let provider: String = row.get(6)?;
            let partition = match row.get::<_, Option<String>>(8)? {
                Some(part) => part,
                None => super::legacy_reference_partition(
                    &provider,
                    &row.get::<_, String>(10)?,
                    &row.get::<_, String>(7)?,
                )
                .unwrap_or_default(),
            };
            Ok(AvailabilityRow {
                id: row.get(0)?,
                authority: row.get(1)?,
                error_code: row.get(2)?,
                error_message: row.get(3)?,
                failing_since: row.get(4)?,
                attempted: row.get(5)?,
                provider,
                partition,
                linked_at: row.get(9)?,
                removed_at: row.get(11)?,
                affinity: row.get(12)?,
                github_bound: row.get(13)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let repositories = super::github_integration::active_repository_rules(
        connection,
        rows.iter()
            .filter(|row| {
                row.authority == "external"
                    && row.removed_at.is_none()
                    && !row.github_bound
                    && super::configured_storage::uses_repository_routing(
                        &row.provider,
                        row.affinity.as_deref(),
                    )
            })
            .map(|row| super::github_integration::repository_for_partition(&row.partition)),
    )?;
    let mut configurations = None;
    let mut projections = HashMap::with_capacity(rows.len());
    for row in rows {
        let unavailable = if row.authority != "external" {
            None
        } else if let Some(since) = row.removed_at {
            Some(SourceUnavailable {
                code: super::CONNECTION_REMOVED.into(),
                message: "Connection removed".into(),
                since,
            })
        } else {
            let github_route = super::configured_storage::uses_repository_routing(
                &row.provider,
                row.affinity.as_deref(),
            ) && (row.github_bound
                || repositories.contains(&super::github_integration::repository_for_partition(
                    &row.partition,
                )));
            let configured = github_route || {
                let sources = match &configurations {
                    Some(sources) => sources,
                    None => configurations.insert(super::configured_sources(connection)?),
                };
                super::configured_storage::select_connection(
                    sources,
                    row.affinity.as_deref(),
                    &row.provider,
                    &row.partition,
                )
                .is_some()
            };
            if !configured {
                Some(SourceUnavailable {
                    code: FailureCode::NotConfigured.as_str().into(),
                    message: "Not connected on this desktop".into(),
                    since: row.attempted.unwrap_or(row.linked_at),
                })
            } else {
                unavailable(
                    &row.authority,
                    row.error_code
                        .as_deref()
                        .filter(|code| *code != FailureCode::NotConfigured.as_str()),
                    row.error_message.as_deref(),
                    row.failing_since.as_deref(),
                    row.attempted.as_deref(),
                )
            }
        };
        projections.insert(row.id, SourceAvailability { unavailable });
    }
    Ok(projections)
}

/// Read the compact unavailable indicator together for a page's external owners.
pub(crate) fn unavailable_ticket_ids(
    connection: &Connection,
    ids: &[&str],
) -> Result<std::collections::HashSet<String>, Error> {
    #[derive(Debug)]
    struct Route {
        id: String,
        provider: String,
        partition: String,
        error: Option<String>,
        removed: bool,
        affinity: Option<String>,
        github_bound: bool,
    }

    if ids.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let mut query = connection.prepare_cached(
        "SELECT i.ticket_id, i.provider, i.partition, i.external_id, i.locator, s.last_error_code,
                r.ticket_id IS NOT NULL, a.connection_id, b.ticket_id IS NOT NULL OR l.ticket_id IS NOT NULL
         FROM json_each(?1) ids
         JOIN external_identities i ON i.ticket_id = ids.value
         JOIN source_sync s ON s.ticket_id = i.ticket_id
         LEFT JOIN source_connection_removals r ON r.ticket_id = i.ticket_id
         LEFT JOIN source_connection_tickets a ON a.ticket_id = i.ticket_id
         LEFT JOIN github_ticket_bindings b ON b.ticket_id = i.ticket_id
         LEFT JOIN github_legacy_ticket_bindings l ON l.ticket_id = i.ticket_id",
    )?;
    let routes = query
        .query_map([serde_json::to_string(ids)?], |row| {
            let provider: String = row.get(1)?;
            let partition = match row.get(2)? {
                Some(partition) => partition,
                None => super::legacy_reference_partition(
                    &provider,
                    &row.get::<_, String>(3)?,
                    &row.get::<_, String>(4)?,
                )
                .unwrap_or_default(),
            };
            Ok(Route {
                id: row.get(0)?,
                provider,
                partition,
                error: row.get(5)?,
                removed: row.get(6)?,
                affinity: row.get(7)?,
                github_bound: row.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let repositories = super::github_integration::active_repository_rules(
        connection,
        routes
            .iter()
            .filter(|route| {
                super::configured_storage::uses_repository_routing(
                    &route.provider,
                    route.affinity.as_deref(),
                ) && !route.removed
                    && !route.github_bound
            })
            .map(|route| super::github_integration::repository_for_partition(&route.partition)),
    )?;
    let mut configurations = None;
    let mut unavailable = std::collections::HashSet::new();
    for route in routes {
        let failed = route.error.as_deref().is_some_and(|code| {
            code != FailureCode::NotConfigured.as_str() && unavailable_error(code)
        });
        let github_route = super::configured_storage::uses_repository_routing(
            &route.provider,
            route.affinity.as_deref(),
        ) && (route.github_bound
            || repositories.contains(&super::github_integration::repository_for_partition(
                &route.partition,
            )));
        if route.removed || failed {
            unavailable.insert(route.id);
        } else if !github_route {
            let sources = match &configurations {
                Some(sources) => sources,
                None => configurations.insert(super::configured_sources(connection)?),
            };
            if super::configured_storage::select_connection(
                sources,
                route.affinity.as_deref(),
                &route.provider,
                &route.partition,
            )
            .is_none()
            {
                unavailable.insert(route.id);
            }
        }
    }
    Ok(unavailable)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Restricts a ticket list to externally owned or local tickets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceFilter {
    /// Tickets with no current external owner, including ones whose ownership was taken.
    Local,
    /// Tickets currently owned by this provider.
    Provider(String),
}

/// How many tickets each source filter would show, for the other filters in force.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCounts {
    pub all: u64,
    pub local: u64,
    pub providers: BTreeMap<String, u64>,
}

const ALL_STATUSES: [Status; 6] = [
    Status::Todo,
    Status::InProgress,
    Status::InReview,
    Status::Done,
    Status::Canceled,
    Status::Duplicate,
];

/// What a refresh was asked to cover.
#[derive(Debug, Default, Clone)]
pub struct RefreshOptions {
    /// Refresh only this externally owned ticket (by reference), without discovery.
    pub ticket: Option<String>,
    /// The time to record, as RFC 3339; the database clock when absent.
    pub now: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a refresh failure is about, which decides what it may affect.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureScope {
    /// The source as a whole (discovery failed).
    #[default]
    Source,
    /// One tracked ticket could not be read.
    Ticket,
    /// One part of the discovery rules (a repository) could not be read; the rest ran.
    Partition,
    /// An issue was read but its comments and events were not.
    Conversation,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshFailure {
    pub provider: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    /// The ticket that could not be refreshed; absent when discovery itself failed
    /// or the issue has no ticket yet.
    pub reference: Option<String>,
    #[serde(default)]
    pub scope: FailureScope,
    pub code: String,
    pub message: String,
    /// For a rate limit, how long the source asked to wait, when it said.
    #[serde(default)]
    pub retry_after_secs: Option<u64>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshReport {
    /// References of tickets created by this refresh.
    pub imported: Vec<String>,
    /// References whose content, state or status changed.
    pub updated: Vec<String>,
    /// Tracked tickets confirmed with nothing to change.
    pub unchanged: u32,
    pub failures: Vec<RefreshFailure>,
    /// The time recorded as the last refresh of every confirmed ticket.
    pub refreshed_at: String,
}

impl RefreshReport {
    pub(super) fn for_client(mut self) -> Self {
        for failure in &mut self.failures {
            if failure
                .connection_id
                .as_deref()
                .filter(|id| configured_storage::is_internal_job(id))
                .is_some()
            {
                failure.connection_id = None;
            }
        }
        self
    }
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE external_identities (\
            ticket_id TEXT PRIMARY KEY REFERENCES tickets(id), \
            provider TEXT NOT NULL, \
            external_id TEXT NOT NULL, \
            locator TEXT NOT NULL, \
            display TEXT NOT NULL, \
            url TEXT NOT NULL, \
            origin TEXT NOT NULL CHECK (origin IN ('imported', 'published')), \
            linked_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), \
            UNIQUE (provider, external_id)); \
         CREATE TABLE external_ownership (\
            ticket_id TEXT PRIMARY KEY REFERENCES external_identities(ticket_id), \
            authority TEXT NOT NULL CHECK (authority IN ('external', 'local')), \
            changed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))); \
         CREATE TABLE source_sync (\
            ticket_id TEXT PRIMARY KEY REFERENCES external_identities(ticket_id), \
            external_state TEXT NOT NULL CHECK (external_state IN ('open', 'closed')), \
            closure_reason TEXT CHECK (closure_reason IS NULL OR closure_reason IN ('completed', 'not_planned', 'duplicate', 'unknown')), \
            external_updated_at TEXT NOT NULL DEFAULT '', \
            last_refreshed_at TEXT, \
            last_attempt_at TEXT, \
            last_error_code TEXT, \
            last_error_message TEXT); \
         CREATE TABLE external_duplicate_targets (\
            ticket_id TEXT PRIMARY KEY REFERENCES tickets(id), \
            provider TEXT, \
            external_id TEXT, \
            locator TEXT, \
            display TEXT, \
            CHECK ((provider IS NULL) = (external_id IS NULL))); \
         CREATE INDEX external_duplicate_targets_identity ON external_duplicate_targets(provider, external_id);",
    )?;
    Ok(())
}

/// Format version 85: who opened the issue and when, as the source last said. Tickets
/// tracked before this version have neither until their next refresh. Each column is
/// added only when missing, so a workspace reopened after its tables were rebuilt
/// still migrates.
pub(crate) fn migrate_issue_opening(connection: &Connection) -> Result<(), Error> {
    for column in ["external_author", "external_created_at"] {
        let present: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('source_sync') WHERE name = ?1)",
            [column],
            |row| row.get(0),
        )?;
        if !present {
            connection
                .execute_batch(&format!("ALTER TABLE source_sync ADD COLUMN {column} TEXT"))?;
        }
    }
    Ok(())
}

/// The issue's author and opening time as stored: an empty value is unknown.
fn opening(issue: &ExternalIssue) -> (Option<&str>, Option<&str>) {
    fn known(value: &str) -> Option<&str> {
        (!value.trim().is_empty()).then_some(value)
    }
    (
        issue.author.as_deref().and_then(known),
        known(&issue.created_at),
    )
}

/// The ownership of a ticket as write guards need it.
pub(crate) enum Authority {
    Local,
    External {
        provider: String,
        open: bool,
        /// The reported state category is unknown.
        closure_unrecognized: bool,
    },
}

/// SQL that is true for the ticket whose id is `id_expr` and whose issue the
/// source owns and reports with an unknown category. Such a ticket keeps
/// its status, is flagged, and awaits a local decision, so it is never
/// offered as Ready work.
pub(crate) fn held_sql(id_expr: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM external_ownership ho JOIN source_sync hs ON hs.ticket_id = ho.ticket_id \
         WHERE ho.ticket_id = {id_expr} AND ho.authority = 'external' \
         AND hs.state_category = 'unknown')"
    )
}

/// Whether a ticket is currently externally owned. Call inside the write
/// transaction that depends on the answer.
pub(crate) fn authority(connection: &Connection, id: &str) -> Result<Authority, Error> {
    let row: Option<(String, String)> = connection
        .prepare_cached(
            "SELECT i.provider, s.state_category FROM external_ownership o \
             JOIN external_identities i ON i.ticket_id = o.ticket_id \
             JOIN source_sync s ON s.ticket_id = o.ticket_id \
             WHERE o.ticket_id = ?1 AND o.authority = 'external'",
        )?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    Ok(match row {
        None => Authority::Local,
        Some((provider, category)) => Authority::External {
            provider,
            open: category == "open",
            closure_unrecognized: category == "unknown",
        },
    })
}

/// Rejects title or description edits and status changes the source's authority forbids.
pub(crate) fn guard_change(
    connection: &Connection,
    ticket: &Ticket,
    title: Option<&str>,
    body: Option<&str>,
    status: Status,
) -> Result<(), Error> {
    let Authority::External {
        provider,
        open,
        closure_unrecognized,
    } = authority(connection, &ticket.id)?
    else {
        return Ok(());
    };
    let reference = ticket.reference.clone();
    if title.is_some_and(|title| title != ticket.title)
        || body.is_some_and(|body| body != ticket.body)
    {
        return Err(Error::ExternalContent {
            reference,
            provider: super::provider_display_name(connection, &provider)?,
        });
    }
    // Open: Todo, In progress and In review are local. For an unknown state,
    // Done or Canceled is the person's own decision (the flag stays).
    let allowed =
        (open && status.is_local_progress()) || (closure_unrecognized && status.ends_work());
    if status != ticket.status && !allowed {
        return Err(Error::ExternalStatus {
            reference,
            provider: super::provider_display_name(connection, &provider)?,
            open,
            closure_unrecognized,
        });
    }
    Ok(())
}

/// Rejects marking an externally owned ticket as a duplicate (or undoing one):
/// its duplicate status is the source's closure.
pub(crate) fn guard_duplicate(
    connection: &Connection,
    id: &str,
    reference: &str,
) -> Result<(), Error> {
    match authority(connection, id)? {
        Authority::Local => Ok(()),
        Authority::External {
            provider,
            open,
            closure_unrecognized,
        } => Err(Error::ExternalStatus {
            reference: reference.to_owned(),
            provider: super::provider_display_name(connection, &provider)?,
            open,
            closure_unrecognized,
        }),
    }
}

/// One ticket's external side as stored, before it is shaped for clients.
struct SourceRow {
    provider: String,
    id: String,
    locator: String,
    display: String,
    url: String,
    origin: String,
    authority: String,
    discovery_matches: Option<bool>,
    ownership_changed_at: Option<String>,
    category: String,
    name: Option<String>,
    refreshed: Option<String>,
    attempted: Option<String>,
    error_code: Option<String>,
    error_message: Option<String>,
    conversation_error_code: Option<String>,
    conversation_error_message: Option<String>,
    author: Option<String>,
    created_at: Option<String>,
    provider_name: Option<String>,
    provider_icon_svg: Option<String>,
}

pub(crate) fn status_choices(ownership: Ownership, category: StateCategory) -> Vec<Status> {
    if ownership == Ownership::External {
        match category {
            StateCategory::Open => ALL_STATUSES
                .into_iter()
                .filter(|status| status.is_local_progress())
                .collect(),
            StateCategory::Unknown => ALL_STATUSES
                .into_iter()
                .filter(|status| status.ends_work())
                .collect(),
            StateCategory::Completed | StateCategory::NotPlanned | StateCategory::Duplicate => {
                Vec::new()
            }
        }
    } else {
        Vec::new()
    }
}

fn closed_at_batch(
    connection: &Connection,
    ids: &[&str],
) -> Result<HashMap<String, String>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    if let &[ticket_id] = ids {
        return Ok(conversation::closed_at(connection, ticket_id)?
            .into_iter()
            .map(|at| (ticket_id.to_owned(), at))
            .collect());
    }
    let mut statement = connection.prepare_cached(
        "SELECT s.ticket_id, c.event, c.created_at \
         FROM json_each(?1) ids \
         JOIN source_sync s ON s.ticket_id = ids.value \
         JOIN source_conversation c ON c.ticket_id = s.ticket_id \
         WHERE s.state_category <> 'open' \
           AND s.external_updated_at <> '' AND s.conversation_updated_at = s.external_updated_at \
           AND c.kind = 'event' AND c.event IN ('closed', 'reopened') \
         ORDER BY s.ticket_id, c.position, c.rowid",
    )?;
    let rows = statement.query_map([serde_json::to_string(ids)?], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    type LatestLifecycle = (chrono::DateTime<chrono::FixedOffset>, String, String);
    let mut per_ticket: HashMap<String, Option<LatestLifecycle>> = HashMap::new();
    for row in rows {
        let (ticket_id, kind, at) = row?;
        match per_ticket.entry(ticket_id) {
            std::collections::hash_map::Entry::Occupied(mut occupied) => {
                let Some(latest) = occupied.get_mut() else {
                    continue;
                };
                let Ok(time) = chrono::DateTime::parse_from_rfc3339(&at) else {
                    *occupied.get_mut() = None;
                    continue;
                };
                if time >= latest.0 {
                    *latest = (time, kind, at);
                }
            }
            std::collections::hash_map::Entry::Vacant(vacant) => {
                let value = chrono::DateTime::parse_from_rfc3339(&at)
                    .ok()
                    .map(|time| (time, kind, at));
                vacant.insert(value);
            }
        }
    }
    Ok(per_ticket
        .into_iter()
        .filter_map(|(ticket_id, latest)| {
            let (_, kind, at) = latest?;
            (kind != "reopened").then_some((ticket_id, at))
        })
        .collect())
}

pub(crate) fn populate_batch(
    connection: &Connection,
    tickets: &mut [Ticket],
    indices: &[usize],
) -> Result<(), Error> {
    if indices.is_empty() {
        return Ok(());
    }
    let ids: Vec<&str> = indices
        .iter()
        .map(|&index| tickets[index].id.as_str())
        .collect();
    let mut rows: HashMap<String, SourceRow> = connection
        .prepare_cached(
            "SELECT i.ticket_id, i.provider, i.external_id, i.locator, i.display, i.url, i.origin, o.authority, \
                    s.state_category, s.state_name, s.last_refreshed_at, \
                    s.last_attempt_at, s.last_error_code, s.last_error_message, \
                    s.conversation_error_code, s.conversation_error_message, s.discovery_matches, o.changed_at, \
                    s.external_author, s.external_created_at, i.provider_name, i.provider_icon_svg \
             FROM json_each(?1) ids \
             JOIN external_identities i ON i.ticket_id = ids.value \
             JOIN external_ownership o ON o.ticket_id = i.ticket_id \
             JOIN source_sync s ON s.ticket_id = i.ticket_id",
        )?
        .query_map([serde_json::to_string(&ids)?], |row| {
            Ok((
                row.get::<_, String>(0)?,
                SourceRow {
                    provider: row.get(1)?,
                    id: row.get(2)?,
                    locator: row.get(3)?,
                    display: row.get(4)?,
                    url: row.get(5)?,
                    origin: row.get(6)?,
                    authority: row.get(7)?,
                    category: row.get(8)?,
                    name: row.get(9)?,
                    refreshed: row.get(10)?,
                    attempted: row.get(11)?,
                    error_code: row.get(12)?,
                    error_message: row.get(13)?,
                    conversation_error_code: row.get(14)?,
                    conversation_error_message: row.get(15)?,
                    discovery_matches: row.get(16)?,
                    ownership_changed_at: row.get(17)?,
                    author: row.get(18)?,
                    created_at: row.get(19)?,
                    provider_name: row.get(20)?,
                    provider_icon_svg: row.get(21)?,
                },
            ))
        })?
        .collect::<Result<_, _>>()?;
    if rows.is_empty() {
        for &index in indices {
            tickets[index].source = None;
        }
        return Ok(());
    }
    let matched_ids: Vec<&str> = rows.keys().map(String::as_str).collect();
    let closed_ids: Vec<&str> = rows
        .iter()
        .filter(|(_, row)| row.category != "open")
        .map(|(id, _)| id.as_str())
        .collect();
    let mut duplicate_targets = duplicate_targets(connection, &matched_ids)?;
    let mut closed_times = closed_at_batch(connection, &closed_ids)?;
    let mut availabilities = availability_projections(connection, &matched_ids)?;
    let descriptions =
        super::cached_descriptions(connection, rows.values().map(|row| row.provider.as_str()))?;
    for &index in indices {
        let ticket = &mut tickets[index];
        let Some(row) = rows.remove(&ticket.id) else {
            ticket.source = None;
            continue;
        };
        let state = ExternalState {
            category: StateCategory::parse(&row.category),
            name: row.name,
        };
        let ownership = if row.authority == "external" {
            Ownership::External
        } else {
            Ownership::Local
        };
        let external = ownership == Ownership::External;
        let status_choices = status_choices(ownership, state.category);
        let duplicate_target = duplicate_targets.remove(&ticket.id);
        let closed_at = closed_times.remove(&ticket.id);
        let unavailable = availabilities
            .remove(&ticket.id)
            .and_then(|value| value.unavailable);
        let description = descriptions.get(&row.provider).map(std::ops::Deref::deref);
        let (provider_name, place, number, place_label) =
            super::display_parts(description, &row.provider, &row.locator, &row.display);
        let duplicate_number = match &duplicate_target {
            Some(DuplicateTarget::External {
                identity,
                locator,
                display,
                ..
            }) if identity.provider == row.provider && !place.is_empty() => {
                let (_, target_place, target_number, _) =
                    super::display_parts(description, &row.provider, locator, display);
                (place == target_place && !target_number.is_empty()).then_some(target_number)
            }
            _ => None,
        };
        ticket.source = Some(TicketSource {
            provider_name: row.provider_name.unwrap_or(provider_name),
            provider_icon_svg: row.provider_icon_svg.or_else(|| {
                description.and_then(|description| description.presentation.icon_svg.clone())
            }),
            place,
            place_label,
            number,
            duplicate_number,
            provider: row.provider,
            id: row.id,
            locator: row.locator,
            display: row.display,
            url: row.url,
            origin: if row.origin == "published" {
                Origin::Published
            } else {
                Origin::Imported
            },
            ownership,
            discovery_matches: row.discovery_matches,
            ownership_changed_at: row.ownership_changed_at,
            closure_unrecognized: state.category == StateCategory::Unknown,
            status_locked: external && status_choices.is_empty(),
            status_choices,
            state,
            author: row.author,
            created_at: row.created_at,
            closed_at,
            last_refreshed_at: row.refreshed,
            last_attempt_at: row.attempted,
            unavailable,
            last_error: row
                .error_code
                .filter(|code| code != FailureCode::NotConfigured.as_str())
                .map(|code| SourceFailure {
                    code,
                    message: row.error_message.unwrap_or_default(),
                }),
            conversation_error: row.conversation_error_code.map(|code| SourceFailure {
                code,
                message: row.conversation_error_message.unwrap_or_default(),
            }),
            content_locked: external,
            duplicate_target,
        });
    }
    Ok(())
}

/// The canonical issue recorded for a ticket the source closed as a duplicate,
/// resolved against the tickets ticketd knows. `None` when none is recorded.
pub(crate) fn duplicate_target(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Option<DuplicateTarget>, Error> {
    Ok(duplicate_targets(connection, &[ticket_id])?.remove(ticket_id))
}

/// Resolve all duplicate destinations reached from this page. UNION visits each
/// (root, ticket) pair once, including when the destination chain contains a cycle.
pub(crate) fn duplicate_targets(
    connection: &Connection,
    ids: &[&str],
) -> Result<std::collections::HashMap<String, DuplicateTarget>, Error> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let mut query = connection.prepare_cached(
        "WITH RECURSIVE
           targets AS (
             SELECT d.* FROM json_each(?1) ids
             JOIN external_duplicate_targets d ON d.ticket_id = ids.value
           ),
           chain(root, current, following) AS (
             SELECT d.ticket_id, i.ticket_id, i.ticket_id
             FROM targets d
             JOIN external_identities i ON i.provider = d.provider AND i.external_id = d.external_id
             UNION
             SELECT c.root, t.id, COALESCE(local.canonical_id, ext.ticket_id)
             FROM chain c JOIN tickets t ON t.id = c.following
             LEFT JOIN duplicate_tickets local ON local.source_id = t.id
             LEFT JOIN external_duplicate_targets d ON d.ticket_id = t.id
             LEFT JOIN external_identities ext ON ext.provider = d.provider AND ext.external_id = d.external_id
             WHERE c.following <> c.root
           ),
           resolved AS (
             SELECT c.root, MAX(t.reference) AS reference
             FROM chain c
             LEFT JOIN tickets t ON t.id = c.current AND c.following IS NULL
             GROUP BY c.root
           )
         SELECT d.ticket_id, d.provider, d.external_id, d.locator, d.display, d.url, d.last_known,
                resolved.reference, resolved.root IS NOT NULL AND resolved.reference IS NULL
         FROM targets d LEFT JOIN resolved ON resolved.root = d.ticket_id",
    )?;
    let results = query
        .query_map([serde_json::to_string(ids)?], |row| {
            let id = row.get(0)?;
            let provider = row.get::<_, Option<String>>(1)?;
            let external_id = row.get::<_, Option<String>>(2)?;
            let target = match (provider, external_id) {
                (Some(provider), Some(id)) => DuplicateTarget::External {
                    identity: ExternalIdentity { provider, id },
                    locator: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    display: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    url: row.get(5)?,
                    last_known: row.get(6)?,
                    ticket: row.get(7)?,
                    problem: row.get::<_, bool>(8)?.then_some(TargetProblem::Cycle),
                },
                _ => DuplicateTarget::Unknown,
            };
            Ok((id, target))
        })?
        .collect::<Result<_, _>>()?;
    Ok(results)
}

fn ticket_for_identity(
    connection: &Connection,
    identity: &ExternalIdentity,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT ticket_id FROM external_identities WHERE provider = ?1 AND external_id = ?2",
        )?
        .query_row(params![identity.provider, identity.id], |row| row.get(0))
        .optional()?)
}

/// Apply status transitions from the typed category. Display names can change
/// without a transition, and unknown observations preserve established status.
pub(crate) fn status_for(
    previous: Option<StateCategory>,
    observed: StateCategory,
    current: Status,
) -> Status {
    if previous == Some(observed) {
        return current;
    }
    match observed {
        StateCategory::Open
            if previous == Some(StateCategory::Unknown) && current.is_local_progress() =>
        {
            current
        }
        StateCategory::Open => Status::Todo,
        StateCategory::Completed => Status::Done,
        StateCategory::NotPlanned => Status::Canceled,
        StateCategory::Duplicate => Status::Duplicate,
        StateCategory::Unknown => current,
    }
}

/// One thing a refresh could not do, before it is applied.
struct Found {
    scope: FailureScope,
    /// The ticket it concerns; `None` for the source as a whole or for an issue
    /// that has no ticket yet.
    reference: Option<String>,
    conversation_of: Option<ExternalIdentity>,
    provider: String,
    failure: SourceFailure,
}

struct DiscoveryMembership {
    provider: String,
    site: Option<String>,
    seen: HashSet<String>,
}

#[derive(Default)]
struct Transfer {
    origins: Vec<Tracked>,
    /// A collision can still refresh a separate ticket observed independently.
    independent: Option<ExternalIssue>,
}

#[derive(Default)]
struct RefreshTransfers {
    origins_by_destination: HashMap<(String, String), Vec<Tracked>>,
    retired: HashSet<(String, String)>,
}

struct DiscoveryRead {
    gathered: Gathered,
    scoped: Option<Engine>,
    blocked: Option<SourceFailure>,
    discovery_failed: Option<SourceFailure>,
    skipped: Vec<String>,
    read_partitions: Vec<String>,
    skipped_partitions: Vec<String>,
    seen: HashSet<String>,
    full_refresh: bool,
}

/// An issue found by the connector, or the reason a tracked one could not be read.
#[derive(Default)]
struct Gathered {
    conversation_engine: Option<Engine>,
    retry_limit: Option<freshness::RateLimitHold>,
    configurations: HashMap<String, Option<CheckedConfiguration>>,
    discovery: Vec<DiscoveryMembership>,
    issues: Vec<ExternalIssue>,
    transfers: HashMap<(String, String), Transfer>,
    held_transfers: HashSet<String>,
    /// Conversations read this time, by (provider, external id). An issue absent
    /// here keeps the conversation it already has.
    conversations: HashMap<(String, String), Conversation>,
    failures: Vec<Found>,
    /// How each fully refreshed provider fared, for its persisted status.
    runs: Vec<ProviderRun>,
    /// The part of its source each discovered issue belongs to, by (provider,
    /// external id).
    partitions: HashMap<(String, String), String>,
    /// Per provider, the parts tickets were already imported from.
    imported_partitions: HashMap<String, HashSet<String>>,
}

struct CheckedConfiguration {
    revision: String,
    verified: Option<ConnectionCheck>,
}

type TrackedIdentities<'a> = HashMap<(&'a str, &'a str), &'a Tracked>;

pub(crate) fn failure_of(error: &SourceError) -> SourceFailure {
    SourceFailure {
        code: error.code().to_owned(),
        message: error.to_string(),
    }
}

fn refresh_failure(
    error: &SourceError,
    retry_limit: &mut Option<freshness::RateLimitHold>,
    received_at: &dyn Fn() -> Option<String>,
) -> SourceFailure {
    let SourceError::RateLimited { retry_after_secs } = error else {
        return failure_of(error);
    };
    let hold = freshness::RateLimitHold::new(received_at().as_deref(), *retry_after_secs);
    let failure = failure_of(&SourceError::RateLimited {
        retry_after_secs: retry_after_secs.map(|_| hold.seconds),
    });
    *retry_limit = Some(hold);
    failure
}

pub(super) struct RefreshRun {
    pub(super) report: RefreshReport,
    pub(super) connections: Vec<String>,
}

#[derive(Default)]
struct RefreshWriteCache {
    open_attempt_providers: HashSet<String>,
    projects_by_remote: HashMap<String, Option<String>>,
    default_statuses: HashMap<(String, u8), Option<String>>,
}

impl RefreshWriteCache {
    fn load(connection: &Connection) -> Result<Self, Error> {
        let open_attempt_providers = connection
            .prepare_cached(
                "SELECT DISTINCT provider FROM publication_attempts \
                 WHERE status IN ('in_flight', 'unresolved')",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<Result<HashSet<String>, _>>()?;
        Ok(Self {
            open_attempt_providers,
            projects_by_remote: HashMap::new(),
            default_statuses: HashMap::new(),
        })
    }

    fn has_open_attempts(&self, provider: &str) -> bool {
        self.open_attempt_providers.contains(provider)
    }

    fn active_project_id(
        &mut self,
        connection: &Connection,
        repository: &str,
    ) -> Result<Option<String>, Error> {
        if let Some(cached) = self.projects_by_remote.get(repository) {
            return Ok(cached.clone());
        }
        let project_id = crate::projects::find_by_remote(connection, repository)?
            .filter(|project| !project.archived)
            .map(|project| project.id);
        self.projects_by_remote
            .insert(repository.to_owned(), project_id.clone());
        Ok(project_id)
    }

    fn default_status_of(
        &mut self,
        connection: &Connection,
        project_id: Option<&str>,
        status: Status,
    ) -> Result<Option<String>, Error> {
        let Some(project_id) = project_id else {
            return Ok(None);
        };
        let key = (project_id.to_owned(), status as u8);
        if let Some(cached) = self.default_statuses.get(&key) {
            return Ok(cached.clone());
        }
        let resolved = statuses::default_of(connection, Some(project_id), status)?;
        self.default_statuses.insert(key, resolved.clone());
        Ok(resolved)
    }
}

#[derive(Default)]
struct Applied {
    imported: Vec<String>,
    updated: Vec<String>,
    unchanged: u32,
    recorded: HashSet<String>,
    cache: RefreshWriteCache,
}

impl Workspace {
    /// Imports issues matching each saved source's discovery rules and refreshes
    /// every externally owned ticket, whether or not it still matches them.
    ///
    /// Connectors are called first, with no database transaction open. Everything
    /// they returned is then applied in one short atomic write, which re-reads
    /// each ticket's ownership: a concurrent refresh, local edit or takeover
    /// changes what is applied, never the identity of a ticket. A provider that
    /// cannot be read leaves saved content untouched and records the failed
    /// attempt without advancing the last refresh time.
    ///
    /// Every observation carries the time the run started. A run that finishes
    /// late never overwrites what a run that started later already recorded.
    pub fn refresh_sources(
        &mut self,
        engine: &Engine,
        options: &RefreshOptions,
    ) -> Result<RefreshReport, Error> {
        self.refresh_selected(engine, options, None)
    }

    /// The connection that would refresh the externally owned ticket on this device.
    pub fn ticket_source_connection(&self, reference: &str) -> Result<Option<String>, Error> {
        let tracked = tracked(&self.connection, Some(reference))?;
        let Some(ticket) = tracked.first() else {
            return Ok(None);
        };
        Ok(super::selected_connection(
            &self.connection,
            &ticket.ticket_id,
            &ticket.provider,
            &ticket.partition,
        )?
        .map(configured_storage::client_source))
    }

    /// Refreshes a single connection and the tickets routed to it.
    pub fn refresh_connection(
        &mut self,
        engine: &Engine,
        id: &str,
        options: &RefreshOptions,
    ) -> Result<RefreshReport, Error> {
        if configured_storage::is_aggregate_source(id)
            && super::configured_source(&self.connection, id)?.is_none()
        {
            return self.refresh_selected(engine, options, Some(&[id.to_owned()]));
        }
        self.source_connection(id)?;
        self.refresh_selected(engine, options, Some(&[id.to_owned()]))
    }

    pub(super) fn refresh_selected(
        &mut self,
        engine: &Engine,
        options: &RefreshOptions,
        selected: Option<&[String]>,
    ) -> Result<RefreshReport, Error> {
        self.refresh_selected_with_clock(engine, options, selected, &|| options.now.clone(), None)
            .map(|run| run.report.for_client())
    }

    pub(super) fn refresh_selected_with_clock(
        &mut self,
        engine: &Engine,
        options: &RefreshOptions,
        selected: Option<&[String]>,
        received_at: &(dyn Fn() -> Option<String> + Sync),
        activity: Option<&super::refresh_activity::RefreshActivity>,
    ) -> Result<RefreshRun, Error> {
        engine.check_refresh_canceled()?;
        let (seq, started, explicit_clock) =
            reserve_refresh_attempt(&self.connection, options.now.as_deref())?;
        let attempt = RefreshAttempt {
            seq,
            started_at: &started,
            explicit_clock,
        };
        let tracked = tracked(&self.connection, options.ticket.as_deref())?;
        configured_storage::reconcile_selected(self, engine, selected)?;
        let sources = super::refresh_sources_configuration(&self.connection)?;
        let routed = |ticket: &Tracked| {
            ticket
                .connection(&sources)
                .map(|source| source.saved.id.as_str())
        };
        if let (Some(selected), Some(ticket)) = (selected, tracked.first())
            && options.ticket.is_some()
            && !routed(ticket).is_some_and(|id| {
                selected
                    .iter()
                    .any(|selection| configured_storage::selection_matches(selection, id))
            })
        {
            return Err(
                SourceError::InvalidConfiguration(vec![super::FieldIssue::for_field(
                    "connection",
                    "this ticket is routed to a different connection or has no covering connection",
                )])
                .into(),
            );
        }
        if let (Some(_), Some(ticket)) = (&options.ticket, tracked.first())
            && ticket.removed
        {
            return Ok(RefreshRun {
                report: RefreshReport {
                    imported: Vec::new(),
                    updated: Vec::new(),
                    unchanged: 0,
                    failures: vec![RefreshFailure {
                        provider: ticket.provider.clone(),
                        connection_id: None,
                        reference: Some(ticket.reference.clone()),
                        scope: FailureScope::Ticket,
                        code: super::CONNECTION_REMOVED.into(),
                        message: "Add a connection and refresh discovery to resume synchronization"
                            .into(),
                        retry_after_secs: None,
                    }],
                    refreshed_at: started,
                },
                connections: Vec::new(),
            });
        }
        let jobs: Vec<_> = sources
            .iter()
            .filter(|source| {
                selected.is_none_or(|ids| {
                    ids.iter()
                        .any(|id| configured_storage::selection_matches(id, &source.saved.id))
                }) && (options.ticket.is_none()
                    || tracked
                        .iter()
                        .any(|ticket| routed(ticket) == Some(&source.saved.id)))
            })
            .collect();
        let active = activity
            .map(|activity| activity.start(jobs.iter().map(|source| source.saved.id.clone())));
        let tracked_by_identity: TrackedIdentities<'_> = tracked
            .iter()
            .map(|ticket| {
                (
                    (ticket.provider.as_str(), ticket.external_id.as_str()),
                    ticket,
                )
            })
            .collect();
        let check_cache = CheckCache::default();
        let mut discovered = gather_jobs(jobs.clone(), |source| {
            let observed = active.as_ref().map(|active| {
                engine.observe_connection(active.progress_for(source.saved.id.clone()))
            });
            let batch = gather_discovery(
                observed.as_ref().unwrap_or(engine),
                options,
                &tracked_by_identity,
                &sources,
                &source.saved.provider,
                Some(source),
                Some(&check_cache),
                received_at,
            )?;
            Ok((Some(source), source.saved.provider.as_str(), batch))
        })?;
        if selected.is_none() {
            let missing: HashSet<_> = tracked
                .iter()
                .filter(|ticket| !ticket.removed && routed(ticket).is_none())
                .map(|ticket| ticket.provider.as_str())
                .collect();
            for provider in missing {
                let batch = gather_discovery(
                    engine,
                    options,
                    &tracked_by_identity,
                    &sources,
                    provider,
                    None,
                    None,
                    received_at,
                )?;
                discovered.push((None, provider, batch));
            }
        }

        let rechecks =
            provider_refresh::transfer_rechecks(&self.connection, &discovered, &tracked)?;
        let mut gathered = gather_jobs(discovered, |(source, provider, batch)| {
            let batch = gather_tracked(
                batch,
                &tracked,
                &sources,
                provider,
                source,
                &rechecks,
                received_at,
            )?;
            Ok((source, batch))
        })?;
        let (transfers, held) = provider_refresh::collect_transfers(
            &tracked,
            &jobs,
            &sources,
            &rechecks,
            &mut gathered,
            received_at,
        )?;
        let unverified_github = preload_unverified_github_identities(&self.connection)?;
        let mut gathered_slots: Vec<Option<(Option<&super::ConfiguredSource>, Gathered)>> =
            Vec::with_capacity(gathered.len());
        let mut conv_jobs: Vec<ConversationJob<'_>> = Vec::new();
        for (source, mut batch) in gathered {
            if !held.is_empty() {
                suppress_unconfirmed_transfers(&mut batch, &held);
            }
            engine.check_refresh_canceled()?;
            let work = if let (Some(source_ref), Some(scoped)) =
                (source, batch.conversation_engine.take())
            {
                let supports_comments = scoped
                    .connector(&source_ref.saved.provider)?
                    .descriptor()
                    .capabilities
                    .contains(&super::Capability::Comments);
                if supports_comments {
                    let eligible = select_eligible_conversations(
                        &self.connection,
                        &scoped,
                        source_ref,
                        &batch,
                        &transfers,
                        &unverified_github,
                    )?;
                    (!eligible.is_empty()).then_some((source_ref, scoped, eligible))
                } else {
                    None
                }
            } else {
                None
            };
            let slot = gathered_slots.len();
            if let Some((source_ref, scoped, eligible)) = work {
                gathered_slots.push(None);
                conv_jobs.push(ConversationJob {
                    slot,
                    source: source_ref,
                    engine: scoped,
                    eligible,
                    batch,
                });
            } else {
                gathered_slots.push(Some((source, batch)));
            }
        }
        if !conv_jobs.is_empty() {
            fetch_conversations_batch(engine, &mut conv_jobs, &tracked, received_at)?;
            for job in conv_jobs {
                gathered_slots[job.slot] = Some((Some(job.source), job.batch));
            }
        }
        let gathered: Vec<(Option<&super::ConfiguredSource>, Gathered)> =
            gathered_slots.into_iter().flatten().collect();
        engine.check_refresh_canceled()?;
        let report = self.in_write_scope(|workspace| {
            let mut report = RefreshReport {
                imported: Vec::new(),
                updated: Vec::new(),
                unchanged: 0,
                failures: Vec::new(),
                refreshed_at: started.clone(),
            };
            let mut recorded = HashSet::new();
            for (source, batch) in gathered {
                engine.check_refresh_canceled()?;
                let (batch, batch_recorded) = workspace.apply_refresh(
                    engine,
                    batch,
                    attempt,
                    &tracked,
                    source.map(|source| source.saved.id.as_str()),
                    &transfers,
                )?;
                report.imported.extend(batch.imported);
                report.updated.extend(batch.updated);
                report.unchanged = report.unchanged.saturating_add(batch.unchanged);
                report.failures.extend(batch.failures);
                recorded.extend(batch_recorded);
            }
            for ticket_id in recorded {
                record_attempt_seq(&workspace.connection, &ticket_id, attempt.seq)?;
            }
            engine.check_refresh_canceled()?;
            Ok(report)
        })?;
        Ok(RefreshRun {
            report,
            connections: jobs.iter().map(|source| source.saved.id.clone()).collect(),
        })
    }
}

type CheckKey = (String, String, Option<String>, String);
type CheckSlot = std::sync::Arc<std::sync::OnceLock<CachedCheck>>;

enum CachedCheck {
    Ok(Engine, super::ConnectionInfo),
    Err {
        failure: SourceFailure,
        rate_limited: bool,
        retry_after_secs: Option<u64>,
    },
}

#[derive(Default)]
struct CheckCache {
    entries: std::sync::Mutex<HashMap<CheckKey, CheckSlot>>,
}

impl CheckCache {
    fn check(
        &self,
        source: &super::ConfiguredSource,
        engine: &Engine,
        retry_limit: &mut Option<freshness::RateLimitHold>,
        received_at: &dyn Fn() -> Option<String>,
    ) -> Result<(Engine, ConnectionCheck), SourceFailure> {
        if !(source.github_integration && source.saved.provider == super::github::PROVIDER) {
            return source
                .check(engine)
                .map_err(|error| refresh_failure(&error, retry_limit, received_at));
        }
        let account = source
            .saved
            .config
            .get("account")
            .and_then(serde_json::Value::as_str)
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        let key = (
            source.saved.provider.clone(),
            source.site.clone(),
            account,
            source.account_key.clone(),
        );
        let slot = match self.entries.lock() {
            Ok(mut entries) => entries
                .entry(key)
                .or_insert_with(|| std::sync::Arc::new(std::sync::OnceLock::new()))
                .clone(),
            Err(_) => {
                return source
                    .check(engine)
                    .map_err(|error| refresh_failure(&error, retry_limit, received_at));
            }
        };
        let cached = slot.get_or_init(|| match source.check(engine) {
            Ok((scoped, checked)) => CachedCheck::Ok(scoped, checked.connection),
            Err(error) => {
                let (rate_limited, retry_after_secs) = match error {
                    SourceError::RateLimited { retry_after_secs } => (true, retry_after_secs),
                    _ => (false, None),
                };
                CachedCheck::Err {
                    failure: failure_of(&error),
                    rate_limited,
                    retry_after_secs,
                }
            }
        });
        match cached {
            CachedCheck::Ok(scoped, connection) => {
                let scoped = match engine.refresh_control() {
                    Some(control) => scoped.clone().with_refresh_control(control.clone()),
                    None => scoped.clone(),
                };
                let derived = super::github::legacy_derived_configuration(
                    &source.saved.provider,
                    &source.site,
                    &configured_storage::discovery_configuration(
                        &source.saved.provider,
                        &source.saved.config,
                        &connection.account,
                    ),
                )
                .unwrap_or_default();
                Ok((
                    scoped,
                    ConnectionCheck {
                        connection: connection.clone(),
                        derived,
                    },
                ))
            }
            CachedCheck::Err {
                failure,
                rate_limited,
                retry_after_secs,
            } => {
                if *rate_limited {
                    Err(refresh_failure(
                        &SourceError::RateLimited {
                            retry_after_secs: *retry_after_secs,
                        },
                        retry_limit,
                        received_at,
                    ))
                } else {
                    Err(failure.clone())
                }
            }
        }
    }
}

// Limit simultaneous connector work while preserving the saved connection order.
fn gather_jobs<T: Send, R: Send>(
    jobs: Vec<T>,
    gather: impl Fn(T) -> Result<R, Error> + Sync,
) -> Result<Vec<R>, Error> {
    const MAX_WORKERS: usize = 4;
    if jobs.len() <= 1 {
        return jobs.into_iter().map(gather).collect();
    }
    type JobSlot<T> = std::sync::Mutex<Option<Result<T, Error>>>;
    let total = jobs.len();
    let workers = total.min(MAX_WORKERS);
    let queue = std::sync::Mutex::new(jobs.into_iter().enumerate());
    let failed = std::sync::atomic::AtomicBool::new(false);
    let results: Vec<JobSlot<R>> = (0..total).map(|_| std::sync::Mutex::new(None)).collect();
    let run_worker = || {
        loop {
            if failed.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            let next = match queue.lock() {
                Ok(mut guard) => guard.next(),
                Err(_) => {
                    failed.store(true, std::sync::atomic::Ordering::Release);
                    break;
                }
            };
            let Some((index, job)) = next else {
                break;
            };
            let outcome = gather(job);
            if outcome.is_err() {
                failed.store(true, std::sync::atomic::Ordering::Release);
            }
            if let Ok(mut slot) = results[index].lock() {
                *slot = Some(outcome);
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
                return Err(Error::Source(SourceError::Protocol(
                    "a source refresh worker stopped".into(),
                )));
            }
        }
        Ok(())
    })?;
    let mut gathered = Vec::with_capacity(total);
    for slot in results {
        let entry = slot
            .into_inner()
            .map_err(|_| {
                Error::Source(SourceError::Protocol(
                    "a source refresh worker stopped".into(),
                ))
            })?
            .ok_or_else(|| {
                Error::Source(SourceError::Protocol(
                    "a source refresh worker stopped".into(),
                ))
            })?;
        gathered.push(entry?);
    }
    Ok(gathered)
}

#[allow(clippy::too_many_arguments)]
fn gather_discovery(
    engine: &Engine,
    options: &RefreshOptions,
    tracked: &TrackedIdentities<'_>,
    sources: &[super::ConfiguredSource],
    provider: &str,
    configured: Option<&super::ConfiguredSource>,
    check_cache: Option<&CheckCache>,
    received_at: &dyn Fn() -> Option<String>,
) -> Result<DiscoveryRead, Error> {
    engine.check_refresh_canceled()?;
    let source_id = configured.map(|source| source.saved.id.as_str());
    let assigned = |ticket: &Tracked| {
        !ticket.removed
            && ticket
                .connection(sources)
                .map(|source| source.saved.id.as_str())
                == source_id
    };
    let _source =
        tracing::info_span!("source", source_id = source_id.unwrap_or(provider)).entered();
    let provider = provider.to_owned();
    let mut gathered = Gathered::default();
    let config = configured.map(|source| &source.saved.config);
    let mut seen = HashSet::new();
    // Set when the source as a whole cannot be read, so asking for more
    // tickets would only repeat the failure.
    let mut blocked: Option<SourceFailure> = None;
    let mut discovery_failed: Option<SourceFailure> = None;
    let mut skipped: Vec<String> = Vec::new();
    let mut read_partitions: Vec<String> = Vec::new();
    let mut skipped_partitions: Vec<String> = Vec::new();
    let mut scoped = None;
    let checked = configured.map(|source| {
        let result = match check_cache {
            Some(cache) => cache.check(source, engine, &mut gathered.retry_limit, received_at),
            None => source
                .check(engine)
                .map_err(|error| refresh_failure(&error, &mut gathered.retry_limit, received_at)),
        };
        let verified = match result {
            Ok((prepared, checked)) => {
                scoped = Some(prepared);
                Some(checked)
            }
            Err(failure) => {
                gathered.failures.push(Found {
                    scope: FailureScope::Source,
                    reference: None,
                    conversation_of: None,
                    provider: provider.clone(),
                    failure: failure.clone(),
                });
                blocked = Some(failure);
                None
            }
        };
        CheckedConfiguration {
            revision: source.revision.clone(),
            verified,
        }
    });
    engine.check_refresh_canceled()?;
    let engine = scoped.as_ref();
    if let (None, Some(config), Some(derived), Some(engine)) = (
        &options.ticket,
        config,
        checked
            .as_ref()
            .and_then(|checked| checked.verified.as_ref())
            .map(|checked| &checked.derived),
        engine,
    ) && source_id.is_none_or(configured_storage::runs_discovery)
    {
        // A part read under narrower rules is new to a broader discovery.
        let scope = &derived.discovery_scope;
        let scoped = |part: &str| freshness::scoped_partition(part, scope);
        let discovery_config = configured_storage::discovery_configuration(
            &provider,
            config,
            checked
                .as_ref()
                .and_then(|checked| checked.verified.as_ref())
                .map(|checked| checked.connection.account.as_str())
                .unwrap_or_default(),
        );
        gathered.imported_partitions.insert(
            provider.clone(),
            tracked
                .values()
                .filter(|ticket| ticket.provider == provider && assigned(ticket))
                .map(|ticket| scoped(&ticket.partition))
                .collect(),
        );
        let result = engine.discover(&provider, &discovery_config, |issue| {
            if tracked
                .get(&(provider.as_str(), issue.reference.identity.id.as_str()))
                .is_some_and(|ticket| {
                    if ticket.removed || ticket.affinity.is_none() {
                        !derived.partitions.contains(&issue.reference.partition)
                    } else {
                        !assigned(ticket)
                    }
                })
            {
                return ControlFlow::Continue(());
            }
            seen.insert(issue.reference.identity.id.clone());
            gathered.partitions.insert(
                (provider.clone(), issue.reference.identity.id.clone()),
                scoped(&issue.reference.partition),
            );
            gathered.issues.push(issue);
            ControlFlow::Continue(())
        });
        engine.check_refresh_canceled()?;
        match result {
            Ok(summary) => {
                if summary.complete && summary.skipped.is_empty() {
                    gathered.discovery.push(DiscoveryMembership {
                        provider: provider.clone(),
                        site: engine.issue_site(&provider)?.map(str::to_owned),
                        seen: seen.clone(),
                    });
                }
                skipped_partitions = summary
                    .skipped
                    .iter()
                    .map(|part| scoped(&part.partition))
                    .collect();
                read_partitions = derived.partitions.iter().map(|part| scoped(part)).collect();
                read_partitions.retain(|part| !skipped_partitions.contains(part));
                for part in summary.skipped {
                    skipped.push(part.message.clone());
                    gathered.failures.push(Found {
                        scope: FailureScope::Partition,
                        reference: None,
                        conversation_of: None,
                        provider: provider.clone(),
                        failure: SourceFailure {
                            code: part.code,
                            message: part.message,
                        },
                    });
                }
            }
            Err(error) => {
                let failure = refresh_failure(&error, &mut gathered.retry_limit, received_at);
                gathered.failures.push(Found {
                    scope: FailureScope::Source,
                    reference: None,
                    conversation_of: None,
                    provider: provider.clone(),
                    failure: failure.clone(),
                });
                discovery_failed = Some(failure.clone());
                if error.failure_code().interrupts_source() {
                    blocked = Some(failure);
                }
            }
        }
    }
    gathered.configurations.insert(provider, checked);
    Ok(DiscoveryRead {
        gathered,
        scoped,
        blocked,
        discovery_failed,
        skipped,
        read_partitions,
        skipped_partitions,
        seen,
        full_refresh: options.ticket.is_none(),
    })
}

fn gather_tracked(
    discovery: DiscoveryRead,
    tracked: &[Tracked],
    sources: &[super::ConfiguredSource],
    provider: &str,
    configured: Option<&super::ConfiguredSource>,
    rechecks: &HashMap<String, Vec<String>>,
    received_at: &dyn Fn() -> Option<String>,
) -> Result<Gathered, Error> {
    let DiscoveryRead {
        mut gathered,
        scoped,
        mut blocked,
        discovery_failed,
        mut skipped,
        read_partitions,
        skipped_partitions,
        mut seen,
        full_refresh,
    } = discovery;
    let source_id = configured.map(|source| source.saved.id.as_str());
    let _source =
        tracing::info_span!("source", source_id = source_id.unwrap_or(provider)).entered();
    let provider = provider.to_owned();
    let config = configured.map(|source| &source.saved.config);
    let engine = scoped.as_ref();
    let mut issue_indexes: HashMap<_, _> = gathered
        .issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.reference.identity.id.clone(), index))
        .collect();
    let mut retired = HashSet::new();
    let listed = seen.clone();
    let candidates: Vec<&Tracked> = tracked
        .iter()
        .filter(|ticket| {
            ticket.provider == provider
                && !ticket.removed
                && ticket
                    .connection(sources)
                    .map(|source| source.saved.id.as_str())
                    == source_id
        })
        .filter(|ticket| {
            let possible_transfers =
                provider_refresh::transfer_candidates(rechecks, &provider, &ticket.external_id);
            !(listed.contains(&ticket.external_id) && possible_transfers.is_none())
        })
        .collect();
    type TrackedReadResult = Result<super::FetchedIssue, SourceError>;
    type TrackedReadSlot = std::sync::Mutex<Option<TrackedReadResult>>;
    let mut fetched_slots: Option<Vec<Option<TrackedReadResult>>> = None;
    if blocked.is_none()
        && let (Some(config), Some(engine)) = (config, engine)
        && candidates.len() > 1
    {
        const MAX_WORKERS: usize = 4;
        let total = candidates.len();
        let workers = total.min(MAX_WORKERS);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let stop = std::sync::atomic::AtomicBool::new(false);
        let canceled = std::sync::atomic::AtomicBool::new(false);
        let results: Vec<TrackedReadSlot> =
            (0..total).map(|_| std::sync::Mutex::new(None)).collect();
        let run_worker = || {
            loop {
                if stop.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                if engine.check_refresh_canceled().is_err() {
                    canceled.store(true, std::sync::atomic::Ordering::Release);
                    stop.store(true, std::sync::atomic::Ordering::Release);
                    break;
                }
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(ticket) = candidates.get(index) else {
                    break;
                };
                let external = ExternalRef {
                    identity: ExternalIdentity {
                        provider: provider.clone(),
                        id: ticket.external_id.clone(),
                    },
                    locator: ticket.locator.clone(),
                    partition: ticket.partition.clone(),
                };
                let read = provider_refresh::fetch_tracked_issue(engine, config, ticket, &external);
                if let Err(ref error) = read {
                    if matches!(error, SourceError::RefreshCanceled) {
                        canceled.store(true, std::sync::atomic::Ordering::Release);
                        stop.store(true, std::sync::atomic::Ordering::Release);
                    } else if error.failure_code().interrupts_source() {
                        stop.store(true, std::sync::atomic::Ordering::Release);
                    }
                }
                if let Ok(mut slot) = results[index].lock() {
                    *slot = Some(read);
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
                    return Err(Error::Source(SourceError::Protocol(
                        "a source refresh worker stopped".into(),
                    )));
                }
            }
            Ok::<_, Error>(())
        })?;
        if canceled.load(std::sync::atomic::Ordering::Acquire) {
            engine.check_refresh_canceled()?;
            return Err(SourceError::RefreshCanceled.into());
        }
        let mut slots = Vec::with_capacity(total);
        for slot in results {
            let entry = slot.into_inner().map_err(|_| {
                Error::Source(SourceError::Protocol(
                    "a source refresh worker stopped".into(),
                ))
            })?;
            slots.push(entry);
        }
        fetched_slots = Some(slots);
    }
    let mut slot_iter = fetched_slots.into_iter().flatten();
    for ticket in candidates {
        let possible_transfers =
            provider_refresh::transfer_candidates(rechecks, &provider, &ticket.external_id);
        let prefetched = slot_iter.next();
        let reference = Some(ticket.reference.clone());
        if let Some(cause) = &blocked {
            if let Some(possible_transfers) = possible_transfers {
                gathered
                    .held_transfers
                    .extend(possible_transfers.iter().cloned());
                if listed.contains(&ticket.external_id) {
                    continue;
                }
            }
            // Not asked, because the source as a whole could not be read.
            // The cause is the source's, and is said to be, never passed
            // off as this issue's own answer.
            gathered.failures.push(Found {
                scope: FailureScope::Ticket,
                reference,
                conversation_of: None,
                provider: provider.clone(),
                failure: SourceFailure {
                    code: cause.code.clone(),
                    message: format!(
                        "not refreshed because the source could not be read: {}",
                        cause.message
                    ),
                },
            });
            continue;
        }
        let (Some(config), Some(engine)) = (config, engine) else {
            if let Some(possible_transfers) = possible_transfers {
                gathered
                    .held_transfers
                    .extend(possible_transfers.iter().cloned());
            }
            gathered.failures.push(Found {
                scope: FailureScope::Ticket,
                reference,
                conversation_of: None,
                provider: provider.clone(),
                failure: SourceFailure {
                    code: FailureCode::NotConfigured.as_str().into(),
                    message: format!("{provider} is not connected on this desktop for this ticket; connect it in Settings › Ticket sources"),
                },
            });
            continue;
        };
        let read = match prefetched.flatten() {
            Some(read) => {
                seen.insert(ticket.external_id.clone());
                read
            }
            None => {
                let external = ExternalRef {
                    identity: ExternalIdentity {
                        provider: provider.clone(),
                        id: ticket.external_id.clone(),
                    },
                    locator: ticket.locator.clone(),
                    partition: ticket.partition.clone(),
                };
                engine.check_refresh_canceled()?;
                // Count an issue once whether it was discovered or fetched, and
                // include attempted reads that returned a ticket-level failure.
                seen.insert(ticket.external_id.clone());
                provider_refresh::fetch_tracked_issue(engine, config, ticket, &external)
            }
        };
        match read {
            Ok(fetched) => {
                let index = *issue_indexes
                    .entry(fetched.issue.reference.identity.id.clone())
                    .or_insert(gathered.issues.len());
                let Some(issue) = provider_refresh::record_tracked_read(
                    &mut gathered,
                    ticket,
                    fetched,
                    index,
                    &mut seen,
                    &mut retired,
                ) else {
                    continue;
                };
                if let Some(existing) = gathered.issues.get_mut(index) {
                    *existing = issue;
                } else {
                    gathered.issues.push(issue);
                }
            }
            Err(error) => {
                let failure = refresh_failure(&error, &mut gathered.retry_limit, received_at);
                if error.failure_code().interrupts_source() {
                    blocked = Some(failure.clone());
                }
                if let Some(possible_transfers) = possible_transfers {
                    gathered
                        .held_transfers
                        .extend(possible_transfers.iter().cloned());
                    skipped.push(format!(
                        "could not verify a possible transfer of {}",
                        ticket.reference
                    ));
                }
                // When discovery already read the tracked issue, a failed
                // follow-up check should only hold the possible destination.
                let scope = if possible_transfers.is_some() && listed.contains(&ticket.external_id)
                {
                    FailureScope::Partition
                } else {
                    FailureScope::Ticket
                };
                gathered.failures.push(Found {
                    scope,
                    reference,
                    conversation_of: None,
                    provider: provider.clone(),
                    failure,
                });
            }
        }
    }
    if !retired.is_empty() {
        gathered
            .issues
            .retain(|issue| !retired.contains(&issue.reference.identity.id));
        for membership in &mut gathered.discovery {
            membership.seen.retain(|id| !retired.contains(id));
        }
    }
    if blocked.is_none() {
        gathered.conversation_engine = scoped;
    }
    if let Some(configured) = configured
        && full_refresh
    {
        gathered.runs.push(ProviderRun {
            provider: provider.clone(),
            connection_id: configured.saved.id.clone(),
            failure: discovery_failed.or(blocked),
            skipped,
            read_partitions,
            skipped_partitions,
            checked_tickets: u32::try_from(seen.len()).unwrap_or(u32::MAX),
        });
    }
    Ok(gathered)
}

struct PreloadedIdentity {
    ticket_id: String,
    url: String,
    partition: Option<String>,
    affinity: Option<String>,
    authority: Option<String>,
    conversation_updated_at: Option<String>,
}

type PreloadedApplyRows = (
    HashMap<(String, String), PreloadedIdentity>,
    HashMap<(String, String), Existing>,
);

fn preload_apply_identities(
    connection: &Connection,
    issues: &[ExternalIssue],
) -> Result<PreloadedApplyRows, Error> {
    let mut by_provider: HashMap<&str, Vec<&str>> = HashMap::new();
    for issue in issues {
        by_provider
            .entry(issue.reference.identity.provider.as_str())
            .or_default()
            .push(issue.reference.identity.id.as_str());
    }
    let mut preloaded = HashMap::new();
    let mut existing = HashMap::new();
    let mut statement = connection.prepare_cached(
        "SELECT i.external_id, i.ticket_id, i.url, i.partition, c.connection_id, o.authority, s.conversation_updated_at, \
                t.reference, t.title, t.body, t.status, i.locator, i.display, \
                s.state_category, s.state_name, COALESCE(s.external_updated_at, ''), \
                i.repository, i.provider_name, i.provider_icon_svg, \
                obs.last_attempt_seq, s.last_attempt_at, s.last_refreshed_at \
         FROM json_each(?2) ids \
         JOIN external_identities i ON i.provider = ?1 AND i.external_id = ids.value \
         LEFT JOIN tickets t ON t.id = i.ticket_id \
         LEFT JOIN source_connection_tickets c ON c.ticket_id = i.ticket_id \
         LEFT JOIN external_ownership o ON o.ticket_id = i.ticket_id \
         LEFT JOIN source_sync s ON s.ticket_id = i.ticket_id \
         LEFT JOIN source_refresh_observations obs ON obs.ticket_id = i.ticket_id",
    )?;
    for (provider, ids) in by_provider {
        let rows = statement.query_map(params![provider, serde_json::to_string(&ids)?], |row| {
            let external_id: String = row.get(0)?;
            let ticket_id: String = row.get(1)?;
            let url: String = row.get(2)?;
            let partition: Option<String> = row.get(3)?;
            let affinity: Option<String> = row.get(4)?;
            let authority: Option<String> = row.get(5)?;
            let conversation_updated_at: Option<String> = row.get(6)?;
            let ticket_row = match (
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<String>>(10)?,
            ) {
                (Some(reference), Some(title), Some(body), Some(status)) => {
                    let status: Status = status.parse().map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            10,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })?;
                    Some(Existing {
                        id: ticket_id.clone(),
                        reference,
                        title,
                        body,
                        status,
                        authority: authority.clone(),
                        locator: row.get(11)?,
                        display: row.get(12)?,
                        url: url.clone(),
                        state_category: row.get(13)?,
                        state_name: row.get(14)?,
                        updated_at: row.get(15)?,
                        partition: partition.clone(),
                        repository: row.get(16)?,
                        provider_name: row.get(17)?,
                        provider_icon_svg: row.get(18)?,
                        observation: Some(AttemptObservation {
                            last_attempt_seq: row.get(19)?,
                            last_attempt_at: row.get(20)?,
                            last_refreshed_at: row.get(21)?,
                        }),
                    })
                }
                _ => None,
            };
            Ok((
                external_id,
                PreloadedIdentity {
                    ticket_id,
                    url,
                    partition,
                    affinity,
                    authority,
                    conversation_updated_at,
                },
                ticket_row,
            ))
        })?;
        for row in rows {
            let (external_id, identity_entry, existing_entry) = row?;
            let key = (provider.to_owned(), external_id);
            if let Some(existing_entry) = existing_entry {
                existing.insert(key.clone(), existing_entry);
            }
            preloaded.insert(key, identity_entry);
        }
    }
    Ok((preloaded, existing))
}

fn preload_identities(
    connection: &Connection,
    issues: &[ExternalIssue],
) -> Result<HashMap<(String, String), PreloadedIdentity>, Error> {
    let mut by_provider: HashMap<&str, Vec<&str>> = HashMap::new();
    for issue in issues {
        by_provider
            .entry(issue.reference.identity.provider.as_str())
            .or_default()
            .push(issue.reference.identity.id.as_str());
    }
    let mut preloaded = HashMap::new();
    let mut statement = connection.prepare_cached(
        "SELECT i.external_id, i.ticket_id, i.url, i.partition, c.connection_id, o.authority, s.conversation_updated_at \
         FROM json_each(?2) ids \
         JOIN external_identities i ON i.provider = ?1 AND i.external_id = ids.value \
         LEFT JOIN source_connection_tickets c ON c.ticket_id = i.ticket_id \
         LEFT JOIN external_ownership o ON o.ticket_id = i.ticket_id \
         LEFT JOIN source_sync s ON s.ticket_id = i.ticket_id",
    )?;
    for (provider, ids) in by_provider {
        let rows = statement.query_map(params![provider, serde_json::to_string(&ids)?], |row| {
            Ok((
                row.get::<_, String>(0)?,
                PreloadedIdentity {
                    ticket_id: row.get(1)?,
                    url: row.get(2)?,
                    partition: row.get(3)?,
                    affinity: row.get(4)?,
                    authority: row.get(5)?,
                    conversation_updated_at: row.get(6)?,
                },
            ))
        })?;
        for row in rows {
            let (external_id, entry) = row?;
            preloaded.insert((provider.to_owned(), external_id), entry);
        }
    }
    Ok(preloaded)
}

fn apply_conversation_read(
    issue: &ExternalIssue,
    read: Result<Option<Conversation>, SourceError>,
    tracked: &[Tracked],
    gathered: &mut Gathered,
    received_at: &dyn Fn() -> Option<String>,
) -> ControlFlow<()> {
    let identity = &issue.reference.identity;
    let key = (identity.provider.clone(), identity.id.clone());
    match read {
        Ok(Some(mut read)) => {
            // REST timeline closes may omit a reason. Only the latest
            // state event can borrow the issue's currently observed closure.
            // An unreadable time makes the latest event unknown, and
            // offsets must be compared as instants, not text.
            let latest = read
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| {
                    matches!(
                        event.kind,
                        super::ExternalEventKind::Closed(_) | super::ExternalEventKind::Reopened
                    )
                })
                .map(|(index, event)| {
                    chrono::DateTime::parse_from_rfc3339(&event.created_at)
                        .map(|time| (index, time))
                })
                .collect::<Result<Vec<_>, _>>()
                .ok()
                .and_then(|events| events.into_iter().max_by(|a, b| a.1.cmp(&b.1)))
                .map(|(index, _)| index);
            if issue.state.category != StateCategory::Open
                && let Some(index) = latest
                && let Some(event) = read.events.get_mut(index)
                && matches!(event.kind, super::ExternalEventKind::Closed(_))
            {
                if event.kind == super::ExternalEventKind::Closed(StateCategory::Unknown) {
                    event.kind = super::ExternalEventKind::Closed(issue.state.category);
                }
                if event.kind == super::ExternalEventKind::Closed(StateCategory::Duplicate)
                    && event.subject.is_none()
                {
                    event.subject = issue
                        .duplicate_of
                        .as_ref()
                        .map(|target| target.locator.clone());
                }
            }
            gathered.conversations.insert(key, read);
            ControlFlow::Continue(())
        }
        Ok(None) => ControlFlow::Break(()),
        Err(error) => {
            let failure = refresh_failure(&error, &mut gathered.retry_limit, received_at);
            let known = tracked
                .iter()
                .find(|t| t.provider == identity.provider && t.external_id == identity.id)
                .or_else(|| {
                    let transfer = gathered.transfers.get(&key)?;
                    match transfer.origins.as_slice() {
                        [origin] => Some(origin),
                        _ => None,
                    }
                });
            gathered.failures.push(Found {
                scope: FailureScope::Conversation,
                reference: known.map(|t| t.reference.clone()),
                conversation_of: Some(identity.clone()),
                provider: identity.provider.clone(),
                failure: SourceFailure {
                    code: failure.code,
                    message: format!(
                        "comments of {} could not be read: {}",
                        issue.display, failure.message
                    ),
                },
            });
            if error.failure_code().interrupts_source() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }
    }
}

/// Selects the gathered issues whose stored conversation is older than the
/// issue itself. Runs sequentially against SQLite before any connector call.
fn select_eligible_conversations(
    connection: &Connection,
    engine: &Engine,
    source: &super::ConfiguredSource,
    gathered: &Gathered,
    transfers: &RefreshTransfers,
    unverified_github: &HashMap<String, String>,
) -> Result<Vec<usize>, Error> {
    let checked_partitions = gathered
        .configurations
        .get(&source.saved.provider)
        .and_then(Option::as_ref)
        .and_then(|check| check.verified.as_ref())
        .map(|check| check.derived.partitions.as_slice());
    // Another connection's batch may be discarded before apply. Each eligible
    // batch needs a conversation from its own account.
    let mut seen = HashSet::new();
    let mut eligible: Vec<usize> = Vec::new();
    // Bound each read lock and release it before any connector call.
    for (chunk_idx, issues) in gathered.issues.chunks(100).enumerate() {
        let base = chunk_idx * 100;
        let mut collect = |connection: &Connection| {
            let mut routes = RefreshRoutes::new(connection);
            let preloaded = preload_identities(connection, issues)?;
            for (offset, issue) in issues.iter().enumerate() {
                engine.check_refresh_canceled()?;
                let identity = &issue.reference.identity;
                let key = (identity.provider.clone(), identity.id.clone());
                let entry = preloaded.get(&key);
                if transfers.retired.contains(&key)
                    || (transfers.origins_by_destination.contains_key(&key)
                        && !gathered.transfers.contains_key(&key)
                        && entry.is_none())
                    || (entry.is_none()
                        && unverified_identity_match_preloaded(
                            connection,
                            identity,
                            unverified_github,
                        )?
                        .is_some())
                    || !issue_can_refresh_preloaded(
                        &mut routes,
                        issue,
                        entry,
                        &gathered.partitions,
                        Some(&source.saved.id),
                        false,
                        checked_partitions,
                    )?
                    || !seen.insert(&identity.id)
                {
                    continue;
                }
                let needs = match entry {
                    None => true,
                    Some(entry) => conversation::needs_reading_for(
                        entry.authority.as_deref(),
                        entry.conversation_updated_at.as_deref(),
                        &issue.updated_at,
                    ),
                };
                if !needs {
                    continue;
                }
                eligible.push(base + offset);
            }
            Ok(())
        };
        // For one issue, toggling query_only would expire the session's prepared statements.
        if issues.len() == 1 {
            collect(connection)?;
        } else {
            crate::read_scope::run(connection, collect)?;
        }
    }
    Ok(eligible)
}

struct ConversationJob<'a> {
    slot: usize,
    source: &'a super::ConfiguredSource,
    engine: Engine,
    eligible: Vec<usize>,
    batch: Gathered,
}

/// Reads conversations across all eligible connection jobs using a single shared
/// 4-worker pool. Runs `empty_conversations` probes first, probes one non-empty
/// issue per job so source-interrupting failures stop that job before fan-out,
/// and flattens all remaining work across jobs into the shared pool. Results are
/// applied back in deterministic `(job_idx, eligible_pos)` order.
fn fetch_conversations_batch(
    engine: &Engine,
    conv_jobs: &mut [ConversationJob<'_>],
    tracked: &[Tracked],
    received_at: &(dyn Fn() -> Option<String> + Sync),
) -> Result<(), Error> {
    const MAX_WORKERS: usize = 4;
    type ConversationRead = Result<Option<Conversation>, SourceError>;
    type ConversationSlot = std::sync::Mutex<Option<ConversationRead>>;

    let empty_sets: Vec<HashSet<ExternalIdentity>> = if conv_jobs.len() == 1 {
        let job = &conv_jobs[0];
        let refs: Vec<&ExternalRef> = job
            .eligible
            .iter()
            .map(|&idx| &job.batch.issues[idx].reference)
            .collect();
        vec![
            job.engine
                .empty_conversations(&job.source.saved.provider, &refs)?,
        ]
    } else {
        type EmptySlot = std::sync::Mutex<Option<Result<HashSet<ExternalIdentity>, Error>>>;
        let jobs: &[ConversationJob<'_>] = conv_jobs;
        let workers = jobs.len().min(MAX_WORKERS);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let failed = std::sync::atomic::AtomicBool::new(false);
        let slots: Vec<EmptySlot> = (0..jobs.len())
            .map(|_| std::sync::Mutex::new(None))
            .collect();
        let run_empty_worker = || {
            loop {
                if failed.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(job) = jobs.get(index) else {
                    break;
                };
                let refs: Vec<&ExternalRef> = job
                    .eligible
                    .iter()
                    .map(|&idx| &job.batch.issues[idx].reference)
                    .collect();
                let outcome = job
                    .engine
                    .empty_conversations(&job.source.saved.provider, &refs)
                    .map_err(Error::from);
                if outcome.is_err() {
                    failed.store(true, std::sync::atomic::Ordering::Release);
                }
                if let Ok(mut slot) = slots[index].lock() {
                    *slot = Some(outcome);
                }
            }
        };
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for _ in 1..workers {
                handles.push(scope.spawn(run_empty_worker));
            }
            run_empty_worker();
            for handle in handles {
                if handle.join().is_err() {
                    return Err(Error::Source(SourceError::Protocol(
                        "a conversation probe worker stopped".into(),
                    )));
                }
            }
            Ok::<_, Error>(())
        })?;
        let mut sets = Vec::with_capacity(conv_jobs.len());
        for slot in slots {
            let entry = slot
                .into_inner()
                .map_err(|_| {
                    Error::Source(SourceError::Protocol(
                        "a conversation probe worker stopped".into(),
                    ))
                })?
                .ok_or_else(|| {
                    Error::Source(SourceError::Protocol(
                        "a conversation probe worker stopped".into(),
                    ))
                })?;
            sets.push(entry?);
        }
        sets
    };

    let mut results: Vec<Vec<ConversationSlot>> = Vec::with_capacity(conv_jobs.len());
    let mut probes: Vec<(usize, usize, usize)> = Vec::new();
    let mut per_job_rest: Vec<Vec<(usize, usize)>> = Vec::with_capacity(conv_jobs.len());
    for (job_idx, (job, empty)) in conv_jobs.iter().zip(&empty_sets).enumerate() {
        let mut slots = Vec::with_capacity(job.eligible.len());
        let mut probed = false;
        let mut rest = Vec::new();
        for (eligible_pos, &issue_idx) in job.eligible.iter().enumerate() {
            let issue = &job.batch.issues[issue_idx];
            if empty.contains(&issue.reference.identity) {
                slots.push(std::sync::Mutex::new(Some(Ok(Some(
                    super::Conversation::default(),
                )))));
            } else {
                slots.push(std::sync::Mutex::new(None));
                if !probed {
                    probes.push((job_idx, eligible_pos, issue_idx));
                    probed = true;
                } else {
                    rest.push((eligible_pos, issue_idx));
                }
            }
        }
        results.push(slots);
        per_job_rest.push(rest);
    }

    let job_stops: Vec<std::sync::atomic::AtomicBool> = (0..conv_jobs.len())
        .map(|_| std::sync::atomic::AtomicBool::new(false))
        .collect();
    let canceled = std::sync::atomic::AtomicBool::new(false);

    let jobs: &[ConversationJob<'_>] = conv_jobs;
    let run_pool = |work: &[(usize, usize, usize)]| -> Result<(), Error> {
        if work.is_empty() {
            return Ok(());
        }
        if work.len() == 1 {
            let (job_idx, eligible_pos, issue_idx) = work[0];
            if job_stops[job_idx].load(std::sync::atomic::Ordering::Acquire) {
                return Ok(());
            }
            let job = &jobs[job_idx];
            job.engine.check_refresh_canceled()?;
            let issue = &job.batch.issues[issue_idx];
            let read = job.engine.conversation(
                &issue.reference.identity.provider,
                &job.source.saved.config,
                &issue.reference,
            );
            match &read {
                Ok(None) => {
                    job_stops[job_idx].store(true, std::sync::atomic::Ordering::Release);
                }
                Err(SourceError::RefreshCanceled) => {
                    canceled.store(true, std::sync::atomic::Ordering::Release);
                }
                Err(error) if error.failure_code().interrupts_source() => {
                    job_stops[job_idx].store(true, std::sync::atomic::Ordering::Release);
                }
                _ => {}
            }
            if let Ok(mut slot) = results[job_idx][eligible_pos].lock() {
                *slot = Some(read);
            }
            return Ok(());
        }
        let workers = work.len().min(MAX_WORKERS);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let run_worker = || {
            loop {
                if canceled.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(job_idx, eligible_pos, issue_idx)) = work.get(index) else {
                    break;
                };
                if job_stops[job_idx].load(std::sync::atomic::Ordering::Acquire) {
                    continue;
                }
                let job = &jobs[job_idx];
                if job.engine.check_refresh_canceled().is_err() {
                    canceled.store(true, std::sync::atomic::Ordering::Release);
                    break;
                }
                let issue = &job.batch.issues[issue_idx];
                let read = job.engine.conversation(
                    &issue.reference.identity.provider,
                    &job.source.saved.config,
                    &issue.reference,
                );
                match &read {
                    Ok(None) => {
                        job_stops[job_idx].store(true, std::sync::atomic::Ordering::Release);
                    }
                    Err(SourceError::RefreshCanceled) => {
                        canceled.store(true, std::sync::atomic::Ordering::Release);
                    }
                    Err(error) if error.failure_code().interrupts_source() => {
                        job_stops[job_idx].store(true, std::sync::atomic::Ordering::Release);
                    }
                    _ => {}
                }
                if let Ok(mut slot) = results[job_idx][eligible_pos].lock() {
                    *slot = Some(read);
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
                    return Err(Error::Source(SourceError::Protocol(
                        "a conversation refresh worker stopped".into(),
                    )));
                }
            }
            Ok::<_, Error>(())
        })
    };

    run_pool(&probes)?;
    if canceled.load(std::sync::atomic::Ordering::Acquire) {
        engine.check_refresh_canceled()?;
        return Err(SourceError::RefreshCanceled.into());
    }
    let mut remaining: Vec<(usize, usize, usize)> = Vec::new();
    for (job_idx, rest) in per_job_rest.into_iter().enumerate() {
        if job_stops[job_idx].load(std::sync::atomic::Ordering::Acquire) {
            continue;
        }
        for (eligible_pos, issue_idx) in rest {
            remaining.push((job_idx, eligible_pos, issue_idx));
        }
    }
    run_pool(&remaining)?;
    if canceled.load(std::sync::atomic::Ordering::Acquire) {
        engine.check_refresh_canceled()?;
        return Err(SourceError::RefreshCanceled.into());
    }

    for (job, slots) in conv_jobs.iter_mut().zip(results) {
        for (&issue_idx, slot) in job.eligible.iter().zip(slots) {
            let read = slot.into_inner().map_err(|_| {
                Error::Source(SourceError::Protocol(
                    "a conversation refresh worker stopped".into(),
                ))
            })?;
            let Some(read) = read else {
                break;
            };
            let issue = job.batch.issues[issue_idx].clone();
            if apply_conversation_read(&issue, read, tracked, &mut job.batch, received_at)
                .is_break()
            {
                break;
            }
        }
    }
    Ok(())
}

/// The route is checked again inside the write, after a possible removal or
/// another connection's discovery. A removed ticket can only be claimed by
/// actual discovery under the connection's current covering rules.
fn issue_can_refresh_preloaded(
    routes: &mut RefreshRoutes<'_>,
    issue: &ExternalIssue,
    preloaded: Option<&PreloadedIdentity>,
    discovery: &HashMap<(String, String), String>,
    source_id: Option<&str>,
    replaced_config: bool,
    checked_partitions: Option<&[String]>,
) -> Result<bool, Error> {
    let connection = routes.connection;
    let reference = &issue.reference;
    let identity = &reference.identity;
    let Some(entry) = preloaded else {
        return Ok(!replaced_config);
    };
    if !super::legacy_issue_origin_matches(&identity.provider, &entry.url, &issue.url) {
        tracing::warn!(
            source_id = source_id.unwrap_or_default(),
            error_kind = "identity_conflict",
            "source issue identity belongs to a different site"
        );
        return Ok(false);
    }
    let removed = routes.is_removed(&entry.ticket_id)?;
    let discovered = discovery.contains_key(&(identity.provider.clone(), identity.id.clone()));
    if !replaced_config && discovered && (removed || entry.affinity.is_none()) {
        if let Some(partitions) = checked_partitions {
            return Ok(partitions.contains(&reference.partition));
        }
        return Ok(source_id
            .map(|id| super::configured_source(connection, id))
            .transpose()?
            .flatten()
            .is_some_and(|source| {
                source.saved.provider == identity.provider
                    && source.derived.partitions.contains(&reference.partition)
            }));
    }
    if removed {
        return Ok(false);
    }
    Ok(routes
        .selected_with_affinity(
            &entry.ticket_id,
            entry.affinity.as_deref(),
            &identity.provider,
            entry.partition.as_deref().unwrap_or(&reference.partition),
        )?
        .as_deref()
        == source_id)
}

impl Workspace {
    fn apply_refresh(
        &mut self,
        engine: &Engine,
        mut gathered: Gathered,
        attempt: RefreshAttempt<'_>,
        tracked: &[Tracked],
        source_id: Option<&str>,
        transfers: &RefreshTransfers,
    ) -> Result<(RefreshReport, HashSet<String>), Error> {
        let now = attempt.started_at;
        let tracked_identities: HashSet<_> = tracked
            .iter()
            .map(|ticket| (ticket.provider.as_str(), ticket.external_id.as_str()))
            .collect();
        crate::write_scope::run(&self.connection, |transaction| {
            // Configuration can change while the connector is on the network.
            // Re-read it under the same write lock as the results: old discovery
            // cannot import new tickets or describe the rules saved afterwards.
            let mut replaced = HashSet::new();
            for (provider, checked) in &gathered.configurations {
                let current = source_id
                    .map(|id| super::configured_source(transaction, id))
                    .transpose()?
                    .flatten();
                if current.as_ref().map(|source| &source.revision)
                    != checked.as_ref().map(|check| &check.revision)
                {
                    replaced.insert(provider.clone());
                    continue;
                }
                if let (Some(current), Some(verified)) = (
                    current,
                    checked.as_ref().and_then(|check| check.verified.as_ref()),
                ) {
                    if let Err(error) =
                        super::record_verified_account(transaction, &current, &verified.connection)
                    {
                        let source = match error {
                            Error::Source(
                                source @ (SourceError::Unauthenticated(_)
                                | SourceError::InvalidConfiguration(_)),
                            ) => source,
                            error => return Err(error),
                        };
                        let failure = failure_of(&source);
                        if let Some(run) = gathered
                            .runs
                            .iter_mut()
                            .find(|run| &run.provider == provider)
                        {
                            run.failure = Some(failure.clone());
                            freshness::record_run(transaction, run, &HashSet::new(), attempt)?;
                        }
                        return Ok((
                            RefreshReport {
                                imported: Vec::new(),
                                updated: Vec::new(),
                                unchanged: 0,
                                failures: vec![RefreshFailure {
                                    scope: FailureScope::Source,
                                    provider: provider.clone(),
                                    connection_id: source_id.map(str::to_owned),
                                    reference: None,
                                    code: failure.code,
                                    message: failure.message,
                                    retry_after_secs: None,
                                }],
                                refreshed_at: now.to_owned(),
                            },
                            HashSet::new(),
                        ));
                    }
                    if configured_storage::is_internal_job(&current.saved.id) {
                        continue;
                    }
                    let derived = &verified.derived;
                    let changed = configured_storage::save_derived_check(
                        transaction,
                        &current.saved.id,
                        derived,
                        now,
                        &verified.connection.account,
                    )?;
                    if !super::same_discovery(&current.derived, derived) {
                        if changed != 0 {
                            super::clear_discovery_matches(transaction, &current)?;
                        } else {
                            // A newer check already established different discovery rules.
                            replaced.insert(provider.clone());
                        }
                    }
                }
            }
            let mut routes = RefreshRoutes::new(transaction);
            let (mut preloaded, mut preloaded_existing) =
                preload_apply_identities(transaction, &gathered.issues)?;
            let unverified_github = preload_unverified_github_identities(transaction)?;
            let mut consumed_existing: HashSet<(String, String)> = HashSet::new();
            let descriptions = super::cached_descriptions(
                transaction,
                gathered
                    .issues
                    .iter()
                    .map(|issue| issue.reference.identity.provider.as_str()),
            )?;
            let mut applied = Applied {
                cache: RefreshWriteCache::load(transaction)?,
                ..Applied::default()
            };
            // Workspace events: what a source brings in is logged with actor `sync`, and a
            // first import logs nothing. That is every issue new to this Workspace that
            // comes from a part of its source no run has read
            // yet under the discovery rules it is read with now: the backlog of a new
            // source, of a repository added to one, or shown by a loosened filter is not
            // news. An issue that arrives in the same refresh as such a change cannot be
            // told from that backlog and is silent too. A part counts as read once a
            // successful run read it, so a first read
            // that fails partway, or that skips a repository it cannot see, stays silent
            // for it the next time too. Changes to tickets already here, and issues that
            // arrive in a part already read, log as `sync`. The write scope folds the
            // events of an imported ticket into its one `ticket.created`.
            let own_actor = crate::events::actor(transaction)?;
            let mut current_actor = own_actor;
            let mut read_before: HashMap<String, HashSet<String>> = HashMap::new();
            for provider in gathered
                .issues
                .iter()
                .map(|issue| &issue.reference.identity.provider)
                .chain(gathered.runs.iter().map(|run| &run.provider))
            {
                if !read_before.contains_key(provider.as_str()) {
                    let read = freshness::read_partitions(
                        transaction,
                        source_id.unwrap_or(provider),
                        gathered.imported_partitions.get(provider),
                    )?;
                    read_before.insert(provider.clone(), read);
                }
            }
            let mut stale_membership = HashSet::new();
            for issue in &gathered.issues {
                let key = (
                    issue.reference.identity.provider.clone(),
                    issue.reference.identity.id.clone(),
                );
                if transfers.retired.contains(&key) {
                    stale_membership.insert(key.0.clone());
                    continue;
                }
                let replaced_config = replaced.contains(&key.0);
                let (issue, followed_transfer) = if let Some(transfer) =
                    gathered.transfers.get(&key)
                {
                    let claimed = transfers
                        .origins_by_destination
                        .get(&key)
                        .map_or(&[][..], Vec::as_slice);
                    if !replaced_config
                        && apply_transfer(
                            transaction,
                            claimed,
                            issue,
                            now,
                            source_id,
                            &mut gathered.failures,
                        )?
                    {
                        for origin in claimed {
                            routes.clear_removed(&origin.ticket_id);
                        }
                        preloaded.remove(&key);
                        preloaded_existing.remove(&key);
                        (issue, true)
                    } else if let Some(independent) = &transfer.independent
                        && let Some(owner) =
                            ticket_for_identity(transaction, &independent.reference.identity)?
                        && transfer
                            .origins
                            .iter()
                            .all(|origin| origin.ticket_id != owner)
                    {
                        (independent, false)
                    } else {
                        stale_membership.insert(key.0.clone());
                        continue;
                    }
                } else {
                    let already_tracked =
                        tracked_identities.contains(&(key.0.as_str(), key.1.as_str()));
                    if (already_tracked
                        || replaced_config
                        || transfers.origins_by_destination.contains_key(&key))
                        && !preloaded.contains_key(&key)
                    {
                        if already_tracked || transfers.origins_by_destination.contains_key(&key) {
                            stale_membership.insert(key.0.clone());
                        }
                        continue;
                    }
                    (issue, false)
                };
                let preloaded_entry = if followed_transfer {
                    None
                } else {
                    preloaded.get(&key)
                };
                // The transfer write has already verified the old route. Its
                // new identity and its new location must be applied together.
                if !followed_transfer
                    && !issue_can_refresh_preloaded(
                        &mut routes,
                        issue,
                        preloaded_entry,
                        &gathered.partitions,
                        source_id,
                        replaced_config,
                        None,
                    )?
                {
                    continue;
                }
                if !followed_transfer
                    && preloaded_entry.is_none()
                    && provider_refresh::hold_unverified_identity(
                        transaction,
                        issue,
                        gathered.partitions.get(&key),
                        &mut gathered.runs,
                        &mut gathered.failures,
                        &unverified_github,
                    )?
                {
                    continue;
                }
                // Only discovery brings in an issue that is not here yet.
                let first_import = !followed_transfer
                    && preloaded_entry.is_none()
                    && gathered.partitions.get(&key).is_some_and(|part| {
                        !read_before
                            .get(key.0.as_str())
                            .is_some_and(|read| read.contains(part))
                    });
                let target_actor = Some(if first_import {
                    crate::events::Acting::Silent
                } else {
                    crate::events::Acting::Sync
                });
                if current_actor != target_actor {
                    crate::events::set_actor(transaction, target_actor)?;
                    current_actor = target_actor;
                }
                let presentation = descriptions.get(key.0.as_str()).map(|description| {
                    (
                        description.descriptor.name.as_str(),
                        description.presentation.icon_svg.as_deref(),
                    )
                });
                let issue_key = (
                    issue.reference.identity.provider.clone(),
                    issue.reference.identity.id.clone(),
                );
                let first_visit = consumed_existing.insert(issue_key.clone());
                let existing = if followed_transfer || issue_key != key || !first_visit {
                    load_existing(transaction, &issue.reference.identity)?
                } else {
                    preloaded_existing.remove(&issue_key)
                };
                let accepted = apply_issue(
                    transaction,
                    engine,
                    IssueApply {
                        issue,
                        existing,
                        read: gathered.conversations.get(&key),
                        presentation,
                    },
                    attempt,
                    &mut applied,
                )?;
                if let Some(source_id) = source_id
                    && !replaced_config
                    && gathered.partitions.contains_key(&key)
                    && let Some(ticket_id) = &accepted
                {
                    super::bind_ticket(transaction, ticket_id, source_id)?;
                    routes.clear_removed(ticket_id);
                }
                if let Some(ticket_id) = accepted
                    && !preloaded.contains_key(&key)
                {
                    preloaded.insert(
                        key,
                        PreloadedIdentity {
                            ticket_id,
                            url: issue.url.clone(),
                            partition: Some(issue.reference.partition.clone()),
                            affinity: source_id
                                .filter(|id| !configured_storage::is_internal_job(id))
                                .map(str::to_owned),
                            authority: Some("external".into()),
                            conversation_updated_at: None,
                        },
                    );
                }
            }
            if current_actor != own_actor {
                crate::events::set_actor(transaction, own_actor)?;
            }
            for DiscoveryMembership {
                provider,
                site,
                seen,
            } in &gathered.discovery
            {
                if replaced.contains(provider) || stale_membership.contains(provider) {
                    continue;
                }
                let mut statement = transaction.prepare_cached(
                    "SELECT i.ticket_id, i.external_id, i.locator, i.partition, s.discovery_matches \
                     FROM external_identities i \
                     JOIN external_ownership o ON o.ticket_id = i.ticket_id \
                     JOIN source_sync s ON s.ticket_id = i.ticket_id \
                     WHERE i.provider = ?1 AND o.authority = 'external'",
                )?;
                let identities = statement
                    .query_map([provider], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Option<String>>(3)?,
                            row.get::<_, Option<bool>>(4)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                for (id, external_id, locator, part, current_matches) in identities {
                    let matches = seen.contains(&external_id);
                    if current_matches == Some(matches) {
                        continue;
                    }
                    if !provider_refresh::discovery_can_update(
                        provider,
                        site.as_deref(),
                        &external_id,
                    ) {
                        continue;
                    }
                    let part = part
                        .or_else(|| {
                            super::legacy_reference_partition(provider, &external_id, &locator)
                        })
                        .unwrap_or_default();
                    if routes.selected(&id, provider, &part)?.as_deref() != source_id {
                        continue;
                    }
                    if !attempt_permitted(transaction, &id, attempt)? {
                        continue;
                    }
                    transaction
                        .prepare_cached(
                            "UPDATE source_sync SET discovery_matches = ?2 \
                             WHERE ticket_id = ?1 AND discovery_matches IS NOT ?2",
                        )?
                        .execute(params![id, matches])?;
                }
            }
            let by_reference: HashMap<&str, &Tracked> =
                tracked.iter().map(|t| (t.reference.as_str(), t)).collect();
            let mut failures = Vec::new();
            for found in &gathered.failures {
                if replaced.contains(&found.provider) {
                    continue;
                }
                let ticket = found.reference.as_deref().and_then(|r| by_reference.get(r));
                if let Some(ticket) = ticket
                    && found.scope != FailureScope::Partition
                {
                    if let Some(identity) = &found.conversation_of
                        && ticket_for_identity(transaction, identity)?.as_deref()
                            != Some(ticket.ticket_id.as_str())
                    {
                        continue;
                    }
                    if found.conversation_of.is_none()
                        && ticket_for_identity(
                            transaction,
                            &ExternalIdentity {
                                provider: ticket.provider.clone(),
                                id: ticket.external_id.clone(),
                            },
                        )?
                        .as_deref()
                            != Some(ticket.ticket_id.as_str())
                    {
                        // A transfer or a host reconciliation made this observation stale.
                        continue;
                    }
                    if routes
                        .selected(&ticket.ticket_id, &ticket.provider, &ticket.partition)?
                        .as_deref()
                        != source_id
                    {
                        continue;
                    }
                    match found.scope {
                        FailureScope::Conversation => {
                            if attempt_permitted(transaction, &ticket.ticket_id, attempt)? {
                                transaction.execute(
                                    "UPDATE source_sync SET conversation_error_code = ?2, conversation_error_message = ?3 \
                                     WHERE ticket_id = ?1 \
                                     AND EXISTS (SELECT 1 FROM external_ownership WHERE ticket_id = ?1 AND authority = 'external')",
                                    params![ticket.ticket_id, found.failure.code, found.failure.message],
                                )?;
                            }
                        }
                        FailureScope::Ticket | FailureScope::Source => {
                            // Truthful freshness: the attempt and its error are recorded,
                            // the last successful refresh and saved content are not touched.
                            // An attempt older than the newest recorded observation records nothing.
                            if attempt_permitted(transaction, &ticket.ticket_id, attempt)? {
                                if FailureCode::parse(&found.failure.code)
                                    .is_some_and(FailureCode::is_unavailable)
                                {
                                    let first: bool = transaction.query_row(
                                        "SELECT failing_since IS NULL \
                                         AND EXISTS (SELECT 1 FROM external_ownership WHERE ticket_id = ?1 AND authority = 'external') \
                                         FROM source_sync WHERE ticket_id = ?1",
                                        params![ticket.ticket_id],
                                        |row| row.get(0),
                                    )?;
                                    if first {
                                        history::record(
                                            transaction,
                                            &ticket.ticket_id,
                                            "source_unavailable",
                                            "",
                                            &found.failure.code,
                                            Some(&found.provider),
                                        )?;
                                    }
                                }
                                let updated = transaction.execute(
                                    "UPDATE source_sync SET last_attempt_at = ?2, last_error_code = ?3, last_error_message = ?4, \
                                     failing_since = COALESCE(failing_since, ?2) WHERE ticket_id = ?1 \
                                     AND EXISTS (SELECT 1 FROM external_ownership WHERE ticket_id = ?1 AND authority = 'external')",
                                    params![ticket.ticket_id, now, found.failure.code, found.failure.message],
                                )?;
                                if updated != 0 {
                                    applied.recorded.insert(ticket.ticket_id.clone());
                                }
                            }
                        }
                        FailureScope::Partition => {}
                    }
                }
                failures.push(RefreshFailure {
                    provider: found.provider.clone(),
                    connection_id: source_id.map(str::to_owned),
                    reference: found.reference.clone(),
                    code: found.failure.code.clone(),
                    message: found.failure.message.clone(),
                    retry_after_secs: (found.failure.code == FailureCode::RateLimited.as_str())
                        .then(|| gathered.retry_limit.as_ref().map(|hold| hold.seconds))
                        .flatten(),
                    scope: found.scope,
                });
            }
            for run in &gathered.runs {
                if replaced.contains(&run.provider) {
                    continue;
                }
                let none = HashSet::new();
                let read = read_before.get(run.provider.as_str()).unwrap_or(&none);
                freshness::record_run(transaction, run, read, attempt)?;
            }
            if let (Some(id), Some(hold)) = (source_id, gathered.retry_limit.as_ref())
                && replaced.is_empty()
            {
                freshness::record_hold(transaction, id, hold, now)?;
            }
            Ok((
                RefreshReport {
                    imported: applied.imported,
                    updated: applied.updated,
                    unchanged: applied.unchanged,
                    failures,
                    refreshed_at: now.to_owned(),
                },
                applied.recorded,
            ))
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct RefreshAttempt<'a> {
    pub(super) seq: i64,
    pub(super) started_at: &'a str,
    pub(super) explicit_clock: bool,
}

fn reserve_refresh_attempt(
    connection: &Connection,
    explicit_now: Option<&str>,
) -> Result<(i64, String, bool), Error> {
    let (seq, db_now): (i64, String) = connection.query_row(
        "UPDATE source_refresh_counter SET next_seq = next_seq + 1 WHERE id = 1 \
         RETURNING next_seq, strftime('%Y-%m-%dT%H:%M:%fZ','now')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(match explicit_now {
        Some(explicit) => (seq, explicit.to_owned(), true),
        None => (seq, db_now, false),
    })
}

fn stored_attempt_seq(connection: &Connection, ticket_id: &str) -> Result<Option<i64>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT last_attempt_seq FROM source_refresh_observations WHERE ticket_id = ?1",
        )?
        .query_row([ticket_id], |row| row.get(0))
        .optional()?)
}

fn attempt_permitted_for(
    stored_seq: Option<i64>,
    last_attempt: Option<&str>,
    last_refreshed: Option<&str>,
    attempt: RefreshAttempt<'_>,
) -> bool {
    if stored_seq.is_some_and(|recorded| attempt.seq <= recorded) {
        return false;
    }
    if (attempt.explicit_clock || stored_seq.is_none())
        && (last_attempt.is_some_and(|recorded| older_observation(attempt.started_at, recorded))
            || last_refreshed
                .is_some_and(|recorded| older_observation(attempt.started_at, recorded)))
    {
        return false;
    }
    true
}

fn attempt_permitted(
    connection: &Connection,
    ticket_id: &str,
    attempt: RefreshAttempt<'_>,
) -> Result<bool, Error> {
    let stored_seq = stored_attempt_seq(connection, ticket_id)?;
    if stored_seq.is_some_and(|recorded| attempt.seq <= recorded) {
        return Ok(false);
    }
    if attempt.explicit_clock || stored_seq.is_none() {
        let times: Option<(Option<String>, Option<String>)> = connection
            .prepare_cached(
                "SELECT last_attempt_at, last_refreshed_at FROM source_sync WHERE ticket_id = ?1",
            )?
            .query_row([ticket_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        if let Some((last_attempt, last_refreshed)) = times {
            return Ok(attempt_permitted_for(
                stored_seq,
                last_attempt.as_deref(),
                last_refreshed.as_deref(),
                attempt,
            ));
        }
    }
    Ok(true)
}

fn record_attempt_seq(connection: &Connection, ticket_id: &str, seq: i64) -> Result<(), Error> {
    connection
        .prepare_cached(
            "INSERT INTO source_refresh_observations (ticket_id, last_attempt_seq) \
             VALUES (?1, ?2) \
             ON CONFLICT(ticket_id) DO UPDATE SET last_attempt_seq = excluded.last_attempt_seq \
             WHERE source_refresh_observations.last_attempt_seq < excluded.last_attempt_seq",
        )?
        .execute(params![ticket_id, seq])?;
    Ok(())
}

pub(super) fn older_observation(incoming: &str, saved: &str) -> bool {
    match (
        chrono::DateTime::parse_from_rfc3339(incoming),
        chrono::DateTime::parse_from_rfc3339(saved),
    ) {
        (Ok(incoming), Ok(saved)) => incoming < saved,
        (Err(_), Ok(_)) => true,
        (Ok(_), Err(_)) => false,
        (Err(_), Err(_)) => !saved.is_empty() && incoming < saved,
    }
}

struct AttemptObservation {
    last_attempt_seq: Option<i64>,
    last_attempt_at: Option<String>,
    last_refreshed_at: Option<String>,
}

/// A tracked ticket as the refresh write reads it back.
struct Existing {
    id: String,
    reference: String,
    title: String,
    body: String,
    status: Status,
    authority: Option<String>,
    locator: String,
    partition: Option<String>,
    display: String,
    url: String,
    repository: Option<String>,
    provider_name: Option<String>,
    provider_icon_svg: Option<String>,
    state_category: Option<String>,
    state_name: Option<String>,
    /// The source's own update time of the issue last applied.
    updated_at: String,
    observation: Option<AttemptObservation>,
}

struct IssueApply<'a> {
    issue: &'a ExternalIssue,
    existing: Option<Existing>,
    read: Option<&'a Conversation>,
    presentation: Option<(&'a str, Option<&'a str>)>,
}

fn load_existing(
    connection: &Connection,
    identity: &ExternalIdentity,
) -> Result<Option<Existing>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT t.id, t.reference, t.title, t.body, t.status, o.authority, i.locator, i.display, i.url, \
                    s.state_category, s.state_name, \
                    COALESCE(s.external_updated_at, ''), i.partition, i.repository, \
                    i.provider_name, i.provider_icon_svg \
             FROM external_identities i \
             JOIN tickets t ON t.id = i.ticket_id \
             LEFT JOIN external_ownership o ON o.ticket_id = i.ticket_id \
             LEFT JOIN source_sync s ON s.ticket_id = i.ticket_id \
             WHERE i.provider = ?1 AND i.external_id = ?2",
        )?
        .query_row(params![identity.provider, identity.id], |row| {
            let status: String = row.get(4)?;
            Ok(Existing {
                id: row.get(0)?,
                reference: row.get(1)?,
                title: row.get(2)?,
                body: row.get(3)?,
                status: status.parse().map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        4,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?,
                authority: row.get(5)?,
                locator: row.get(6)?,
                display: row.get(7)?,
                url: row.get(8)?,
                state_category: row.get(9)?,
                state_name: row.get(10)?,
                updated_at: row.get(11)?,
                partition: row.get(12)?,
                repository: row.get(13)?,
                provider_name: row.get(14)?,
                provider_icon_svg: row.get(15)?,
                observation: None,
            })
        })
        .optional()?)
}

/// Applies one observed issue and returns the ticket ID if the read was accepted.
fn apply_issue(
    connection: &Connection,
    engine: &Engine,
    item: IssueApply<'_>,
    attempt: RefreshAttempt<'_>,
    applied: &mut Applied,
) -> Result<Option<String>, Error> {
    let IssueApply {
        issue,
        existing,
        read,
        presentation,
    } = item;
    let now = attempt.started_at;
    let identity = &issue.reference.identity;
    // A provider's title may hold line breaks or run very long; the ticket keeps the
    // same one-line, bounded title a person could write (see `imported_title`).
    let imported = crate::ticket_change::imported_title(&issue.title);
    let title = match imported.as_str() {
        "" => issue.display.as_str(),
        title => title,
    };
    let category = issue.state.category;
    match existing {
        None => {
            if applied.cache.has_open_attempts(&identity.provider)
                && super::publication::awaited_by_open_attempt(connection, engine, issue)?
            {
                return Ok(None);
            }
            let status = status_for(None, category, Status::Todo);
            let id = Uuid::new_v4().to_string();
            let reference = crate::device::issue_reference(connection)?;
            let project_id = match issue.repository.as_deref() {
                Some(repository) => applied.cache.active_project_id(connection, repository)?,
                None => None,
            };
            let project_status =
                applied
                    .cache
                    .default_status_of(connection, project_id.as_deref(), status)?;
            connection
                .prepare_cached(
                    "INSERT INTO tickets (id, reference, title, status, body, project_id, project_status_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )?
                .execute(params![
                    id,
                    reference,
                    title,
                    status.to_string(),
                    issue.body,
                    project_id,
                    project_status
                ])?;
            crate::document_links::index_external_body(connection, &id, &issue.body)?;
            link_with_presentation(
                connection,
                &id,
                issue,
                Origin::Imported,
                now,
                presentation,
                read.map(|_| issue.updated_at.as_str()),
            )?;
            applied.recorded.insert(id.clone());
            history::record(
                connection,
                &id,
                "source_import",
                &status.to_string(),
                &issue.display,
                Some(&issue.reference.identity.provider),
            )?;
            if let Some(project_id) = project_id.as_deref() {
                history::record(
                    connection,
                    &id,
                    "project",
                    "",
                    project_id,
                    Some(&identity.provider),
                )?;
            }
            if status == Status::Duplicate {
                set_duplicate_target(connection, &id, issue)?;
            }
            if let Some(read) = read {
                conversation::store_entries(connection, &id, read, true)?;
            }
            applied.imported.push(reference);
            Ok(Some(id))
        }
        // Taken over (or otherwise local): the identity is remembered so discovery
        // neither creates another ticket nor resumes synchronization.
        Some(Existing { authority, .. }) if authority.as_deref() != Some("external") => Ok(None),
        Some(Existing {
            id,
            reference,
            title: old_title,
            body: old_body,
            status,
            locator,
            partition,
            display,
            url,
            repository,
            provider_name,
            provider_icon_svg,
            state_category,
            state_name,
            updated_at,
            observation,
            ..
        }) => {
            // An overlapping run can deliver an observation older than one already
            // applied (the slower of two refreshes). Confirmed source state never
            // moves backwards, and an old observation confirms nothing now.
            let permitted = match observation {
                Some(obs) if !applied.recorded.contains(&id) => attempt_permitted_for(
                    obs.last_attempt_seq,
                    obs.last_attempt_at.as_deref(),
                    obs.last_refreshed_at.as_deref(),
                    attempt,
                ),
                _ => attempt_permitted(connection, &id, attempt)?,
            };
            if older_observation(&issue.updated_at, &updated_at) || !permitted {
                return Ok(None);
            }
            let previous = state_category.as_deref().map(StateCategory::parse);
            let next = status_for(previous, category, status);
            let mut changed = false;
            if old_title != title || old_body != issue.body {
                connection
                    .prepare_cached("UPDATE tickets SET title = ?2, body = ?3 WHERE id = ?1")?
                    .execute(params![id, title, issue.body])?;
                crate::document_links::index_external_body(connection, &id, &issue.body)?;
                changed = true;
            }
            if next != status {
                if status == Status::Duplicate {
                    duplicates::clear(connection, &id, Some(&identity.provider))?;
                }
                write_status(connection, &id, status, next, &identity.provider)?;
                changed = true;
            }
            // The source may name a different canonical issue, or withdraw it, while
            // the issue stays a duplicate.
            if next == Status::Duplicate && set_duplicate_target(connection, &id, issue)? {
                changed = true;
            }
            changed |= previous != Some(category) || state_name != issue.state.name;
            let same_location = locator == issue.reference.locator && url == issue.url;
            let observed_repository = issue.repository.as_deref().or({
                if same_location {
                    repository.as_deref()
                } else {
                    None
                }
            });
            let identity_changed = !same_location
                || display != issue.display
                || repository.as_deref() != observed_repository;
            if identity_changed || partition.as_deref() != Some(&issue.reference.partition) {
                connection
                    .prepare_cached(
                        "UPDATE external_identities SET locator = ?2, display = ?3, url = ?4, partition = ?5, repository = ?6 WHERE ticket_id = ?1",
                    )?
                    .execute(params![
                        id,
                        issue.reference.locator,
                        issue.display,
                        issue.url,
                        issue.reference.partition,
                        observed_repository
                    ])?;
                changed |= identity_changed;
            }
            // Who opened the issue and when is provenance, not a change to the
            // ticket; it also fills tickets tracked before it was stored.
            let (author, created_at) = opening(issue);
            let sync_sql = if read.is_some() {
                "UPDATE source_sync SET state_category = ?2, state_name = ?3, external_updated_at = ?4, \
                 last_refreshed_at = ?5, last_attempt_at = ?5, last_error_code = NULL, last_error_message = NULL, failing_since = NULL, \
                 external_author = COALESCE(?6, external_author), external_created_at = COALESCE(?7, external_created_at), \
                 conversation_updated_at = ?4, conversation_error_code = NULL, conversation_error_message = NULL \
                 WHERE ticket_id = ?1"
            } else {
                "UPDATE source_sync SET state_category = ?2, state_name = ?3, external_updated_at = ?4, \
                 last_refreshed_at = ?5, last_attempt_at = ?5, last_error_code = NULL, last_error_message = NULL, failing_since = NULL, \
                 external_author = COALESCE(?6, external_author), external_created_at = COALESCE(?7, external_created_at) \
                 WHERE ticket_id = ?1"
            };
            connection.prepare_cached(sync_sql)?.execute(params![
                id,
                category.as_str(),
                issue.state.name,
                issue.updated_at,
                now,
                author,
                created_at
            ])?;
            applied.recorded.insert(id.clone());
            if let Some((name, icon)) = presentation {
                let wanted_name = super::ticket_provider_name(Some(name));
                let wanted_icon = super::ticket_provider_icon(icon);
                if provider_name.as_deref() != wanted_name
                    || provider_icon_svg.as_deref() != wanted_icon
                {
                    super::store_ticket_presentation(connection, &id, Some(name), icon)?;
                }
            }
            if let Some(read) = read {
                changed |= conversation::store_entries(connection, &id, read, false)?;
            }
            if changed {
                applied.updated.push(reference);
            } else {
                applied.unchanged += 1;
            }
            Ok(Some(id))
        }
    }
}

/// Records the canonical issue of an externally closed duplicate, with a history
/// row whenever what is shown changes. It never invents a local link.
///
/// - A named target replaces the stored one (a target naming the issue itself is
///   not a canonical issue and counts as unnamed).
/// - A definite withdrawal clears it to an explicit unknown.
/// - A missing answer (a failed lookup, lost access) keeps the last known target
///   and marks it `last_known`, so it is never shown as confirmed.
///
/// Returns whether the stored target changed.
fn set_duplicate_target(
    connection: &Connection,
    id: &str,
    issue: &ExternalIssue,
) -> Result<bool, Error> {
    type Stored = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
    );
    let named = issue
        .duplicate_of
        .as_ref()
        .filter(|target| target.identity != issue.reference.identity);
    let stored: Option<Stored> = connection
        .prepare_cached(
            "SELECT provider, external_id, locator, url, last_known FROM external_duplicate_targets WHERE ticket_id = ?1",
        )?
        .query_row([id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .optional()?;
    let stored_display = stored
        .as_ref()
        .and_then(|(_, _, locator, _, _)| locator.clone())
        .unwrap_or_default();
    let record = |to: &str| {
        history::record(
            connection,
            id,
            "external_duplicate",
            &stored_display,
            to,
            Some(&issue.reference.identity.provider),
        )
    };
    match (named, issue.duplicate_withdrawn) {
        (Some(target), _) => {
            let wanted: Stored = (
                Some(target.identity.provider.clone()),
                Some(target.identity.id.clone()),
                Some(target.locator.clone()),
                issue.duplicate_of_url.clone(),
                false,
            );
            if stored.as_ref() == Some(&wanted) {
                return Ok(false);
            }
            connection
                .prepare_cached(
                    "INSERT INTO external_duplicate_targets (ticket_id, provider, external_id, locator, display, url, last_known) \
                     VALUES (?1, ?2, ?3, ?4, ?4, ?5, 0) \
                     ON CONFLICT(ticket_id) DO UPDATE SET provider = excluded.provider, external_id = excluded.external_id, locator = excluded.locator, display = excluded.display, url = excluded.url, last_known = 0",
                )?
                .execute(params![
                    id,
                    target.identity.provider,
                    target.identity.id,
                    target.locator,
                    issue.duplicate_of_url
                ])?;
            if stored_display != target.locator {
                record(&target.locator)?;
            }
            Ok(true)
        }
        (None, true) => {
            if matches!(&stored, Some((None, None, ..))) {
                return Ok(false);
            }
            connection
                .prepare_cached(
                    "INSERT INTO external_duplicate_targets (ticket_id) VALUES (?1) \
                     ON CONFLICT(ticket_id) DO UPDATE SET provider = NULL, external_id = NULL, locator = NULL, display = NULL, url = NULL, last_known = 0",
                )?
                .execute([id])?;
            if !stored_display.is_empty() {
                record("")?;
            }
            Ok(true)
        }
        (None, false) => match stored {
            None => {
                connection
                    .prepare_cached(
                        "INSERT INTO external_duplicate_targets (ticket_id) VALUES (?1)",
                    )?
                    .execute([id])?;
                Ok(true)
            }
            // A named target we hold stays, now flagged as not re-confirmed.
            Some((Some(_), Some(_), _, _, false)) => {
                connection
                    .prepare_cached(
                        "UPDATE external_duplicate_targets SET last_known = 1 WHERE ticket_id = ?1",
                    )?
                    .execute([id])?;
                Ok(true)
            }
            Some(_) => Ok(false),
        },
    }
}

/// The status a source's change gives a ticket: the default of the kind.
fn write_status(
    connection: &Connection,
    ticket_id: &str,
    from: Status,
    to: Status,
    provider: &str,
) -> Result<(), Error> {
    let (_, before) = statuses::of_ticket(connection, ticket_id)?;
    statuses::write_kind(connection, ticket_id, to)?;
    let (_, after) = statuses::of_ticket(connection, ticket_id)?;
    history::record_source_status(
        connection,
        ticket_id,
        &from.to_string(),
        &to.to_string(),
        provider,
    )?;
    history::set_status_ids(connection, ticket_id, before.as_deref(), after.as_deref())
}

/// Applies the closure of an issue that was already closed when it was linked
/// (a resolved publication attached after the fact): the status it implies, and
/// the canonical target of a duplicate, with the same history a refresh writes.
pub(crate) fn map_closure(
    connection: &Connection,
    ticket_id: &str,
    issue: &ExternalIssue,
) -> Result<(), Error> {
    let current: String = connection.query_row(
        "SELECT status FROM tickets WHERE id = ?1",
        [ticket_id],
        |row| row.get(0),
    )?;
    let current: Status = current.parse().map_err(|error: std::io::Error| {
        Error::Database(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(error),
        ))
    })?;
    let next = status_for(Some(StateCategory::Open), issue.state.category, current);
    if next == current {
        return Ok(());
    }
    write_status(
        connection,
        ticket_id,
        current,
        next,
        &issue.reference.identity.provider,
    )?;
    if next == Status::Duplicate {
        set_duplicate_target(connection, ticket_id, issue)?;
    }
    Ok(())
}

/// Gives `ticket_id` its external identity, external ownership and first sync
/// state in one step. Import uses it; publication (a ticket gaining authority
/// from a confirmed external issue) uses it with [`Origin::Published`].
pub(crate) fn link(
    connection: &Connection,
    ticket_id: &str,
    issue: &ExternalIssue,
    origin: Origin,
    now: &str,
) -> Result<(), Error> {
    let description = super::cached_description(connection, &issue.reference.identity.provider)?;
    let presentation = description.as_deref().map(|description| {
        (
            description.descriptor.name.as_str(),
            description.presentation.icon_svg.as_deref(),
        )
    });
    link_with_presentation(
        connection,
        ticket_id,
        issue,
        origin,
        now,
        presentation,
        None,
    )
}

fn link_with_presentation(
    connection: &Connection,
    ticket_id: &str,
    issue: &ExternalIssue,
    origin: Origin,
    now: &str,
    presentation: Option<(&str, Option<&str>)>,
    conversation_updated_at: Option<&str>,
) -> Result<(), Error> {
    let identity = &issue.reference.identity;
    let category = issue.state.category;
    let (provider_name, provider_icon_svg) = match presentation {
        Some((name, icon)) => (
            super::ticket_provider_name(Some(name)),
            super::ticket_provider_icon(icon),
        ),
        None => (None, None),
    };
    connection
        .prepare_cached(
            "INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin, linked_at, partition, repository, provider_name, provider_icon_svg) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?
        .execute(params![
            ticket_id,
            identity.provider,
            identity.id,
            issue.reference.locator,
            issue.display,
            issue.url,
            match origin {
                Origin::Imported => "imported",
                Origin::Published => "published",
            },
            now,
            issue.reference.partition,
            issue.repository,
            provider_name,
            provider_icon_svg,
        ])?;
    connection
        .prepare_cached(
            "INSERT INTO external_ownership (ticket_id, authority, changed_at) VALUES (?1, 'external', ?2)",
        )?
        .execute(params![ticket_id, now])?;
    let (author, created_at) = opening(issue);
    connection
        .prepare_cached(
            "INSERT INTO source_sync (ticket_id, state_category, state_name, external_updated_at, last_refreshed_at, last_attempt_at, external_author, external_created_at, conversation_updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            ticket_id,
            category.as_str(),
            issue.state.name,
            issue.updated_at,
            now,
            author,
            created_at,
            conversation_updated_at
        ])?;
    Ok(())
}

impl Workspace {
    /// How many non-trashed tickets each source filter would show, with every
    /// other condition of `filter` applied and its own `source` ignored.
    pub fn count_by_source(&self, filter: &crate::TicketFilter) -> Result<SourceCounts, Error> {
        let mut unscoped = filter.clone();
        unscoped.source = None;
        let (conditions, values) = self.filter_conditions(&unscoped)?;
        let sql = format!(
            "SELECT i.provider, COUNT(*) FROM tickets t \
             LEFT JOIN external_ownership o ON o.ticket_id = t.id AND o.authority = 'external' \
             LEFT JOIN external_identities i ON i.ticket_id = o.ticket_id \
             WHERE t.trashed = 0{conditions} GROUP BY i.provider"
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        let rows = statement
            .query_map(rusqlite::params_from_iter(values), |row| {
                Ok((row.get::<_, Option<String>>(0)?, row.get::<_, u64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut counts = SourceCounts::default();
        for (provider, count) in rows {
            counts.all += count;
            match provider {
                Some(provider) => {
                    counts.providers.insert(provider, count);
                }
                None => counts.local += count,
            }
        }
        Ok(counts)
    }
}
