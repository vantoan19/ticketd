//! Storage routing for configured sources and the repository integration.
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use rusqlite::{Connection, OptionalExtension, Statement, params};
use serde::Deserialize;
use uuid::Uuid;

use crate::{Error, Workspace};

use super::{
    ConfigValues, ConfiguredSource, DerivedConfiguration, Engine, GITHUB_INTEGRATION, SavedSource,
    connection_removed_at, github,
    github_integration::{self, repository_for_partition, resolve_assignee, tracked_job},
};

pub(super) fn is_aggregate_source(provider: &str) -> bool {
    provider == GITHUB_INTEGRATION
}

pub(super) fn public_connection_id(id: &str) -> Option<&str> {
    GithubRefreshJob::parse(id).is_none().then_some(id)
}

pub(super) fn has_credential_namespace(connection: &Connection) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('source_connections')
                       WHERE name = 'credential_namespace')",
        [],
        |row| row.get(0),
    )?)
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

pub(super) type ScheduledTiming = (String, Option<i64>, Option<String>);

pub(super) fn scheduled_connection_timings(
    connection: &Connection,
) -> Result<Vec<ScheduledTiming>, Error> {
    let mut scheduled = Vec::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT c.id, CAST(strftime('%s', s.retry_after) AS INTEGER), s.last_refreshed_at
             FROM source_connections c
             LEFT JOIN source_connection_status s ON s.connection_id = c.id
             ORDER BY c.rowid",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            scheduled.push((row.get(0)?, row.get(1)?, row.get(2)?));
        }
    }
    {
        let mut statement = connection.prepare_cached(
            "SELECT r.repository, CAST(strftime('%s', s.retry_after) AS INTEGER), s.last_refreshed_at
             FROM github_repository_rules r
             LEFT JOIN github_repository_status s USING(repository)
             WHERE NOT EXISTS (
                 SELECT 1 FROM github_legacy_repository_rules l
                 WHERE l.repository = r.repository AND l.resolved = 0
             )
             ORDER BY r.repository",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let repository: String = row.get(0)?;
            scheduled.push((
                GithubRefreshJob::Rule(&repository).id(),
                row.get(1)?,
                row.get(2)?,
            ));
        }
    }
    {
        let mut statement = connection.prepare_cached(
            "WITH tracked_jobs AS (
                 SELECT b.repository, a.connection_id, MIN(i.locator) AS locator
                 FROM external_identities i JOIN external_ownership o USING(ticket_id)
                 LEFT JOIN source_connection_removals removed USING(ticket_id)
                 LEFT JOIN source_connection_tickets c USING(ticket_id)
                 LEFT JOIN github_ticket_bindings b USING(ticket_id)
                 LEFT JOIN github_legacy_ticket_bindings l USING(ticket_id)
                 LEFT JOIN github_legacy_accounts a ON a.connection_id = l.connection_id AND b.repository IS NULL
                 WHERE i.provider = 'github' AND o.authority = 'external' AND removed.ticket_id IS NULL
                   AND c.ticket_id IS NULL AND (b.ticket_id IS NOT NULL OR a.connection_id IS NOT NULL)
                   AND NOT EXISTS (SELECT 1 FROM github_repository_rules r
                       WHERE r.repository = CASE WHEN substr(i.partition, 1, 1) = '@'
                         THEN substr(i.partition, 2) ELSE 'github.com/' || i.partition END
                         AND NOT EXISTS (SELECT 1 FROM github_legacy_repository_rules pending
                             WHERE pending.repository = r.repository AND pending.resolved = 0))
                 GROUP BY b.repository, a.connection_id, a.host, a.login, a.account_key
             )
             SELECT t.repository, t.connection_id, t.locator,
                    CAST(strftime('%s', s.retry_after) AS INTEGER), s.last_refreshed_at
             FROM tracked_jobs t
             LEFT JOIN github_tracked_status s ON s.job_id = CASE
                 WHEN t.repository IS NOT NULL THEN 'github-tracked:' || t.repository
                 ELSE 'github-legacy:' || t.connection_id
             END
             ORDER BY t.repository, t.connection_id",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let repository: Option<String> = row.get(0)?;
            let legacy: Option<String> = row.get(1)?;
            let Some(job) = tracked_job(repository.as_deref(), legacy.as_deref()) else {
                continue;
            };
            match job {
                GithubRefreshJob::Tracked(repository) => {
                    if !repository.contains('/') {
                        return Err(Error::InvalidProjectRemote);
                    }
                }
                GithubRefreshJob::Legacy(_) => {
                    let locator: String = row.get(2)?;
                    if github::split_locator(&locator).is_err() {
                        continue;
                    }
                }
                GithubRefreshJob::Rule(_) => continue,
            }
            scheduled.push((job.id(), row.get(3)?, row.get(4)?));
        }
    }
    {
        // A migration may need an account check even when none of its rules
        // has been verified yet and there are no tracked issues to refresh.
        let mut statement = connection.prepare_cached(
            "SELECT DISTINCT r.repository, CAST(strftime('%s', s.retry_after) AS INTEGER), s.last_refreshed_at
             FROM github_repository_rules r
             JOIN github_legacy_repository_rules l USING(repository)
             LEFT JOIN github_repository_status s USING(repository)
             WHERE l.resolved = 0",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let repository: String = row.get(0)?;
            scheduled.push((
                GithubRefreshJob::Rule(&repository).id(),
                row.get(1)?,
                row.get(2)?,
            ));
        }
    }
    Ok(scheduled)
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
        "UPDATE source_connections
         SET derived_configuration = json_set(?2, '$.ticketd_plugin_owner',
                 json_extract(derived_configuration, '$.ticketd_plugin_owner'),
                 '$.ticketd_plugin_server',
                 json_extract(derived_configuration, '$.ticketd_plugin_server')),
             derived_checked_at = ?3,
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

const CONFIGURED_SOURCE: &str = "SELECT id, name, provider, configuration, account, saved_at, derived_configuration, revision, site, account_key, credential_namespace
     FROM source_connections WHERE (?1 IS NULL OR id = ?1) ORDER BY rowid";

/// Indexed O(1) lookup of configured sources and GitHub refresh jobs, avoiding
/// O(T * S * P) linear scans when routing many tracked tickets.
pub(super) struct SourceRouter<'a> {
    sources: &'a [ConfiguredSource],
    github_rules: HashMap<&'a str, usize>,
    github_tracked: HashMap<&'a str, usize>,
    github_legacy: HashMap<&'a str, usize>,
    by_provider_id: HashMap<&'a str, HashMap<&'a str, usize>>,
    by_provider_partition: HashMap<&'a str, HashMap<&'a str, usize>>,
}

impl<'a> SourceRouter<'a> {
    pub(super) fn new(sources: &'a [ConfiguredSource]) -> Self {
        let mut github_rules = HashMap::new();
        let mut github_tracked = HashMap::new();
        let mut github_legacy = HashMap::new();
        let mut by_provider_id: HashMap<&'a str, HashMap<&'a str, usize>> = HashMap::new();
        let mut by_provider_partition: HashMap<&'a str, HashMap<&'a str, usize>> = HashMap::new();
        for (index, source) in sources.iter().enumerate() {
            if let Some(job) = GithubRefreshJob::parse(&source.saved.id) {
                match job {
                    GithubRefreshJob::Rule(repository) => {
                        github_rules.entry(repository).or_insert(index);
                    }
                    GithubRefreshJob::Tracked(repository) => {
                        github_tracked.entry(repository).or_insert(index);
                    }
                    GithubRefreshJob::Legacy(connection) => {
                        github_legacy.entry(connection).or_insert(index);
                    }
                }
            }
            by_provider_id
                .entry(source.saved.provider.as_str())
                .or_default()
                .entry(source.saved.id.as_str())
                .or_insert(index);
            let partitions = by_provider_partition
                .entry(source.saved.provider.as_str())
                .or_default();
            for partition in &source.derived.partitions {
                partitions.entry(partition.as_str()).or_insert(index);
            }
        }
        Self {
            sources,
            github_rules,
            github_tracked,
            github_legacy,
            by_provider_id,
            by_provider_partition,
        }
    }

    pub(super) fn connection(&self, ticket: &Tracked) -> Option<&'a ConfiguredSource> {
        if ticket.removed {
            return None;
        }
        if uses_repository_routing(&ticket.provider, ticket.affinity.as_deref()) {
            let repository = repository_for_partition(&ticket.partition);
            if let Some(&index) = self.github_rules.get(repository.as_str()) {
                return Some(&self.sources[index]);
            }
            if let Some(tracked) = tracked_job(
                ticket.github_repository.as_deref(),
                ticket.github_legacy_account.as_deref(),
            ) {
                let matched = match tracked {
                    GithubRefreshJob::Tracked(repository) => self.github_tracked.get(repository),
                    GithubRefreshJob::Legacy(connection) => self.github_legacy.get(connection),
                    GithubRefreshJob::Rule(repository) => self.github_rules.get(repository),
                };
                if let Some(&index) = matched {
                    return Some(&self.sources[index]);
                }
            }
        }
        self.select(
            ticket.affinity.as_deref(),
            &ticket.provider,
            &ticket.partition,
        )
    }

    fn select(
        &self,
        affinity: Option<&str>,
        provider: &str,
        part: &str,
    ) -> Option<&'a ConfiguredSource> {
        if let Some(id) = affinity
            && let Some(&index) = self
                .by_provider_id
                .get(provider)
                .and_then(|ids| ids.get(id))
        {
            return Some(&self.sources[index]);
        }
        self.by_provider_partition
            .get(provider)
            .and_then(|partitions| partitions.get(part))
            .map(|&index| &self.sources[index])
    }
}

pub(super) fn configured_source(
    connection: &Connection,
    id: &str,
) -> Result<Option<ConfiguredSource>, Error> {
    if let Some(job) = GithubRefreshJob::parse(id) {
        return github_integration::refresh_job(connection, job);
    }
    let mut statement = connection.prepare_cached(CONFIGURED_SOURCE)?;
    let mut rows = statement.query([id])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let raw = RawConfiguredRow::from_row(row)?;
    drop(rows);
    drop(statement);
    let credentials = crate::keys::Keys::source_references(connection, &raw.id)?;
    let mut names = connection.prepare_cached(
        "SELECT name FROM source_credential_env_reservations WHERE connection_id = ?1",
    )?;
    let permitted_env = names
        .query_map([&raw.id], |row| row.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    Ok(Some(raw.into_configured(
        connection,
        credentials,
        permitted_env,
    )?))
}

pub(super) fn configured_sources(connection: &Connection) -> Result<Vec<ConfiguredSource>, Error> {
    let raw_rows = {
        let mut statement = connection.prepare_cached(CONFIGURED_SOURCE)?;
        let mut rows = statement.query([None::<&str>])?;
        let mut raw_rows = Vec::new();
        while let Some(row) = rows.next()? {
            raw_rows.push(RawConfiguredRow::from_row(row)?);
        }
        raw_rows
    };
    if raw_rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut all_credentials: HashMap<String, crate::keys::References> = HashMap::new();
    {
        let mut fields = connection.prepare_cached(
            "SELECT connection_id, field, reference FROM source_secret_references",
        )?;
        let mut rows = fields.query([])?;
        while let Some(row) = rows.next()? {
            let connection_id: String = row.get(0)?;
            let field: String = row.get(1)?;
            let reference: String = row.get(2)?;
            let reference = Uuid::parse_str(&reference).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            all_credentials
                .entry(connection_id)
                .or_default()
                .insert(field, reference);
        }
    }
    let mut all_permitted_env: HashMap<String, HashSet<String>> = HashMap::new();
    {
        let mut names = connection
            .prepare_cached("SELECT connection_id, name FROM source_credential_env_reservations")?;
        let mut rows = names.query([])?;
        while let Some(row) = rows.next()? {
            all_permitted_env
                .entry(row.get(0)?)
                .or_default()
                .insert(row.get(1)?);
        }
    }
    let mut sources = Vec::with_capacity(raw_rows.len());
    for raw in raw_rows {
        let credentials = all_credentials.remove(&raw.id).unwrap_or_default();
        let permitted_env = all_permitted_env.remove(&raw.id).unwrap_or_default();
        sources.push(raw.into_configured(connection, credentials, permitted_env)?);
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

struct RawConfiguredRow {
    id: String,
    name: String,
    provider: String,
    config: String,
    account: String,
    saved_at: String,
    derived_raw: Option<String>,
    revision: String,
    site: String,
    account_key: String,
    namespace: Option<String>,
}

impl RawConfiguredRow {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            provider: row.get(2)?,
            config: row.get(3)?,
            account: row.get(4)?,
            saved_at: row.get(5)?,
            derived_raw: row.get(6)?,
            revision: row.get(7)?,
            site: row.get(8)?,
            account_key: row.get(9)?,
            namespace: row.get(10)?,
        })
    }

    fn into_configured(
        self,
        connection: &Connection,
        credentials: crate::keys::References,
        permitted_env: HashSet<String>,
    ) -> Result<ConfiguredSource, Error> {
        let session_secret_fields = if credentials.is_empty() {
            Vec::new()
        } else {
            crate::keys::Keys::session_fields(&credentials)
        };
        let saved = SavedSource {
            id: self.id,
            name: self.name,
            provider: self.provider,
            config: serde_json::from_str(&self.config)?,
            account: self.account,
            saved_at: self.saved_at,
            secret_fields: credentials.keys().cloned().collect(),
            session_secret_fields,
        };
        let metadata: Option<serde_json::Value> = self
            .derived_raw
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?;
        let plugin_field = |name| metadata.as_ref()?.get(name)?.as_str().map(str::to_owned);
        let derived = match metadata.as_ref() {
            Some(metadata) => DerivedConfiguration::deserialize(metadata)?,
            None => {
                github::legacy_derived_configuration(&saved.provider, &self.site, &saved.config)
                    .unwrap_or_default()
            }
        };
        let credential_binding = connection
            .path()
            .filter(|path| !path.is_empty())
            .map(|path| super::credentials::CredentialBinding {
                path: path.into(),
                provider: saved.provider.clone(),
                plugin_owner: plugin_field("ticketd_plugin_owner"),
                plugin_server: plugin_field("ticketd_plugin_server"),
                site: self.site.clone(),
                account_key: self.account_key.clone(),
                configuration: self.config,
                namespace: self.namespace.clone(),
                pinned_revision: None,
            });
        Ok(ConfiguredSource {
            saved,
            derived,
            revision: self.revision,
            site: self.site,
            credentials,
            credential_binding,
            permitted_env: super::CredentialEnvironment {
                namespace: self.namespace,
                names: permitted_env,
            },
            account_key: self.account_key,
            github_integration: false,
        })
    }
}

pub(super) fn clear_discovery_matches(
    connection: &Connection,
    source: &ConfiguredSource,
) -> Result<(), Error> {
    let sources = configured_sources(connection)?;
    let router = SourceRouter::new(&sources);
    let mut update = connection
        .prepare_cached("UPDATE source_sync SET discovery_matches = NULL WHERE ticket_id = ?1")?;
    for ticket in tracked(connection, None)? {
        if router
            .connection(&ticket)
            .is_some_and(|selected| selected.saved.id == source.saved.id)
        {
            update.execute([ticket.ticket_id])?;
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
    if let Some(id) = affinity {
        let matched: bool = connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM source_connections WHERE id = ?1 AND provider = ?2)",
            )?
            .query_row(params![&id, provider], |row| row.get(0))?;
        if matched {
            return Ok(Some(id));
        }
    }
    let mut statement = connection.prepare_cached(
        "SELECT id, configuration, derived_configuration, site
         FROM source_connections WHERE provider = ?1 ORDER BY rowid",
    )?;
    let mut rows = statement.query([provider])?;
    while let Some(row) = rows.next()? {
        let raw_derived: Option<String> = row.get(2)?;
        let derived: DerivedConfiguration = match raw_derived {
            Some(raw) => serde_json::from_str(&raw)?,
            None => {
                let config: ConfigValues = serde_json::from_str(&row.get::<_, String>(1)?)?;
                let site: String = row.get(3)?;
                github::legacy_derived_configuration(provider, &site, &config).unwrap_or_default()
            }
        };
        if derived.partitions.iter().any(|partition| partition == part) {
            return Ok(Some(row.get(0)?));
        }
    }
    Ok(None)
}

struct RouteIndex {
    by_provider_id: HashMap<String, HashSet<String>>,
    by_provider_partition: HashMap<String, HashMap<String, String>>,
}

impl RouteIndex {
    fn load(connection: &Connection) -> Result<Self, Error> {
        let mut statement = connection.prepare_cached(
            "SELECT id, provider, configuration, derived_configuration, site
             FROM source_connections ORDER BY rowid",
        )?;
        let mut rows = statement.query([])?;
        let mut by_provider_id: HashMap<String, HashSet<String>> = HashMap::new();
        let mut by_provider_partition: HashMap<String, HashMap<String, String>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let provider: String = row.get(1)?;
            let raw_derived: Option<String> = row.get(3)?;
            let derived: DerivedConfiguration = match raw_derived {
                Some(raw) => serde_json::from_str(&raw)?,
                None => {
                    let config: ConfigValues = serde_json::from_str(&row.get::<_, String>(2)?)?;
                    let site: String = row.get(4)?;
                    github::legacy_derived_configuration(&provider, &site, &config)
                        .unwrap_or_default()
                }
            };
            by_provider_id
                .entry(provider.clone())
                .or_default()
                .insert(id.clone());
            let partitions = by_provider_partition.entry(provider).or_default();
            for partition in derived.partitions {
                partitions.entry(partition).or_insert_with(|| id.clone());
            }
        }
        Ok(Self {
            by_provider_id,
            by_provider_partition,
        })
    }

    fn select(&self, affinity: Option<&str>, provider: &str, part: &str) -> Option<String> {
        if let Some(id) = affinity
            && self
                .by_provider_id
                .get(provider)
                .is_some_and(|ids| ids.contains(id))
        {
            return Some(id.to_owned());
        }
        self.by_provider_partition
            .get(provider)
            .and_then(|partitions| partitions.get(part))
            .cloned()
    }
}

/// Saved settings are stable within a read snapshot or one batch after its
/// configuration checks. Ticket bindings can change as each issue is applied.
pub(super) struct RefreshRoutes<'a> {
    pub(super) connection: &'a Connection,
    route_index: Option<RouteIndex>,
    active_github_rules: Option<HashSet<String>>,
    removed_tickets: Option<HashSet<String>>,
}

impl<'a> RefreshRoutes<'a> {
    pub(super) fn new(connection: &'a Connection) -> Self {
        Self {
            connection,
            route_index: None,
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
                    .collect::<Result<HashSet<_>, _>>()?;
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
        let index = match &self.route_index {
            Some(index) => index,
            None => self.route_index.insert(RouteIndex::load(self.connection)?),
        };
        Ok(index.select(affinity, provider, part))
    }
}
