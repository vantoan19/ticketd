//! Freshness and availability of synchronized sources.
//!
//! Two facts are persisted so a restart or an offline launch tells the truth:
//!
//! - per ticket, `source_sync.failing_since`: the time of the first failed
//!   attempt in the current streak (NULL once a refresh confirms the ticket);
//! - per provider, `source_status`: the last run's attempt time, last success,
//!   current error and streak start, and the earliest time the source asked to
//!   be contacted again (rate limit). This exists even when no ticket is
//!   tracked yet, so a failed first discovery is not mistaken for "nothing
//!   matched".
//!
//! # Source unavailable
//!
//! An externally owned ticket is *Source unavailable* exactly when its latest
//! recorded refresh attempt failed with a code for which
//! [`FailureCode::is_unavailable`] is true, and it stays so until a later attempt confirms the ticket. The state
//! is derived from `source_sync.last_error_code` and is never stored as its own
//! flag, so it cannot drift from the error that caused it. It never changes the
//! ticket's content, status or ownership, and it has no grace period.
//! A rate limit is *delayed*, not unavailable.

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};

const LEGACY_SOURCE_STATUS: Table = Table::exported_with_omissions(
    "source_status",
    "provider, last_attempt_at, last_refreshed_at, error_code, error_message, failing_since, retry_after, last_checked_tickets",
    &[
        (
            "partial_message",
            "the last run's partial-read message, as documented in docs/contracts/export.md",
        ),
        (
            "read_partitions",
            "which repositories the last runs covered; refresh bookkeeping like the partial-read message",
        ),
    ],
    Moves,
).legacy_export_order(51);

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[LEGACY_SOURCE_STATUS],
    migrations: &[Migration {
        id: "source.order-rate-limit-holds",
        requires: &[],
        apply: |transaction| {
            for table in [
                "source_connection_status",
                "github_repository_status",
                "github_tracked_status",
            ] {
                crate::format::add_column_if_missing(
                    transaction,
                    table,
                    "retry_attempt_at",
                    "TEXT",
                )?;
            }
            Ok(())
        },
        tables: &[],
    }],
};

use super::configured_storage::{self, status_queries};
use super::tracking::{RefreshAttempt, older_observation};
use std::collections::{BTreeSet, HashSet};

use chrono::{DateTime, Datelike, SecondsFormat, TimeDelta, Timelike, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{FailureScope, RefreshFailure, SourceFailure, contract::FailureCode};
use crate::{Error, Workspace};

/// Used when a rate-limited source does not give a usable deadline.
const DEFAULT_RATE_LIMIT: TimeDelta = TimeDelta::minutes(5);
/// Hard ceiling on how long any source can pause its own automatic refresh.
const MAX_RATE_LIMIT: TimeDelta = TimeDelta::hours(1);
pub(super) const MAX_RATE_LIMIT_SECS: u64 = MAX_RATE_LIMIT.num_seconds() as u64;

pub(super) struct RateLimitHold {
    until: String,
    ceiling: String,
    pub(super) seconds: u64,
}

impl RateLimitHold {
    pub(super) fn new(received_at: Option<&str>, requested: Option<u64>) -> Self {
        let received = match received_at {
            Some(time) => DateTime::parse_from_rfc3339(time)
                .ok()
                .map(|time| time.with_timezone(&Utc)),
            None => Some(Utc::now()),
        };
        let fallback = DEFAULT_RATE_LIMIT.num_seconds() as u64;
        let seconds = requested.map_or(fallback, |seconds| seconds.min(MAX_RATE_LIMIT_SECS));
        let (until, seconds, ceiling) = received
            .and_then(|received| {
                let (until, seconds) = retry_deadline(received, seconds)
                    .map(|until| (until, seconds))
                    .or_else(|| {
                        retry_deadline(received, fallback).map(|until| (until, fallback))
                    })?;
                let ceiling = retry_deadline(received, MAX_RATE_LIMIT_SECS).unwrap_or(until);
                Some((until, seconds, ceiling))
            })
            .unwrap_or_else(|| {
                let now = Utc::now();
                (now + DEFAULT_RATE_LIMIT, fallback, now + MAX_RATE_LIMIT)
            });
        Self {
            until: until.to_rfc3339_opts(SecondsFormat::Millis, true),
            ceiling: ceiling.to_rfc3339_opts(SecondsFormat::Millis, true),
            seconds,
        }
    }
}

fn retry_deadline(received: DateTime<Utc>, seconds: u64) -> Option<DateTime<Utc>> {
    let delay = TimeDelta::try_seconds(i64::try_from(seconds.min(MAX_RATE_LIMIT_SECS)).ok()?)?;
    received.checked_add_signed(delay).filter(|until| {
        // SQLite's date functions need a four-digit year and do not accept leap
        // seconds. The scheduler uses nonnegative seconds since the Unix epoch.
        until.year() <= 9999 && until.timestamp() >= 0 && until.nanosecond() < 1_000_000_000
    })
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Why and since when a ticket cannot be refreshed. Present only while it can't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceUnavailable {
    pub code: String,
    pub message: String,
    /// When the first failed attempt of the current streak happened.
    pub since: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// How a source is doing, decided here so clients only choose the wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceHealth {
    /// No refresh has run yet.
    Waiting,
    /// The last run read the source and every tracked ticket.
    Synced,
    /// The source asked to be contacted later (rate limiting).
    Delayed,
    /// The last run could not read the source as a whole.
    Unavailable,
    /// The source was read, but some tickets or some of the discovery rules
    /// (a repository) could not be.
    Partial,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The last refresh outcome of one source, as persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceStatus {
    pub provider: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    pub health: SourceHealth,
    pub last_attempt_at: Option<String>,
    /// The last run in which the source could be read.
    pub last_refreshed_at: Option<String>,
    /// Unique issues checked in the last accepted whole-provider read. Unknown
    /// for older workspaces or until the first successful or partial run.
    #[serde(default)]
    pub last_checked_tickets: Option<u32>,
    /// Tickets currently owned by this source, including tickets in the trash.
    #[serde(default)]
    pub tracked_tickets: u32,
    /// Why the last run could not read the source, if it could not.
    pub error: Option<SourceFailure>,
    /// When the current streak of failed runs began.
    pub failing_since: Option<String>,
    /// The earliest time the source asked to be contacted again.
    pub retry_after: Option<String>,
    /// Tracked tickets that currently read Source unavailable.
    pub unavailable_tickets: u32,
    /// The parts of the discovery rules the last run could not read, when it
    /// read the rest.
    pub partial_message: Option<String>,
}

/// Step 25: the failure streak per ticket and the per-source status.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE source_sync ADD COLUMN failing_since TEXT; \
         CREATE TABLE source_status (\
            provider TEXT PRIMARY KEY, \
            last_attempt_at TEXT, \
            last_refreshed_at TEXT, \
            error_code TEXT, \
            error_message TEXT, \
            failing_since TEXT, \
            retry_after TEXT);",
    )?;
    Ok(())
}

pub(crate) fn migrate_run_counts(connection: &Connection) -> Result<(), Error> {
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('source_status') WHERE name = 'last_checked_tickets')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        connection
            .execute_batch("ALTER TABLE source_status ADD COLUMN last_checked_tickets INTEGER")?;
    }
    Ok(())
}

/// Format version 82: `read_partitions`, the parts of a source that have been read, as a JSON list, so the first read of each
/// can be told from the ones that follow. NULL for a source last read before
/// this was kept; [`read_partitions`] says what counts as read then. It replaces
/// `refreshed_configuration`, which only unreleased builds kept.
pub(crate) fn migrate_read_partitions(connection: &Connection) -> Result<(), Error> {
    let has = |column: &str| {
        connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('source_status') WHERE name = ?1)",
            [column],
            |row| row.get::<_, bool>(0),
        )
    };
    if has("refreshed_configuration")? {
        connection
            .execute_batch("ALTER TABLE source_status DROP COLUMN refreshed_configuration")?;
    }
    if !has("read_partitions")? {
        connection.execute_batch("ALTER TABLE source_status ADD COLUMN read_partitions TEXT")?;
    }
    Ok(())
}

pub(super) fn scoped_partition(partition: &str, scope: &str) -> String {
    let mut partition = partition.replace('%', "%25").replace('?', "%3F");
    if !scope.is_empty() {
        partition.push('?');
        partition.push_str(scope);
    }
    partition
}

/// The parts of `provider` that have been read. For a source read before they
/// were kept, those are the parts tickets were already imported from
/// (`imported`): a part nothing came from is read again as if for the first time.
pub(crate) fn read_partitions(
    connection: &Connection,
    connection_id: &str,
    imported: Option<&HashSet<String>>,
) -> Result<HashSet<String>, Error> {
    let (queries, id) = status_queries(connection_id);
    let stored: Option<(Option<String>, bool)> = connection
        .query_row(queries.partitions, [id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    Ok(match stored {
        Some((Some(kept), _)) => serde_json::from_str(&kept)?,
        Some((None, true)) => imported.cloned().unwrap_or_default(),
        Some((None, false)) | None => HashSet::new(),
    })
}

/// What one provider's run found, for [`record_run`].
pub(crate) struct ProviderRun {
    pub provider: String,
    pub connection_id: String,
    pub failure: Option<SourceFailure>,
    /// Discovery rules the run skipped because they could not be read.
    pub skipped: Vec<String>,
    /// The parts of the source the run read in full, and the ones it skipped.
    pub read_partitions: Vec<String>,
    pub skipped_partitions: Vec<String>,
    pub checked_tickets: u32,
}

/// Records each provider's run in the refresh write transaction. A run that
/// started before the one already recorded is older news and changes nothing.
/// A successful run leaves as read the parts it read, and the parts it skipped
/// that `read_before` holds: a part that cannot be read for a while stays read,
/// one that was never read stays unread, and one no longer asked for is
/// forgotten, so adding it again is a first read again. A successful run also
/// clears rate-limit holds from attempts no newer than that run.
pub(super) fn record_run(
    connection: &Connection,
    run: &ProviderRun,
    read_before: &HashSet<String>,
    attempt: RefreshAttempt<'_>,
) -> Result<(), Error> {
    let (queries, id) = status_queries(&run.connection_id);
    if !connection_attempt_permitted(
        connection,
        &run.connection_id,
        queries.last_attempt,
        id,
        attempt,
    )? {
        return Ok(());
    }
    let now = attempt.started_at;
    match &run.failure {
        None => {
            let read: BTreeSet<&String> = run
                .read_partitions
                .iter()
                .chain(
                    run.skipped_partitions
                        .iter()
                        .filter(|part| read_before.contains(*part)),
                )
                .collect();
            let read = serde_json::to_string(&read)?;
            let partial = (!run.skipped.is_empty()).then(|| run.skipped.join("; "));
            connection.execute(
                queries.success,
                params![id, now, partial, run.checked_tickets, read],
            )?;
        }
        Some(failure) => {
            connection.execute(
                queries.failure,
                params![id, now, failure.code, failure.message],
            )?;
        }
    }
    record_connection_attempt_seq(connection, &run.connection_id, attempt.seq)?;
    Ok(())
}

fn connection_attempt_permitted(
    connection: &Connection,
    connection_id: &str,
    last_attempt_query: &str,
    row_id: &str,
    attempt: RefreshAttempt<'_>,
) -> Result<bool, Error> {
    let stored_seq: Option<i64> = connection
        .prepare_cached(
            "SELECT last_attempt_seq FROM source_connection_refresh_observations WHERE connection_id = ?1",
        )?
        .query_row([connection_id], |row| row.get(0))
        .optional()?;
    if stored_seq.is_some_and(|recorded| attempt.seq <= recorded) {
        return Ok(false);
    }
    if attempt.explicit_clock || stored_seq.is_none() {
        let last_attempt: Option<String> = connection
            .prepare_cached(last_attempt_query)?
            .query_row([row_id], |row| row.get(0))
            .optional()?
            .flatten();
        if last_attempt
            .as_deref()
            .is_some_and(|recorded| older_observation(attempt.started_at, recorded))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn record_connection_attempt_seq(
    connection: &Connection,
    connection_id: &str,
    seq: i64,
) -> Result<(), Error> {
    connection
        .prepare_cached(
            "INSERT INTO source_connection_refresh_observations (connection_id, last_attempt_seq) \
             VALUES (?1, ?2) \
             ON CONFLICT(connection_id) DO UPDATE SET last_attempt_seq = excluded.last_attempt_seq \
             WHERE source_connection_refresh_observations.last_attempt_seq < excluded.last_attempt_seq",
        )?
        .execute(params![connection_id, seq])?;
    Ok(())
}

pub(super) fn record_hold(
    connection: &Connection,
    id: &str,
    hold: &RateLimitHold,
    started_at: &str,
) -> Result<(), Error> {
    let (queries, id) = status_queries(id);
    // A ticket-only attempt can set a hold without recording a full run.
    connection.execute(
        queries.hold,
        params![id, hold.until, hold.ceiling, started_at],
    )?;
    Ok(())
}

impl super::RefreshReport {
    /// The source could not be read as a whole (discovery failed, it is unreachable,
    /// rate limiting, or rejecting credentials), as opposed to single issues that
    /// are gone or inaccessible. Schedulers back off on this and not on the latter.
    pub fn interrupted_by_source(&self) -> bool {
        self.failures.iter().any(RefreshFailure::interrupts)
    }

    /// The longest wait a rate-limited source asked for, in seconds.
    pub fn retry_after_secs(&self) -> Option<u64> {
        self.failures
            .iter()
            .filter_map(|f| f.retry_after_secs)
            .max()
    }
}

impl RefreshFailure {
    pub(super) fn interrupts(&self) -> bool {
        match self.scope {
            FailureScope::Source => true,
            FailureScope::Ticket => {
                // An unknown code is not trusted to be harmless.
                FailureCode::parse(&self.code).is_none_or(FailureCode::interrupts_source)
            }
            FailureScope::Partition | FailureScope::Conversation => false,
        }
    }
}

fn health_of(
    error: Option<&SourceFailure>,
    attempted: bool,
    unavailable_tickets: u32,
    partial: bool,
) -> SourceHealth {
    match error {
        Some(failure) if FailureCode::parse(&failure.code) == Some(FailureCode::RateLimited) => {
            SourceHealth::Delayed
        }
        Some(_) => SourceHealth::Unavailable,
        None if !attempted => SourceHealth::Waiting,
        None if unavailable_tickets > 0 || partial => SourceHealth::Partial,
        None => SourceHealth::Synced,
    }
}

pub(super) struct ScheduledConnection {
    pub(super) id: String,
    pub(super) hold_until: u64,
    pub(super) last_success_millis: Option<u64>,
}

impl Workspace {
    /// Each saved or previously run source's persisted status, by provider.
    pub fn source_statuses(&self) -> Result<Vec<SourceStatus>, Error> {
        self.read(Self::read_source_statuses)
    }

    fn read_source_statuses(&self) -> Result<Vec<SourceStatus>, Error> {
        let sources = super::refresh_sources_configuration(&self.connection)?;
        let (mut statement, jobs) = configured_storage::status_catalog(&self.connection, &sources)?;
        let mut counts = std::collections::HashMap::<(String, Option<String>), (u32, u32)>::new();
        for ticket in configured_storage::tracked(&self.connection, None)? {
            let id = ticket
                .connection(&sources)
                .map(|source| source.saved.id.clone());
            let public_id = id
                .as_deref()
                .and_then(configured_storage::public_connection_id)
                .map(str::to_owned);
            let count = counts.entry((ticket.provider, public_id)).or_default();
            count.0 += 1;
            if id.is_none()
                || ticket
                    .error_code
                    .as_deref()
                    .and_then(FailureCode::parse)
                    .is_some_and(|code| code != FailureCode::NotConfigured && code.is_unavailable())
            {
                count.1 += 1;
            }
        }
        let mut rows = statement
            .query_map([jobs], |row| {
                let code: Option<String> = row.get(3)?;
                let message: Option<String> = row.get(4)?;
                let attempted: Option<String> = row.get(1)?;
                let provider: String = row.get(0)?;
                let connection_id: Option<String> = row.get(9)?;
                let (tracked_tickets, unavailable_tickets) = counts
                    .get(&(provider.clone(), connection_id.clone()))
                    .copied()
                    .unwrap_or_default();
                let partial_message: Option<String> = row.get(7)?;
                let error = code.map(|code| SourceFailure {
                    code,
                    message: message.unwrap_or_default(),
                });
                let has_healthy_job: bool = row.get(10)?;
                let hold_has_priority: bool = row.get(11)?;
                let health = if hold_has_priority {
                    SourceHealth::Delayed
                } else if has_healthy_job && error.is_some() {
                    SourceHealth::Partial
                } else {
                    health_of(
                        error.as_ref(),
                        attempted.is_some(),
                        unavailable_tickets,
                        partial_message.is_some(),
                    )
                };
                Ok(SourceStatus {
                    provider,
                    connection_id,
                    health,
                    last_attempt_at: attempted,
                    last_refreshed_at: row.get(2)?,
                    last_checked_tickets: row.get(8)?,
                    tracked_tickets,
                    error,
                    failing_since: row.get(5)?,
                    retry_after: row.get(6)?,
                    unavailable_tickets,
                    partial_message,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.retain(|status| {
            status.connection_id.is_some()
                || configured_storage::is_aggregate_source(&status.provider)
                || status.tracked_tickets > 0
                || !sources
                    .iter()
                    .any(|source| source.saved.provider == status.provider)
        });
        Ok(rows)
    }

    pub(super) fn source_schedule(&self) -> Result<Vec<ScheduledConnection>, Error> {
        self.read(|workspace| {
            let connection = &workspace.connection;
            let mut jobs = super::refresh_sources_configuration(connection)?
                .into_iter()
                .map(|job| job.saved.id)
                .collect::<Vec<_>>();
            jobs.extend(configured_storage::pending_reconciliation_jobs(connection)?);
            jobs.into_iter()
                .map(|job| {
                    let (queries, id) = status_queries(&job);
                    let (hold, last_success): (Option<i64>, Option<String>) = connection
                        .prepare_cached(queries.timing)?
                        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
                        .optional()?
                        .unwrap_or_default();
                    Ok(ScheduledConnection {
                        id: job,
                        hold_until: hold.and_then(|time| u64::try_from(time).ok()).unwrap_or(0),
                        last_success_millis: last_success
                            .and_then(|time| DateTime::parse_from_rfc3339(&time).ok())
                            .and_then(|time| u64::try_from(time.timestamp_millis()).ok()),
                    })
                })
                .collect()
        })
    }

    /// Caps any persisted rate-limit hold beyond `MAX_RATE_LIMIT` from `now_secs`
    /// down to that one-hour ceiling so scheduling and status reads agree.
    pub(super) fn clamp_source_holds(&mut self, now_secs: u64) -> Result<usize, Error> {
        let Some(received) = i64::try_from(now_secs)
            .ok()
            .and_then(|secs| DateTime::from_timestamp(secs, 0))
        else {
            return Ok(0);
        };
        let Some(ceiling) = retry_deadline(received, MAX_RATE_LIMIT_SECS) else {
            return Ok(0);
        };
        let ceiling = ceiling.to_rfc3339_opts(SecondsFormat::Millis, true);
        configured_storage::cap_holds(&self.connection, &ceiling)
    }

    /// The latest time, in seconds since the Unix epoch, before which any source
    /// asked not to be contacted again. `None` when no hold is recorded.
    pub fn source_hold_until(&self) -> Result<Option<u64>, Error> {
        configured_storage::latest_hold(&self.connection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_hold_caps_extreme_values_and_keeps_five_minute_default() {
        let received = "2026-02-01T00:00:00Z";

        let none = RateLimitHold::new(Some(received), None);
        assert_eq!(none.seconds, 300);
        assert_eq!(none.until, "2026-02-01T00:05:00.000Z");

        let within = RateLimitHold::new(Some(received), Some(600));
        assert_eq!(within.seconds, 600);
        assert_eq!(within.until, "2026-02-01T00:10:00.000Z");

        let at_cap = RateLimitHold::new(Some(received), Some(3600));
        assert_eq!(at_cap.seconds, 3600);
        assert_eq!(at_cap.until, "2026-02-01T01:00:00.000Z");

        for huge in [
            3601,
            315_360_000,
            253_402_300_800,
            i64::MAX as u64,
            u64::MAX,
        ] {
            let hold = RateLimitHold::new(Some(received), Some(huge));
            assert_eq!(hold.seconds, 3600, "requested={huge}");
            assert_eq!(hold.until, "2026-02-01T01:00:00.000Z", "requested={huge}");
        }

        // A timestamp whose 1-hour ceiling crosses year 9999 still falls back safely.
        let near_end = RateLimitHold::new(Some("9999-12-31T23:30:00Z"), Some(u64::MAX));
        assert_eq!(near_end.seconds, 300);
        assert_eq!(near_end.until, "9999-12-31T23:35:00.000Z");
    }
}
