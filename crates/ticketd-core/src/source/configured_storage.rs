//! Storage routing for configured sources and the repository integration.
use std::borrow::Cow;

use rusqlite::{Connection, OptionalExtension, Statement, params};

use crate::{Error, Workspace};

use super::{
    ConfigValues, ConfiguredSource, DerivedConfiguration, Engine, GITHUB_INTEGRATION, SavedSource,
    connection_removed_at, credentials, github,
    github_integration::{self, repository_for_partition, resolve_assignee, tracked_job},
};

pub(super) fn is_aggregate_source(provider: &str) -> bool {
    provider == GITHUB_INTEGRATION
}

pub(super) fn public_connection_id(id: &str) -> Option<&str> {
    GithubRefreshJob::parse(id).is_none().then_some(id)
}

// Restoring device settings can read a Workspace from before the named migration.
pub(super) fn has_hold_order(connection: &Connection) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('source_connection_status')
                       WHERE name = 'retry_attempt_at')",
        [],
        |row| row.get(0),
    )?)
}

// Both refresh jobs persist the same observations. Repository rules keep their
// own status rows and lifetimes, independently of extension connections.
pub(super) struct StatusQueries {
    pub(super) partitions: &'static str,
    pub(super) last_attempt: &'static str,
    pub(super) success: &'static str,
    pub(super) failure: &'static str,
    pub(super) hold: &'static str,
    pub(super) timing: &'static str,
}

pub(super) fn status_queries(id: &str) -> (StatusQueries, &str) {
    macro_rules! queries {
        ($table:literal, $key:literal) => {
            StatusQueries {
                partitions: concat!("SELECT read_partitions, last_refreshed_at IS NOT NULL FROM ", $table, " WHERE ", $key, " = ?1"),
                last_attempt: concat!("SELECT last_attempt_at FROM ", $table, " WHERE ", $key, " = ?1"),
                success: concat!(
                    "INSERT INTO ", $table, " (", $key, ", last_attempt_at, last_refreshed_at, partial_message, last_checked_tickets, read_partitions) VALUES (?1, ?2, ?2, ?3, ?4, ?5)
                     ON CONFLICT(", $key, ") DO UPDATE SET last_attempt_at = ?2, last_refreshed_at = ?2,
                     error_code = NULL, error_message = NULL, failing_since = NULL,
                     retry_after = CASE WHEN julianday(retry_attempt_at) > julianday(?2) THEN retry_after END,
                     retry_attempt_at = CASE WHEN julianday(retry_attempt_at) > julianday(?2) THEN retry_attempt_at END,
                     partial_message = ?3, last_checked_tickets = ?4, read_partitions = ?5"),
                failure: concat!(
                    "INSERT INTO ", $table, " (", $key, ", last_attempt_at, error_code, error_message, failing_since)
                     VALUES (?1, ?2, ?3, ?4, ?2)
                     ON CONFLICT(", $key, ") DO UPDATE SET last_attempt_at = ?2, error_code = ?3, error_message = ?4,
                     failing_since = COALESCE(failing_since, ?2), partial_message = NULL"),
                hold: concat!(
                    "INSERT INTO ", $table, " (", $key, ", retry_after, retry_attempt_at) VALUES (?1, ?2, ?4)
                     ON CONFLICT(", $key, ") DO UPDATE SET retry_attempt_at = ?4, retry_after = CASE
                         WHEN julianday(retry_after) IS NULL OR julianday(retry_after) < julianday(excluded.retry_after)
                         THEN excluded.retry_after
                         WHEN julianday(retry_after) > julianday(?3) THEN ?3
                         ELSE retry_after
                     END
                     WHERE (julianday(last_refreshed_at) IS NULL OR julianday(last_refreshed_at) <= julianday(?4))
                       AND (julianday(retry_attempt_at) IS NULL OR julianday(retry_attempt_at) <= julianday(?4))"),
                timing: concat!("SELECT CAST(strftime('%s', retry_after) AS INTEGER), last_refreshed_at FROM ", $table, " WHERE ", $key, " = ?1"),
            }
        };
    }
    match GithubRefreshJob::parse(id) {
        Some(GithubRefreshJob::Rule(repository)) => (
            queries!("github_repository_status", "repository"),
            repository,
        ),
        Some(GithubRefreshJob::Tracked(_) | GithubRefreshJob::Legacy(_)) => {
            (queries!("github_tracked_status", "job_id"), id)
        }
        None => (queries!("source_connection_status", "connection_id"), id),
    }
}

// A connection can have a hold from the conversation read in the same full
// refresh, or from a portable restore with no attempt metadata.
pub(super) fn status_catalog<'a>(
    connection: &'a Connection,
    sources: &[ConfiguredSource],
) -> Result<(Statement<'a>, String), Error> {
    let jobs = serde_json::to_string(
        &sources
            .iter()
            .map(|source| source.saved.id.as_str())
            .filter(|id| {
                matches!(
                    GithubRefreshJob::parse(id),
                    Some(GithubRefreshJob::Tracked(_) | GithubRefreshJob::Legacy(_))
                )
            })
            .collect::<Vec<_>>(),
    )?;
    let statement = connection.prepare(
        "WITH github_jobs AS (
             SELECT s.last_attempt_at, s.last_refreshed_at, s.error_code, s.error_message,
                    s.failing_since, s.retry_after, s.partial_message, s.last_checked_tickets,
                    s.retry_attempt_at
             FROM github_repository_rules r LEFT JOIN github_repository_status s USING(repository)
             UNION ALL
             SELECT s.last_attempt_at, s.last_refreshed_at, s.error_code, s.error_message,
                    s.failing_since, s.retry_after, s.partial_message, s.last_checked_tickets,
                    s.retry_attempt_at
             FROM json_each(?1) jobs LEFT JOIN github_tracked_status s ON s.job_id = jobs.value
         ), github_failure AS (
             SELECT error_code, error_message FROM github_jobs WHERE error_code IS NOT NULL
             ORDER BY (error_code = 'rate_limited'), last_attempt_at DESC, error_code, error_message LIMIT 1
         )
         SELECT c.provider, s.last_attempt_at, s.last_refreshed_at, s.error_code, s.error_message,
                s.failing_since, s.retry_after, s.partial_message, s.last_checked_tickets, c.id, 0,
                CASE
                    WHEN s.retry_after IS NULL THEN 0
                    WHEN julianday(s.last_attempt_at) IS NULL THEN 1
                    WHEN julianday(s.retry_attempt_at) > julianday(s.last_attempt_at) THEN 1
                    WHEN s.error_code IS NULL THEN julianday(s.retry_attempt_at) IS NULL OR
                        julianday(s.retry_attempt_at) = julianday(s.last_attempt_at)
                    ELSE 0
                END
         FROM source_connections c LEFT JOIN source_connection_status s ON s.connection_id = c.id
         UNION ALL
         SELECT p.provider, s.last_attempt_at, s.last_refreshed_at, s.error_code, s.error_message,
                s.failing_since, s.retry_after, s.partial_message, s.last_checked_tickets, NULL, 0, 0
         FROM (SELECT provider FROM source_status UNION SELECT provider FROM external_identities) p
         LEFT JOIN source_status s ON s.provider = p.provider
           AND NOT EXISTS (SELECT 1 FROM source_connections c WHERE c.provider = p.provider)
         WHERE p.provider <> 'github' OR NOT EXISTS (SELECT 1 FROM github_jobs)
         UNION ALL
         SELECT 'github', MAX(last_attempt_at), MAX(last_refreshed_at),
                (SELECT error_code FROM github_failure), (SELECT error_message FROM github_failure),
                MIN(failing_since), MAX(retry_after), GROUP_CONCAT(partial_message, '; '),
                CASE WHEN COUNT(*) = 1 THEN MAX(last_checked_tickets) END, NULL,
                COUNT(CASE WHEN error_code IS NULL AND last_refreshed_at IS NOT NULL THEN 1 END) > 0,
                MAX(retry_after IS NOT NULL AND julianday(retry_attempt_at) IS NOT NULL AND
                    (julianday(last_attempt_at) IS NULL OR julianday(retry_attempt_at) > julianday(last_attempt_at)))
         FROM github_jobs HAVING COUNT(*) > 0
         ORDER BY 1, 10",
    )?;
    Ok((statement, jobs))
}

pub(super) fn pending_reconciliation_jobs(connection: &Connection) -> Result<Vec<String>, Error> {
    // A migration may need an account check even when none of its rules
    // has been verified yet and there are no tracked issues to refresh.
    let mut statement = connection.prepare_cached(
        "SELECT DISTINCT r.repository FROM github_repository_rules r
         JOIN github_legacy_repository_rules l USING(repository) WHERE l.resolved = 0",
    )?;
    let pending = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(pending
        .iter()
        .map(|rule| GithubRefreshJob::Rule(rule).id())
        .collect())
}

pub(super) fn cap_holds(connection: &Connection, ceiling: &str) -> Result<usize, Error> {
    crate::write_scope::run(connection, |transaction| {
        let mut updated = 0;
        for table in [
            "source_connection_status",
            "github_repository_status",
            "github_tracked_status",
            "source_status",
        ] {
            updated += transaction.execute(
                &format!(
                    "UPDATE {table} SET retry_after = ?1
                     WHERE retry_after IS NOT NULL AND julianday(retry_after) > julianday(?1)"
                ),
                [ceiling],
            )?;
        }
        Ok(updated)
    })
}

pub(super) fn latest_hold(connection: &Connection) -> Result<Option<u64>, Error> {
    let epoch: Option<i64> = connection.query_row(
        "SELECT MAX(CAST(strftime('%s', retry_after) AS INTEGER))
         FROM (SELECT retry_after FROM source_connection_status UNION ALL SELECT retry_after FROM github_repository_status UNION ALL SELECT retry_after FROM github_tracked_status)
         WHERE retry_after IS NOT NULL",
        [],
        |row| row.get(0),
    )?;
    Ok(epoch.and_then(|seconds| u64::try_from(seconds).ok()))
}

#[derive(Clone)]
pub(super) struct Tracked {
    pub(super) ticket_id: String,
    pub(super) reference: String,
    pub(super) provider: String,
    pub(super) external_id: String,
    pub(super) locator: String,
    pub(super) opened_at: Option<String>,
    pub(super) partition: String,
    pub(super) affinity: Option<String>,
    pub(super) github_repository: Option<String>,
    pub(super) github_legacy_account: Option<String>,
    pub(super) error_code: Option<String>,
    pub(super) removed: bool,
}

impl Tracked {
    pub(super) fn connection<'a>(
        &self,
        sources: &'a [super::ConfiguredSource],
    ) -> Option<&'a super::ConfiguredSource> {
        if self.removed {
            return None;
        }
        if uses_repository_routing(&self.provider, self.affinity.as_deref()) {
            let repository = repository_for_partition(&self.partition);
            let rule = GithubRefreshJob::Rule(&repository);
            let tracked = tracked_job(
                self.github_repository.as_deref(),
                self.github_legacy_account.as_deref(),
            );
            let find = |job| {
                sources
                    .iter()
                    .find(|source| GithubRefreshJob::parse(&source.saved.id) == Some(job))
            };
            if let Some(source) = find(rule).or_else(|| tracked.and_then(find)) {
                return Some(source);
            }
        }
        select_connection(
            sources,
            self.affinity.as_deref(),
            &self.provider,
            &self.partition,
        )
    }
}

pub(super) fn tracked(connection: &Connection, only: Option<&str>) -> Result<Vec<Tracked>, Error> {
    let mut statement = connection.prepare(
            "SELECT t.id, t.reference, i.provider, i.external_id, i.locator, i.partition, c.connection_id, s.last_error_code, r.ticket_id IS NOT NULL, s.external_created_at, b.repository, l.connection_id FROM external_identities i \
             LEFT JOIN source_connection_tickets c ON c.ticket_id = i.ticket_id \
             LEFT JOIN github_ticket_bindings b ON b.ticket_id = i.ticket_id \
             LEFT JOIN github_legacy_ticket_bindings l ON l.ticket_id = i.ticket_id \
             LEFT JOIN source_sync s ON s.ticket_id = i.ticket_id \
             LEFT JOIN source_connection_removals r ON r.ticket_id = i.ticket_id \
             JOIN external_ownership o ON o.ticket_id = i.ticket_id AND o.authority = 'external' \
             JOIN tickets t ON t.id = i.ticket_id \
             WHERE (?1 IS NULL OR t.reference = ?1) ORDER BY t.number",
        )?;
    let rows = statement
        .query_map([only], |row| {
            let provider: String = row.get(2)?;
            let external_id: String = row.get(3)?;
            let locator: String = row.get(4)?;
            let stored_partition: Option<String> = row.get(5)?;
            Ok(Tracked {
                ticket_id: row.get(0)?,
                reference: row.get(1)?,
                partition: stored_partition
                    .or_else(|| {
                        super::legacy_reference_partition(&provider, &external_id, &locator)
                    })
                    .unwrap_or_default(),
                provider,
                external_id,
                locator,
                opened_at: row.get(9)?,
                affinity: row.get(6)?,
                github_repository: row.get(10)?,
                github_legacy_account: row.get(11)?,
                error_code: row.get(7)?,
                removed: row.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if let (Some(reference), true) = (only, rows.is_empty()) {
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM tickets WHERE reference = ?1)",
            [reference],
            |row| row.get(0),
        )?;
        return Err(if exists {
            Error::NotSynchronized(reference.to_owned())
        } else {
            Error::NotFound(reference.to_owned())
        });
    }
    Ok(rows)
}

pub(super) fn is_internal_job(id: &str) -> bool {
    GithubRefreshJob::parse(id).is_some()
}

pub(super) fn client_source(id: String) -> String {
    if is_internal_job(&id) {
        GITHUB_INTEGRATION.into()
    } else {
        id
    }
}

pub(super) fn selection_matches(selection: &str, id: &str) -> bool {
    selection == id || (is_aggregate_source(selection) && is_internal_job(id))
}

pub(super) fn runs_discovery(id: &str) -> bool {
    GithubRefreshJob::parse(id).is_none_or(GithubRefreshJob::discover)
}

pub(super) fn reconcile_selected(
    workspace: &mut Workspace,
    engine: &Engine,
    selected: Option<&[String]>,
) -> Result<(), Error> {
    if selected.is_none_or(|ids| {
        ids.iter()
            .any(|id| is_aggregate_source(id) || is_internal_job(id))
    }) {
        workspace.reconcile_github_with_engine(engine)?;
    }
    Ok(())
}

pub(super) fn discovery_configuration<'a>(
    provider: &str,
    config: &'a ConfigValues,
    account: &str,
) -> Cow<'a, ConfigValues> {
    resolve_assignee(provider, config, account)
}

pub(super) fn save_derived_check(
    connection: &Connection,
    id: &str,
    derived: &DerivedConfiguration,
    now: &str,
    account: &str,
) -> Result<usize, Error> {
    Ok(connection.execute(
        "UPDATE source_connections SET derived_configuration = ?2, derived_checked_at = ?3,
         account = CASE WHEN provider = 'github' THEN ?4 ELSE account END
         WHERE id = ?1 AND (derived_checked_at IS NULL OR julianday(derived_checked_at) <= julianday(?3))",
        params![id, serde_json::to_string(derived)?, now, account],
    )?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GithubRefreshJob<'a> {
    Rule(&'a str),
    Tracked(&'a str),
    Legacy(&'a str),
}

impl<'a> GithubRefreshJob<'a> {
    const RULE_PREFIX: &str = "github:";
    const TRACKED_PREFIX: &str = "github-tracked:";
    const LEGACY_PREFIX: &str = "github-legacy:";

    pub(super) fn parse(id: &'a str) -> Option<Self> {
        if let Some(repository) = id.strip_prefix(Self::RULE_PREFIX) {
            Some(Self::Rule(repository))
        } else if let Some(repository) = id.strip_prefix(Self::TRACKED_PREFIX) {
            Some(Self::Tracked(repository))
        } else {
            id.strip_prefix(Self::LEGACY_PREFIX).map(Self::Legacy)
        }
    }

    pub(super) fn id(self) -> String {
        let (prefix, subject) = match self {
            Self::Rule(repository) => (Self::RULE_PREFIX, repository),
            Self::Tracked(repository) => (Self::TRACKED_PREFIX, repository),
            Self::Legacy(connection) => (Self::LEGACY_PREFIX, connection),
        };
        format!("{prefix}{subject}")
    }

    pub(super) fn discover(self) -> bool {
        matches!(self, Self::Rule(_))
    }
}

pub(super) fn bind_ticket(connection: &Connection, ticket_id: &str, id: &str) -> Result<(), Error> {
    if let Some(job) = GithubRefreshJob::parse(id) {
        if let GithubRefreshJob::Rule(repository) = job {
            github_integration::bind_ticket(connection, ticket_id, repository)?;
            connection.execute(
                "DELETE FROM source_connection_removals WHERE ticket_id = ?1",
                [ticket_id],
            )?;
        }
        return Ok(());
    }
    connection.execute(
        "INSERT INTO source_connection_tickets (ticket_id, connection_id)
         SELECT ?1, ?2 FROM external_ownership WHERE ticket_id = ?1 AND authority = 'external'
         ON CONFLICT(ticket_id) DO NOTHING",
        params![ticket_id, id],
    )?;
    connection.execute(
        "DELETE FROM source_connection_removals WHERE ticket_id = ?1
         AND EXISTS(SELECT 1 FROM source_connection_tickets WHERE ticket_id = ?1 AND connection_id = ?2)",
        params![ticket_id, id],
    )?;
    Ok(())
}

const CONFIGURED_SOURCE: &str = "SELECT id, name, provider, configuration, account, saved_at, derived_configuration, revision, site, account_key
     FROM source_connections WHERE (?1 IS NULL OR id = ?1) ORDER BY rowid";

pub(super) fn configured_source(
    connection: &Connection,
    id: &str,
) -> Result<Option<ConfiguredSource>, Error> {
    if is_internal_job(id) {
        return Ok(github_integration::refresh_jobs(connection)?
            .into_iter()
            .find(|job| job.saved.id == id));
    }
    let mut statement = connection.prepare_cached(CONFIGURED_SOURCE)?;
    let mut rows = statement.query([id])?;
    rows.next()?
        .map(|row| configured_row(connection, row))
        .transpose()
}

pub(super) fn configured_sources(connection: &Connection) -> Result<Vec<ConfiguredSource>, Error> {
    let mut statement = connection.prepare_cached(CONFIGURED_SOURCE)?;
    let mut rows = statement.query([None::<&str>])?;
    let mut sources = Vec::new();
    while let Some(row) = rows.next()? {
        sources.push(configured_row(connection, row)?);
    }
    Ok(sources)
}

pub(super) fn refresh_sources_configuration(
    connection: &Connection,
) -> Result<Vec<ConfiguredSource>, Error> {
    let mut sources = configured_sources(connection)?;
    sources.extend(github_integration::refresh_jobs(connection)?);
    Ok(sources)
}

fn configured_row(
    connection: &Connection,
    row: &rusqlite::Row<'_>,
) -> Result<ConfiguredSource, Error> {
    let config: String = row.get(3)?;
    let id: String = row.get(0)?;
    let credentials = credentials::references(connection, &id)?;
    let mut names = connection.prepare_cached(
        "SELECT name FROM source_credential_env_reservations WHERE connection_id = ?1",
    )?;
    let permitted_env = names
        .query_map([&id], |row| row.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    let saved = SavedSource {
        id,
        name: row.get(1)?,
        provider: row.get(2)?,
        config: serde_json::from_str(&config)?,
        account: row.get(4)?,
        saved_at: row.get(5)?,
        secret_fields: credentials.keys().cloned().collect(),
        session_secret_fields: credentials::session_fields(&credentials),
    };
    let raw: Option<String> = row.get(6)?;
    let site: String = row.get(8)?;
    let derived = match raw {
        Some(raw) => serde_json::from_str(&raw)?,
        None => github::legacy_derived_configuration(&saved.provider, &site, &saved.config)
            .unwrap_or_default(),
    };
    Ok(ConfiguredSource {
        saved,
        derived,
        revision: row.get(7)?,
        site,
        credentials,
        permitted_env,
        account_key: row.get(9)?,
        github_integration: false,
    })
}

pub(super) fn clear_discovery_matches(
    connection: &Connection,
    source: &ConfiguredSource,
) -> Result<(), Error> {
    let sources = configured_sources(connection)?;
    for ticket in tracked(connection, None)? {
        if ticket
            .connection(&sources)
            .is_some_and(|selected| selected.saved.id == source.saved.id)
        {
            connection.execute(
                "UPDATE source_sync SET discovery_matches = NULL WHERE ticket_id = ?1",
                [ticket.ticket_id],
            )?;
        }
    }
    Ok(())
}

pub(super) fn select_connection<'a>(
    sources: &'a [ConfiguredSource],
    affinity: Option<&str>,
    provider: &str,
    part: &str,
) -> Option<&'a ConfiguredSource> {
    affinity
        .and_then(|id| {
            sources
                .iter()
                .find(|source| source.saved.id == id && source.saved.provider == provider)
        })
        .or_else(|| {
            sources.iter().find(|source| {
                source.saved.provider == provider
                    && source
                        .derived
                        .partitions
                        .iter()
                        .any(|partition| partition == part)
            })
        })
}

/// An explicit connection takes precedence over GitHub repository rules and bindings.
pub(super) fn uses_repository_routing(provider: &str, affinity: Option<&str>) -> bool {
    provider == GITHUB_INTEGRATION && affinity.is_none()
}

pub(super) fn selected_connection(
    connection: &Connection,
    ticket_id: &str,
    provider: &str,
    part: &str,
) -> Result<Option<String>, Error> {
    if connection_removed_at(connection, ticket_id)?.is_some() {
        return Ok(None);
    }
    let affinity: Option<String> = connection
        .prepare_cached("SELECT connection_id FROM source_connection_tickets WHERE ticket_id = ?1")?
        .query_row([ticket_id], |row| row.get(0))
        .optional()?;
    if uses_repository_routing(provider, affinity.as_deref())
        && let Some(job) = github_integration::selected_job(connection, ticket_id, part)?
    {
        return Ok(Some(job));
    }
    let sources = configured_sources(connection)?;
    let selected = select_connection(&sources, affinity.as_deref(), provider, part);
    Ok(selected.map(|source| source.saved.id.clone()))
}

/// Saved settings are stable within a read snapshot or one batch after its
/// configuration checks. Ticket bindings can change as each issue is applied.
pub(super) struct RefreshRoutes<'a> {
    pub(super) connection: &'a Connection,
    sources: Option<Vec<ConfiguredSource>>,
    active_github_rules: Option<std::collections::HashSet<String>>,
    removed_tickets: Option<std::collections::HashSet<String>>,
}

impl<'a> RefreshRoutes<'a> {
    pub(super) fn new(connection: &'a Connection) -> Self {
        Self {
            connection,
            sources: None,
            active_github_rules: None,
            removed_tickets: None,
        }
    }

    pub(super) fn is_removed(&mut self, ticket_id: &str) -> Result<bool, Error> {
        let removed = match &self.removed_tickets {
            Some(removed) => removed,
            None => {
                let mut statement = self
                    .connection
                    .prepare_cached("SELECT ticket_id FROM source_connection_removals")?;
                let set = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<std::collections::HashSet<_>, _>>()?;
                self.removed_tickets.insert(set)
            }
        };
        Ok(removed.contains(ticket_id))
    }

    pub(super) fn clear_removed(&mut self, ticket_id: &str) {
        if let Some(removed) = &mut self.removed_tickets {
            removed.remove(ticket_id);
        }
    }

    fn has_active_github_rule(&mut self, repository: &str) -> Result<bool, Error> {
        let rules =
            match &self.active_github_rules {
                Some(rules) => rules,
                None => self.active_github_rules.insert(
                    github_integration::all_active_repository_rules(self.connection)?,
                ),
            };
        Ok(rules.contains(repository))
    }

    pub(super) fn selected(
        &mut self,
        ticket_id: &str,
        provider: &str,
        part: &str,
    ) -> Result<Option<String>, Error> {
        if self.is_removed(ticket_id)? {
            return Ok(None);
        }
        let affinity: Option<String> = self
            .connection
            .prepare_cached(
                "SELECT connection_id FROM source_connection_tickets WHERE ticket_id = ?1",
            )?
            .query_row([ticket_id], |row| row.get(0))
            .optional()?;
        self.selected_for_known_affinity(ticket_id, affinity.as_deref(), provider, part)
    }

    pub(super) fn selected_with_affinity(
        &mut self,
        ticket_id: &str,
        affinity: Option<&str>,
        provider: &str,
        part: &str,
    ) -> Result<Option<String>, Error> {
        if self.is_removed(ticket_id)? {
            return Ok(None);
        }
        self.selected_for_known_affinity(ticket_id, affinity, provider, part)
    }

    fn selected_for_known_affinity(
        &mut self,
        ticket_id: &str,
        affinity: Option<&str>,
        provider: &str,
        part: &str,
    ) -> Result<Option<String>, Error> {
        if uses_repository_routing(provider, affinity) {
            let repository = repository_for_partition(part);
            if self.has_active_github_rule(&repository)? {
                return Ok(Some(GithubRefreshJob::Rule(&repository).id()));
            }
            if let Some(job) = github_integration::selected_bound_job(self.connection, ticket_id)? {
                return Ok(Some(job));
            }
        }
        let sources = match &mut self.sources {
            Some(sources) => sources,
            None => self.sources.insert(configured_sources(self.connection)?),
        };
        let selected = select_connection(sources, affinity, provider, part);
        Ok(selected.map(|source| source.saved.id.clone()))
    }
}
