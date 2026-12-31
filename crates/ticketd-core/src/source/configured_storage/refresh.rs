//! GitHub-only refresh and legacy identity reconciliation.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Ticket, Workspace};

use super::super::{
    self as source, ConfigValues, ConfiguredSource, Engine, ExternalIdentity, ExternalIssue,
    ExternalRef, FetchedIssue, SourceError, SourceFailure, github,
};
use super::{
    DiscoveryRead, FailureScope, Found, Gathered, ProviderRun, RefreshTransfers, Tracked,
    failure_of, older_observation, refresh_failure, ticket_for_identity,
};

/// Preload reconcilable legacy GitHub identities (`external_id` starting with `'@'`)
/// in one index range query so per-issue checks skip SQLite in O(1) when none exist.
pub(super) fn preload_unverified_github_identities(
    connection: &Connection,
) -> Result<HashMap<String, String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT t.reference, i.external_id, i.locator, i.url FROM external_identities i
         JOIN tickets t ON t.id = i.ticket_id
         WHERE i.provider = ?1 AND i.external_id >= '@' AND i.external_id < 'A'",
    )?;
    let rows = statement.query_map([github::PROVIDER], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut preloaded = HashMap::new();
    for row in rows {
        let (reference, id, locator, url) = row?;
        if reconcilable_github_id(&id, &locator, &url).is_some() {
            preloaded.insert(id, reference);
        }
    }
    Ok(preloaded)
}

/// A legacy issue and a discovery result may describe the same issue. Hold
/// imports until a person confirms the host, including for tickets now local.
/// The issue may have moved while retaining its database ID.
pub(super) fn unverified_identity_match_preloaded(
    connection: &Connection,
    identity: &ExternalIdentity,
    preloaded: &HashMap<String, String>,
) -> Result<Option<String>, Error> {
    if preloaded.is_empty() {
        return Ok(None);
    }
    let Some(site) =
        github::issue_id_site(&identity.id).filter(|_| identity.provider == github::PROVIDER)
    else {
        return Ok(None);
    };
    let host = github::site_host(site);
    let database_id = identity.id.rsplit(':').next().unwrap_or(&identity.id);
    let matched = preloaded.get(&format!("@:{database_id}")).or_else(|| {
        (host != site)
            .then(|| format!("@{host}:{database_id}"))
            .and_then(|key| preloaded.get(&key))
    });
    let Some(reference) = matched else {
        return Ok(None);
    };
    if ticket_for_identity(connection, identity)?.is_some() {
        return Ok(None);
    }
    Ok(Some(reference.clone()))
}

fn reconcilable_github_id<'a>(id: &'a str, locator: &str, url: &str) -> Option<&'a str> {
    github::unverified_issue_id(id).or_else(|| {
        let (scope, number) = id.strip_prefix('@')?.rsplit_once(':')?;
        (github::issue_id_site(id)? == github::site_host(scope)
            && github::issue_site_from_url(locator, url).is_none())
        .then_some(number)
    })
}

pub(super) fn github_host_confirmation(reference: &str) -> String {
    format!(
        "Confirm the GitHub issue URL for {reference} with `ticketd source reconcile-github {reference} --issue URL`"
    )
}

fn issue_opened_at(time: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|time| time.to_utc())
}

impl Workspace {
    /// Verifies a legacy GitHub issue's host and current location with its saved
    /// stable ID and a person-supplied URL. Only provenance is repaired.
    pub fn reconcile_github_issue(
        &mut self,
        engine: &Engine,
        reference: &str,
        issue_url: &str,
    ) -> Result<Ticket, Error> {
        let invalid = |message: String| {
            SourceError::InvalidConfiguration(vec![source::FieldIssue::for_field("issue", message)])
        };
        let ticket = self.show_ticket(reference)?;
        if ticket.trashed {
            return Err(Error::Trashed(reference.to_owned()));
        }
        let (source, database_id) = ticket
            .source
            .as_ref()
            .filter(|source| source.provider == github::PROVIDER)
            .and_then(|source| {
                reconcilable_github_id(&source.id, &source.locator, &source.url)
                    .map(|id| (source, id))
            })
            .ok_or_else(|| {
                invalid(format!(
                    "{reference} has no GitHub issue with an unverified host"
                ))
            })?;
        let issue_url = issue_url.trim();
        let (locator, repository) =
            github::issue_location_from_url(issue_url).ok_or_else(|| {
                invalid(format!(
                    "use the full current GitHub issue URL for {reference}"
                ))
            })?;
        let (_, destination) = repository
            .split_once('/')
            .ok_or_else(|| invalid("the GitHub issue URL has no repository".into()))?;
        let host = github::issue_site_from_url(&locator, issue_url)
            .ok_or_else(|| invalid("the GitHub issue URL has no site".into()))?;
        if github::issue_id_host(&source.id)
            .is_some_and(|stored| stored != github::site_host(&host))
        {
            return Err(invalid("use a URL on the saved GitHub host".into()).into());
        }
        let expected = github::scope_legacy_issue_id(database_id, Some(&host))
            .ok_or_else(|| invalid(format!("{reference} has an invalid saved GitHub issue ID")))?;
        let partition = github::partition_name(Some(&host), destination);
        let sources = source::configured_sources(&self.connection)?;
        let mut candidates = Vec::new();
        for source in sources
            .iter()
            .filter(|source| source.saved.provider == github::PROVIDER)
        {
            let scoped = source.bind(engine);
            if source.verify_effective_site(&scoped).is_ok()
                && scoped.issue_site(github::PROVIDER)?.as_deref() == Some(host.as_str())
            {
                candidates.push(source);
            }
        }
        let integration;
        let saved = if let Some(source) = candidates
            .iter()
            .copied()
            .find(|source| source.derived.partitions.contains(&partition))
            .or_else(|| candidates.first().copied())
        {
            source
        } else {
            integration = source::github_integration::workflow_target(
                &self.connection,
                &host,
                ticket.project_id.as_deref(),
                &[destination.to_owned()],
            )?;
            &integration
        };
        let (scoped, _) = saved.check(engine)?;
        let issue = scoped.locate(
            github::PROVIDER,
            &saved.saved.config,
            destination,
            issue_url,
        )?;
        if issue.reference.identity.id != expected
            || !issue.reference.locator.eq_ignore_ascii_case(&locator)
        {
            return Err(invalid(format!(
                "GitHub did not confirm the saved issue ID at the supplied URL for {reference}"
            ))
            .into());
        }

        crate::write_scope::run(&self.connection, |transaction| {
            let id = transaction.editable(reference)?;
            if if source::github_integration::is_integration_target(saved) {
                let current = crate::read_ticket(transaction, reference)?;
                source::github_integration::workflow_target(
                    transaction,
                    &host,
                    current.project_id.as_deref(),
                    &[],
                )?
                .revision
                    != saved.revision
            } else {
                !source::configured_source(transaction, &saved.saved.id)?
                    .is_some_and(|current| current.revision == saved.revision)
            } {
                return Err(source::stale_source());
            }
            if let Some(owner) = ticket_for_identity(transaction, &issue.reference.identity)? {
                if owner == id && id == ticket.id {
                    // A second confirmation of the same issue finished first.
                    return crate::read_ticket(transaction, reference);
                }
                let owner_ref: String = transaction.query_row(
                    "SELECT reference FROM tickets WHERE id = ?1",
                    [&owner],
                    |row| row.get(0),
                )?;
                return Err(invalid(format!("this issue is already linked to {owner_ref}")).into());
            }
            if id != ticket.id
                || transaction.execute(
                    "UPDATE external_identities SET external_id = ?2, locator = ?3, display = ?4, url = ?5, repository = ?6, partition = ?7
                     WHERE ticket_id = ?1 AND provider = ?8 AND external_id = ?9 AND locator = ?10",
                    params![
                        id,
                        expected,
                        issue.reference.locator,
                        issue.display,
                        issue_url,
                        repository,
                        issue.reference.partition,
                        github::PROVIDER,
                        source.id,
                        source.locator
                    ],
                )? == 0
            {
                return Err(invalid(format!(
                    "{reference} changed while GitHub was being checked"
                ))
                .into());
            }
            transaction.execute(
                "UPDATE source_sync SET discovery_matches = NULL WHERE ticket_id = ?1",
                [&id],
            )?;
            // GitHub returned a canonical target on the same host as its duplicate.
            // The confirmed host is evidence for this ticket's saved target only.
            let target: Option<String> = transaction.query_row(
                "SELECT external_id FROM external_duplicate_targets WHERE ticket_id = ?1 AND provider = ?2",
                params![id, github::PROVIDER],
                |row| row.get(0),
            ).optional()?;
            if let Some(scoped) = target
                .as_deref()
                .and_then(github::unverified_issue_id)
                .and_then(|id| github::scope_legacy_issue_id(id, Some(&host)))
            {
                transaction.execute(
                    "UPDATE external_duplicate_targets SET external_id = ?2 WHERE ticket_id = ?1",
                    params![id, scoped],
                )?;
            }
            crate::read_ticket(transaction, reference)
        })
    }
}

fn github_identities(connection: &Connection) -> Result<HashSet<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT external_id FROM external_identities WHERE provider = ?1")?
        .query_map([github::PROVIDER], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(super) fn transfer_rechecks(
    connection: &Connection,
    discovered: &[(Option<&ConfiguredSource>, &str, DiscoveryRead)],
    tracked: &[Tracked],
) -> Result<HashMap<String, Vec<String>>, Error> {
    // The two sides of a GitHub transfer can appear in repository lists
    // read by different connections in the same refresh.
    let github_discovered: Vec<_> = discovered
        .iter()
        .filter(|(_, provider, _)| *provider == github::PROVIDER)
        .flat_map(|(_, _, batch)| &batch.gathered.issues)
        .collect();
    Ok(
        if !github_discovered.is_empty()
            && tracked
                .iter()
                .any(|ticket| ticket.provider == github::PROVIDER)
        {
            github_transfer_rechecks(&github_discovered, tracked, &github_identities(connection)?)
        } else {
            HashMap::new()
        },
    )
}

pub(super) fn fetch_tracked_issue(
    engine: &Engine,
    config: &ConfigValues,
    ticket: &Tracked,
    reference: &ExternalRef,
) -> Result<FetchedIssue, SourceError> {
    if ticket.provider == github::PROVIDER
        && github::unverified_issue_id(&ticket.external_id).is_some()
    {
        return Err(SourceError::NotFound(github_host_confirmation(
            &ticket.reference,
        )));
    }
    engine.fetch_tracked(&ticket.provider, config, reference)
}

pub(super) fn discovery_can_update(provider: &str, host: Option<&str>, id: &str) -> bool {
    provider != github::PROVIDER || host.is_some_and(|host| github::issue_id_site(id) == Some(host))
}

pub(super) fn record_tracked_read(
    gathered: &mut Gathered,
    ticket: &Tracked,
    read: FetchedIssue,
    index: usize,
    seen: &mut HashSet<String>,
    retired: &mut HashSet<String>,
) -> Option<ExternalIssue> {
    let issue = read.issue;
    let id = &issue.reference.identity.id;
    let key = (ticket.provider.clone(), id.clone());
    if read.transferred_from.is_some() {
        seen.remove(&ticket.external_id);
        seen.insert(id.clone());
        retired.insert(ticket.external_id.clone());
        let transfer = gathered.transfers.entry(key).or_default();
        if transfer.origins.is_empty() {
            transfer.independent = gathered.issues.get(index).cloned();
        }
        transfer.origins.push(ticket.clone());
    } else if let Some(transfer) = gathered.transfers.get_mut(&key) {
        transfer.independent = Some(issue);
        return None;
    }
    Some(issue)
}

pub(super) fn collect_transfers(
    tracked: &[Tracked],
    jobs: &[&ConfiguredSource],
    sources: &[ConfiguredSource],
    rechecks: &HashMap<String, Vec<String>>,
    gathered: &mut [(Option<&ConfiguredSource>, Gathered)],
    received_at: &dyn Fn() -> Option<String>,
) -> Result<(RefreshTransfers, HashSet<String>), Error> {
    let mut transfers = RefreshTransfers::default();
    let mut held = hold_transfers_from_inactive_origins(
        tracked,
        jobs,
        sources,
        rechecks,
        gathered,
        received_at,
    )?;
    for (_, batch) in gathered {
        for (destination, transfer) in &batch.transfers {
            transfers.retired.extend(
                transfer
                    .origins
                    .iter()
                    .map(|origin| (origin.provider.clone(), origin.external_id.clone())),
            );
            transfers
                .origins_by_destination
                .entry(destination.clone())
                .or_default()
                .extend(transfer.origins.iter().cloned());
        }
        held.extend(batch.held_transfers.drain());
    }
    held.retain(|id| {
        !transfers
            .origins_by_destination
            .contains_key(&(github::PROVIDER.into(), id.clone()))
    });
    Ok((transfers, held))
}

// Keep a repository's first read incomplete while it contains a potential
// transfer whose comparison could not be completed.
pub(super) fn suppress_unconfirmed_transfers(gathered: &mut Gathered, held: &HashSet<String>) {
    let mut suppressed = false;
    gathered.issues.retain(|issue| {
        let identity = &issue.reference.identity;
        let keep = identity.provider != github::PROVIDER || !held.contains(&identity.id);
        suppressed |= !keep;
        keep
    });
    if !suppressed {
        return;
    }
    gathered.discovery.clear();
    for run in &mut gathered.runs {
        let skipped_before = run.skipped_partitions.len();
        for id in held {
            if let Some(part) = gathered
                .partitions
                .get(&(github::PROVIDER.into(), id.clone()))
                && run.read_partitions.contains(part)
            {
                run.read_partitions.retain(|read| read != part);
                run.skipped_partitions.push(part.clone());
            }
        }
        if run.skipped.is_empty() && run.skipped_partitions.len() > skipped_before {
            run.skipped.push(
                "a possible GitHub issue transfer is waiting for its original connection".into(),
            );
        }
    }
}

/// Compare new IDs with same-host origins whose saved or discovered opening
/// time matches. The matching date only identifies candidates for a direct read.
fn github_transfer_rechecks(
    discovered: &[&ExternalIssue],
    tracked: &[Tracked],
    known: &HashSet<String>,
) -> HashMap<String, Vec<String>> {
    let observations: HashMap<_, _> = discovered
        .iter()
        .map(|issue| (issue.reference.identity.id.as_str(), *issue))
        .collect();
    let mut origins_by_opened: HashMap<_, Vec<_>> = HashMap::new();
    for ticket in tracked
        .iter()
        .filter(|ticket| ticket.provider == github::PROVIDER)
    {
        let id = ticket.external_id.as_str();
        let Some(host) = github::issue_id_site(id) else {
            continue;
        };
        let Ok((repository, _)) = github::split_locator(&ticket.locator) else {
            continue;
        };
        let opened = ticket
            .opened_at
            .as_deref()
            .and_then(issue_opened_at)
            .or_else(|| {
                observations
                    .get(id)
                    .and_then(|issue| issue_opened_at(&issue.created_at))
            });
        if let Some(opened) = opened {
            origins_by_opened
                .entry((host, opened))
                .or_default()
                .push((repository, id));
        }
    }

    let mut rechecks: HashMap<String, Vec<String>> = HashMap::new();
    for issue in discovered {
        let id = &issue.reference.identity.id;
        if known.contains(id) {
            continue;
        }
        let Some((_, repository)) = issue
            .repository
            .as_deref()
            .and_then(|remote| remote.split_once('/'))
        else {
            continue;
        };
        let Some(opening) = github::issue_id_site(id).zip(issue_opened_at(&issue.created_at))
        else {
            continue;
        };
        if let Some(origins) = origins_by_opened.get(&opening) {
            for (_, origin) in origins
                .iter()
                .filter(|(other, _)| !other.eq_ignore_ascii_case(repository))
            {
                rechecks
                    .entry((*origin).to_owned())
                    .or_default()
                    .push(id.clone());
            }
        }
    }
    rechecks
}

/// A selected destination can rule out a transfer by reading the saved
/// origin with its own credential. Keep a possible transfer for the origin's
/// connection to apply, preserving its route and its refresh schedule.
fn hold_transfers_from_inactive_origins(
    tracked: &[Tracked],
    jobs: &[&source::ConfiguredSource],
    sources: &[source::ConfiguredSource],
    rechecks: &HashMap<String, Vec<String>>,
    gathered: &mut [(Option<&source::ConfiguredSource>, Gathered)],
    received_at: &dyn Fn() -> Option<String>,
) -> Result<HashSet<String>, Error> {
    let mut held = HashSet::new();
    let router = super::SourceRouter::new(sources);
    for origin in tracked
        .iter()
        .filter(|ticket| ticket.provider == github::PROVIDER)
    {
        let Some(destinations) = rechecks.get(&origin.external_id) else {
            continue;
        };
        if router
            .connection(origin)
            .is_some_and(|source| jobs.iter().any(|job| job.saved.id == source.saved.id))
        {
            continue;
        }
        // Respect an explicit pause after removing the origin's connection.
        let destination_source = (!origin.removed)
            .then(|| {
                gathered.iter_mut().find(|(source, batch)| {
                    source.is_some()
                        && batch.conversation_engine.is_some()
                        && batch.retry_limit.is_none()
                        && batch.issues.iter().any(|issue| {
                            issue.reference.identity.provider == github::PROVIDER
                                && destinations.contains(&issue.reference.identity.id)
                        })
                })
            })
            .flatten();
        if let Some((Some(source), batch)) = destination_source
            && let Some(engine) = &batch.conversation_engine
        {
            engine.check_refresh_canceled()?;
            let reference = ExternalRef {
                identity: ExternalIdentity {
                    provider: origin.provider.clone(),
                    id: origin.external_id.clone(),
                },
                locator: origin.locator.clone(),
                partition: origin.partition.clone(),
            };
            match engine.fetch_tracked(github::PROVIDER, &source.saved.config, &reference) {
                Ok(read) if read.transferred_from.is_none() => continue,
                Ok(read) => {
                    let id = &read.issue.reference.identity.id;
                    let matching_opening = origin
                        .opened_at
                        .as_deref()
                        .and_then(issue_opened_at)
                        .zip(issue_opened_at(&read.issue.created_at))
                        .is_some_and(|(saved, observed)| saved == observed);
                    if matching_opening && destinations.contains(id) {
                        held.insert(id.clone());
                        continue;
                    }
                    // The saved path may have been reused. Keep the actual
                    // candidates pending without suppressing the redirect target.
                }
                Err(error) => {
                    let failure = refresh_failure(&error, &mut batch.retry_limit, received_at);
                    batch.failures.push(Found {
                        scope: FailureScope::Partition,
                        reference: Some(origin.reference.clone()),
                        conversation_of: None,
                        provider: github::PROVIDER.into(),
                        failure,
                    });
                    if error.failure_code().interrupts_source() {
                        batch.conversation_engine = None;
                    }
                }
            }
        }
        held.extend(destinations.iter().cloned());
    }
    Ok(held)
}

/// Reuses the original ticket's identity row. If ownership or provenance changed
/// while the transfer was being verified, suppress the stale discovery result.
pub(super) fn apply_transfer(
    connection: &Connection,
    claimed: &[Tracked],
    issue: &ExternalIssue,
    now: &str,
    source_id: Option<&str>,
    failures: &mut Vec<Found>,
) -> Result<bool, Error> {
    let identity = &issue.reference.identity;
    let mut report_collision = |ticket: &Tracked, message: String| {
        failures.push(Found {
            scope: FailureScope::Ticket,
            reference: Some(ticket.reference.clone()),
            conversation_of: None,
            provider: ticket.provider.clone(),
            failure: failure_of(&SourceError::Protocol(message)).into(),
        });
    };
    let [ticket] = claimed else {
        for ticket in claimed {
            report_collision(
                ticket,
                format!(
                    "GitHub redirected several tracked issues to {}",
                    issue.display
                ),
            );
        }
        return Ok(false);
    };
    let Some(source_id) = source_id else {
        return Ok(false);
    };
    let current = connection
        .query_row(
            "SELECT i.external_id, i.locator, s.external_created_at, s.external_updated_at, s.last_refreshed_at, i.partition
             FROM external_identities i
             JOIN external_ownership o ON o.ticket_id = i.ticket_id AND o.authority = 'external'
             JOIN source_sync s ON s.ticket_id = i.ticket_id
             WHERE i.ticket_id = ?1 AND i.provider = ?2",
            params![ticket.ticket_id, identity.provider],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            )),
        )
        .optional()?;
    let Some((id, locator, opened_at, updated_at, last_refreshed, partition)) = current else {
        return Ok(false);
    };
    if older_observation(&issue.updated_at, &updated_at)
        || last_refreshed
            .as_deref()
            .is_some_and(|confirmed| older_observation(now, confirmed))
        || source::selected_connection(
            connection,
            &ticket.ticket_id,
            &ticket.provider,
            partition.as_deref().unwrap_or(&ticket.partition),
        )?
        .as_deref()
            != Some(source_id)
    {
        return Ok(false);
    }
    if id == identity.id {
        // An overlapping refresh already followed this transfer.
        return Ok(locator.eq_ignore_ascii_case(&issue.reference.locator));
    }
    if id != ticket.external_id || locator != ticket.locator {
        return Ok(false);
    }
    // The old repository path may have been claimed by a different repository.
    // A new issue at the reused path can have its own valid transfer redirect.
    let matching_creation = opened_at
        .as_deref()
        .and_then(issue_opened_at)
        .zip(issue_opened_at(&issue.created_at))
        .is_some_and(|(saved, observed)| saved == observed);
    if !matching_creation {
        report_collision(
            ticket,
            format!(
                "GitHub redirected this issue to {}, but its creation time could not be matched to the saved issue",
                issue.display,
            ),
        );
        return Ok(false);
    }
    if let Some(owner) = ticket_for_identity(connection, identity)? {
        let owner_ref: String = connection.query_row(
            "SELECT reference FROM tickets WHERE id = ?1",
            [&owner],
            |row| row.get(0),
        )?;
        report_collision(
            ticket,
            format!(
                "GitHub moved this issue to {}, already linked to {owner_ref}",
                issue.display
            ),
        );
        return Ok(false);
    }
    connection.execute(
        "UPDATE external_identities SET external_id = ?2 WHERE ticket_id = ?1",
        params![ticket.ticket_id, identity.id],
    )?;
    connection.execute(
        "UPDATE external_duplicate_targets SET external_id = ?3, locator = ?4, display = ?5, url = ?6
         WHERE provider = ?1 AND external_id = ?2",
        params![identity.provider, id, identity.id, issue.reference.locator, issue.display, issue.url],
    )?;
    source::bind_ticket(connection, &ticket.ticket_id, source_id)?;
    // A failed destination conversation read retains the old entries, but must
    // be retried even if the transfer reused the same source update time.
    connection.execute(
        "UPDATE source_sync SET discovery_matches = NULL, conversation_updated_at = NULL WHERE ticket_id = ?1",
        [&ticket.ticket_id],
    )?;
    Ok(true)
}

/// Format version 87: repository identity for import routing and offline backfill.
/// Legacy GitHub rows can supply it immediately when their saved location is consistent.
pub(crate) fn migrate_issue_repository(connection: &Connection) -> Result<(), Error> {
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('external_identities') WHERE name = 'repository')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        connection.execute_batch(
            "ALTER TABLE external_identities ADD COLUMN repository TEXT COLLATE NOCASE",
        )?;
    }
    let mut pending = connection.prepare(
        "SELECT ticket_id, locator, url FROM external_identities WHERE provider = ?1 AND repository IS NULL",
    )?;
    let rows = pending
        .query_map([source::github::PROVIDER], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut update = connection
        .prepare("UPDATE external_identities SET repository = ?2 WHERE ticket_id = ?1")?;
    for (id, locator, url) in rows {
        if let Some(repository) = source::github::repository_from_issue_url(&locator, &url) {
            update.execute(params![id, repository])?;
        }
    }
    connection.execute_batch(
        "CREATE INDEX IF NOT EXISTS external_identities_repository ON external_identities(provider, repository) WHERE repository IS NOT NULL",
    )?;
    Ok(())
}

/// Format version 88: GitHub Enterprise identities need the host as well as the
/// database ID. This covers local takeover provenance and saved duplicate targets.
pub(crate) fn migrate_github_issue_hosts(connection: &Connection) -> Result<(), Error> {
    use source::github::{
        PROVIDER, issue_id_host, repository_from_issue_url, scope_legacy_issue_id, web_host_for_api,
    };

    let mut identities = connection.prepare(
        "SELECT ticket_id, external_id, repository, locator, url FROM external_identities WHERE provider = ?1",
    )?;
    let rows = identities
        .query_map([PROVIDER], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (ticket, id, repository, locator, url) in rows {
        let canonical_repository = match repository.as_deref() {
            Some(remote) => remote.split_once('/').and_then(|(host, name)| {
                let web_host = web_host_for_api(host);
                (web_host != host).then(|| format!("{web_host}/{name}"))
            }),
            None => repository_from_issue_url(&locator, &url),
        };
        let host = canonical_repository
            .as_deref()
            .or(repository.as_deref())
            .and_then(|remote| remote.split_once('/'))
            .map(|(host, _)| host);
        let scoped = scope_legacy_issue_id(&id, host).filter(|scoped| scoped != &id);
        if canonical_repository.is_some() || scoped.is_some() {
            connection.execute(
                "UPDATE external_identities SET external_id = COALESCE(?2, external_id), repository = COALESCE(?3, repository) WHERE ticket_id = ?1",
                params![ticket, scoped, canonical_repository],
            )?;
        }
    }

    // Both records can retain an issue ID even after it is no longer fetchable.
    for (select, update) in [
        (
            "SELECT r.ticket_id, r.external_id, r.locator, r.url, i.external_id
             FROM external_duplicate_targets r LEFT JOIN external_identities i ON i.ticket_id = r.ticket_id AND i.provider = r.provider
             WHERE r.provider = ?1 AND r.external_id IS NOT NULL",
            "UPDATE external_duplicate_targets SET external_id = ?2 WHERE ticket_id = ?1",
        ),
        (
            "SELECT r.id, r.external_id, r.locator, r.url, i.external_id
             FROM publication_attempts r LEFT JOIN external_identities i ON i.ticket_id = r.ticket_id AND i.provider = r.provider
             WHERE r.provider = ?1 AND r.external_id IS NOT NULL",
            "UPDATE publication_attempts SET external_id = ?2 WHERE id = ?1",
        ),
    ] {
        let mut related = connection.prepare(select)?;
        let rows = related
            .query_map([PROVIDER], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (record, id, locator, url, owner) in rows {
            let repository = locator
                .zip(url)
                .and_then(|(locator, url)| repository_from_issue_url(&locator, &url));
            let host = repository
                .as_deref()
                .and_then(|remote| remote.split_once('/'))
                .map(|(host, _)| host)
                .or_else(|| owner.as_deref().and_then(issue_id_host));
            if let Some(scoped) = scope_legacy_issue_id(&id, host).filter(|scoped| scoped != &id) {
                connection.execute(update, params![record, scoped])?;
            }
        }
    }
    Ok(())
}

/// Format 97. Previous GitHub identities excluded the port. Upgrade only an
/// identity whose stored issue URL corroborates the locator and the new site.
pub(crate) fn migrate_github_issue_sites(connection: &Connection) -> Result<(), Error> {
    let mut select = connection.prepare(
        "SELECT ticket_id, external_id, locator, url FROM external_identities WHERE provider = 'github'",
    )?;
    let rows = select
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (ticket_id, old, locator, url) in rows {
        let Some(site) = github::issue_site_from_url(&locator, &url) else {
            continue;
        };
        let Some(scoped) = github::scope_host_only_issue_id(&old, &site) else {
            continue;
        };
        let partition = github::legacy_reference_partition(github::PROVIDER, &scoped, &locator);
        connection.execute(
            "UPDATE external_identities SET external_id = ?2, partition = ?3 WHERE ticket_id = ?1
               AND NOT EXISTS(SELECT 1 FROM external_identities WHERE provider = 'github' AND external_id = ?2)",
            params![ticket_id, scoped, partition],
        )?;
    }
    for (select, update) in [
        (
            "SELECT ticket_id, external_id, locator, url FROM external_duplicate_targets
             WHERE provider = 'github' AND external_id IS NOT NULL AND locator IS NOT NULL AND url IS NOT NULL",
            "UPDATE external_duplicate_targets SET external_id = ?2 WHERE ticket_id = ?1",
        ),
        (
            "SELECT id, external_id, locator, url FROM publication_attempts
             WHERE provider = 'github' AND external_id IS NOT NULL AND locator IS NOT NULL AND url IS NOT NULL",
            "UPDATE publication_attempts SET external_id = ?2 WHERE id = ?1",
        ),
    ] {
        let mut statement = connection.prepare(select)?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?,
                row.get::<_, String>(2)?, row.get::<_, String>(3)?))
        })?.collect::<Result<Vec<_>, _>>()?;
        for (row, old, locator, url) in rows {
            if let Some(scoped) = github::issue_site_from_url(&locator, &url)
                .and_then(|site| github::scope_host_only_issue_id(&old, &site))
            {
                connection.execute(update, params![row, scoped])?;
            }
        }
    }

    let mut statement = connection.prepare(
        "SELECT c.id, c.site, c.derived_configuration, s.read_partitions
         FROM source_connections c LEFT JOIN source_connection_status s ON c.id = s.connection_id
         WHERE c.provider = 'github'",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, site, derived, read) in rows {
        let host = github::site_host(&site);
        if host == site {
            continue;
        }
        let old_prefix = format!("@{host}/");
        let scope_partition = |part: &mut String| {
            if let Some(repository) = part.strip_prefix(&old_prefix) {
                *part = format!("@{site}/{repository}");
            }
        };
        if let Some(derived) = derived {
            let mut derived: source::DerivedConfiguration = serde_json::from_str(&derived)?;
            derived.partitions.iter_mut().for_each(scope_partition);
            connection.execute(
                "UPDATE source_connections SET derived_configuration = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(&derived)?],
            )?;
        }
        if let Some(read) = read {
            let mut read: Vec<String> = serde_json::from_str(&read)?;
            read.iter_mut().for_each(scope_partition);
            connection.execute(
                "UPDATE source_connection_status SET read_partitions = ?2 WHERE connection_id = ?1",
                params![id, serde_json::to_string(&read)?],
            )?;
        }
    }
    Ok(())
}

pub(super) fn hold_unverified_identity(
    transaction: &Connection,
    issue: &ExternalIssue,
    partition: Option<&String>,
    runs: &mut [ProviderRun],
    failures: &mut Vec<Found>,
    unverified: &HashMap<String, String>,
) -> Result<bool, Error> {
    let Some(reference) =
        unverified_identity_match_preloaded(transaction, &issue.reference.identity, unverified)?
    else {
        return Ok(false);
    };
    let message = github_host_confirmation(&reference);
    if let Some(run) = runs
        .iter_mut()
        .find(|run| run.provider == issue.reference.identity.provider)
    {
        run.skipped.push(message.clone());
        // A held issue leaves the repository's first read incomplete.
        if let Some(part) = partition
            && run.read_partitions.contains(part)
        {
            run.read_partitions.retain(|read| read != part);
            run.skipped_partitions.push(part.clone());
        }
    }
    if !failures.iter().any(|found| {
        found.reference.as_deref() == Some(&reference) && found.failure.stable.message == message
    }) {
        failures.push(Found {
            provider: issue.reference.identity.provider.clone(),
            reference: Some(reference),
            conversation_of: None,
            scope: FailureScope::Partition,
            failure: SourceFailure {
                code: "github_host_unverified".into(),
                message,
            }
            .into(),
        });
    }
    Ok(true)
}

pub(super) fn transfer_candidates<'a>(
    rechecks: &'a HashMap<String, Vec<String>>,
    provider: &str,
    external_id: &str,
) -> Option<&'a [String]> {
    rechecks
        .get(external_id)
        .filter(|_| provider == github::PROVIDER)
        .map(Vec::as_slice)
}
