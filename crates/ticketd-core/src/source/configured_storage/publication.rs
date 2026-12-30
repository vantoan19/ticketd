//! Publication destinations and recovery bindings for configured sources.

use rusqlite::{Connection, OptionalExtension, params};

use crate::Error;

use super::super::{
    self as source, ConfiguredSource, Engine, ExternalIssue, SourceError, configured_source,
};
use super::{
    DISPATCH_LEASE_SECONDS, PublicationAttempt, Resolution, Sent, Started, Subject,
    destination_allowed, parse_time, plain, predates, same_destination, subject,
};

/// A stable fingerprint (FNV-1a, 64 bit) of what a publication would send. It
/// detects change between a preview and the send; it is not a security measure.
pub(super) fn fingerprint(
    engine: &Engine,
    provider: &str,
    connection: &str,
    ticket: &Subject,
    destination: Option<&str>,
) -> Result<String, Error> {
    let repository = destination
        .map(|destination| engine.repository_for_destination(provider, destination))
        .transpose()?
        .flatten();
    let site = if destination.is_some() && provider == source::github::PROVIDER {
        engine.issue_site(provider)?
    } else {
        None
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [
        connection,
        ticket.title.as_str(),
        ticket.body.as_str(),
        destination.unwrap_or(""),
    ]
    .into_iter()
    .chain(repository.as_deref())
    .chain(site.as_deref())
    {
        for byte in part.bytes().chain(std::iter::once(0)) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(format!("{hash:016x}"))
}

pub(super) fn configured_destination_site(
    engine: &Engine,
    provider: &str,
    destination: &str,
) -> Result<Option<String>, SourceError> {
    if provider == source::github::PROVIDER {
        return engine.issue_site(provider);
    }
    Ok(engine
        .repository_for_destination(provider, destination)?
        .and_then(|repository| repository.split_once('/').map(|(host, _)| host.to_owned())))
}

pub(super) fn host_configuration_error(message: String) -> SourceError {
    SourceError::InvalidConfiguration(vec![source::FieldIssue::for_field("source", message)])
}

pub(super) fn confirmed_site(input: &str) -> Option<String> {
    if input.contains(['/', '?', '#', '@', '\\'])
        || input.contains(|ch: char| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }
    let hostname = source::github::site_host(input);
    let host = url::Host::parse(hostname).ok()?;
    if hostname == input {
        Some(host.to_string())
    } else {
        let port = input.strip_prefix(hostname)?.strip_prefix(':')?;
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let port = port.parse::<u16>().ok()?;
        Some(format!("{host}:{port}"))
    }
}

pub(super) fn check_recovery_host(
    engine: &Engine,
    attempt: &PublicationAttempt,
) -> Result<(), SourceError> {
    if attempt.destination_site_unconfirmed {
        return Err(host_configuration_error(format!(
            "The original port of this publication is unverified. Verify its original site and run `ticketd source resolve {} --confirm-host HOST` with the nondefault port if it had one.",
            attempt.reference
        )));
    }
    let current = configured_destination_site(engine, &attempt.provider, &attempt.destination)?;
    let message = match (attempt.destination_host.as_deref(), current.as_deref()) {
        (Some(original), Some(current)) if original == current => return Ok(()),
        // Adapters that have no repository mapping do not use a host here.
        (None, None) if attempt.provider != source::github::PROVIDER => return Ok(()),
        (Some(original), Some(current)) => format!(
            "This publication was sent to {original}, but the current source uses {current}. Connect to {original} before resolving it."
        ),
        (Some(original), None) => format!(
            "The current source host could not be identified. Connect to {original} before resolving this publication."
        ),
        (None, _) => format!(
            "The original host of this publication is unknown. After verifying it, connect to that host and run `ticketd source resolve {} --confirm-host HOST`.",
            attempt.reference
        ),
    };
    Err(host_configuration_error(message))
}

pub(super) fn publication_target(
    connection: &Connection,
    selected: &str,
    ticket: &Subject,
    destination: Option<&str>,
) -> Result<(Option<ConfiguredSource>, bool), Error> {
    let saved = configured_source(connection, selected)?;
    if saved.is_some() || selected != source::GITHUB_INTEGRATION {
        return Ok((saved, true));
    }
    let requested = destination
        .map(str::trim)
        .filter(|value| value.split('/').count() == 3)
        .map(|value| {
            source::github_integration::normalize_repository(value)
                .ok_or(Error::InvalidProjectRemote)
        })
        .transpose()?;
    let saved = github_publication_repositories(connection, ticket)?;
    let default = ticket.project_remote.as_deref().or(match saved.as_slice() {
        [only] => Some(only.as_str()),
        _ => None,
    });
    let host = requested
        .as_deref()
        .or(default)
        .and_then(|value| value.split_once('/'))
        .map_or("github.com", |(host, _)| host);
    let repositories: Vec<String> = saved
        .iter()
        .filter_map(|value| value.split_once('/'))
        .filter(|(site, _)| site == &host)
        .map(|(_, name)| name.to_owned())
        .collect();
    let project = if ticket.project_id.is_none() {
        let full = requested.clone().or_else(|| {
            let bare = destination.map(str::trim).filter(|value| !value.is_empty());
            bare.map(|bare| format!("{host}/{bare}"))
                .or_else(|| default.map(str::to_owned))
        });
        if let Some(full) = full {
            source::github_integration::project_route(connection, &full)?.map(|project| project.id)
        } else {
            None
        }
    } else {
        ticket.project_id.clone()
    };
    let mut target = source::github_integration::workflow_target(
        connection,
        host,
        project.as_deref(),
        &repositories,
    )?;
    let host_allowed = saved.is_empty() || !repositories.is_empty();
    if saved.is_empty()
        && let Some(destination) = destination.map(str::trim).filter(|value| !value.is_empty())
    {
        let repository = requested
            .as_deref()
            .and_then(|repository| repository.split_once('/').map(|(_, name)| name))
            .unwrap_or(destination);
        // The adapter needs the repository for its authenticated preflight.
        // Eligibility still uses the saved destinations from the offline preview.
        target
            .saved
            .config
            .insert(source::REPOSITORIES.into(), serde_json::json!([repository]));
    }
    Ok((Some(target), host_allowed))
}

fn github_publication_repositories(
    connection: &Connection,
    ticket: &Subject,
) -> Result<Vec<String>, Error> {
    let mut statement =
        connection.prepare("SELECT repository FROM github_repository_rules ORDER BY repository")?;
    let mut repositories = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(remote) = &ticket.project_remote
        && !repositories
            .iter()
            .any(|name| name.eq_ignore_ascii_case(remote))
    {
        repositories.push(remote.to_owned());
    }
    Ok(repositories)
}

pub(super) fn publication_basis<'a>(
    source: Option<&'a ConfiguredSource>,
    selected: &'a str,
) -> &'a str {
    source
        .filter(|source| source::github_integration::is_integration_target(source))
        .map_or(selected, |source| source.revision.as_str())
}

pub(super) fn publication_destination<'a>(
    source: Option<&ConfiguredSource>,
    destination: Option<&'a str>,
) -> Option<&'a str> {
    destination.map(str::trim).map(|value| {
        if source.is_some_and(source::github_integration::is_integration_target)
            && value.split('/').count() == 3
        {
            value.split_once('/').map_or(value, |(_, name)| name)
        } else {
            value
        }
    })
}

pub(super) fn default_publication_connection(
    connection: &Connection,
    engine: &Engine,
) -> Result<String, Error> {
    let mut connected: Vec<_> = source::configured_sources(connection)?
        .into_iter()
        .filter(|source| source.bind(engine).can_publish(&source.saved.provider))
        .map(|source| source.saved.id)
        .collect();
    if engine.can_publish(source::GITHUB_INTEGRATION)
        && !connected.iter().any(|id| id == source::GITHUB_INTEGRATION)
        && (connected.is_empty()
            || connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM github_repository_rules)",
                [],
                |row| row.get::<_, bool>(0),
            )?)
    {
        connected.push(source::GITHUB_INTEGRATION.into());
    }
    match connected.as_slice() {
        [id] => Ok(id.clone()),
        _ => Err(
            SourceError::InvalidConfiguration(vec![source::FieldIssue::for_field(
                "connection",
                if connected.is_empty() {
                    "add a source connection that can publish first".to_owned()
                } else {
                    if connected.iter().any(|id| id == source::GITHUB_INTEGRATION) {
                        let extension_ids: Vec<_> = connected
                            .iter()
                            .filter(|id| id.as_str() != source::GITHUB_INTEGRATION)
                            .cloned()
                            .collect();
                        format!(
                            "choose --provider github or select --connection from: {}",
                            extension_ids.join(", ")
                        )
                    } else {
                        format!("select --connection from: {}", connected.join(", "))
                    }
                },
            )])
            .into(),
        ),
    }
}

pub(super) fn publication_connection(
    connection: &Connection,
    attempt: &PublicationAttempt,
) -> Result<Option<source::ConfiguredSource>, Error> {
    if attempt.provider == source::GITHUB_INTEGRATION {
        type Context = (String, Option<String>, Option<String>);
        let context: Option<Context> = connection.query_row(
            "SELECT host, login, account_key FROM github_publication_context WHERE attempt_id = ?1",
            [&attempt.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional()?;
        if let Some((host, Some(login), account_key)) = context {
            return Ok(Some(source::github_integration::recovery_target(
                &host,
                Some(login),
                account_key,
                &attempt.destination,
            )));
        }
    }
    let binding: Option<(String, Option<String>)> = connection
        .query_row(
            "SELECT c.connection_id, a.destination_partition FROM publication_connections c
             JOIN publication_attempts a ON a.id = c.attempt_id WHERE c.attempt_id = ?1",
            [&attempt.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((id, destination_partition)) = binding else {
        return Ok(None);
    };
    Ok(configured_source(connection, &id)?.filter(|source| {
        source.saved.provider == attempt.provider
            && destination_partition.is_none_or(|partition| {
                source::plugin_tickets::at_site(&source.site, &attempt.destination) == partition
            })
    }))
}

pub(super) fn publication_connection_missing() -> SourceError {
    publication_connection_error(
        "the connection originally used for this publication is unavailable on this desktop",
    )
}

pub(super) fn publication_connection_error(message: impl Into<String>) -> SourceError {
    SourceError::InvalidConfiguration(vec![source::FieldIssue::for_field("connection", message)])
}

pub(super) fn unbound_attach_help(attempt: &PublicationAttempt) -> String {
    if attempt.provider != source::github::PROVIDER {
        return "This desktop cannot verify a replacement for the original publication connection. Attach the issue where the original connection is still available.".into();
    }
    if attempt.destination_host.is_none() || attempt.destination_site_unconfirmed {
        return format!(
            "Verify the original host and any nondefault port. Record the site with `ticketd source resolve {} --confirm-host HOST`.",
            attempt.reference
        );
    }
    format!(
        "The original GitHub login is unavailable. Attach the verified issue with `ticketd source resolve {} --issue ISSUE`.",
        attempt.reference
    )
}

pub(super) fn verify_unbound_issue(
    attempt: &PublicationAttempt,
    issue: &ExternalIssue,
    account: &str,
) -> Result<(), SourceError> {
    let matches_repository = attempt.destination_host.as_deref().is_some_and(|site| {
        source::github::issue_id_site(&issue.reference.identity.id) == Some(site)
    }) && source::github::split_locator(&issue.reference.locator)
        .is_ok_and(|(repository, _)| repository.eq_ignore_ascii_case(&attempt.destination));
    if !matches_repository {
        return Err(host_configuration_error(
            "the issue is not in the original publication repository".into(),
        ));
    }
    if attempt.issue.is_none() {
        // The old attempt has no authenticated account to restore. For positive
        // attachment, compare the creator the tracker reports today with the
        // selected connection's verified login.
        let same_creator = issue
            .author
            .as_ref()
            .is_some_and(|author| author != "ghost" && author.eq_ignore_ascii_case(account));
        if !same_creator || parse_time(&issue.created_at).is_none() {
            return Err(publication_connection_error(
                "GitHub did not verify that the selected account created this issue at a known time",
            ));
        }
    }
    Ok(())
}

pub(super) fn verified_publication_engine(
    engine: &Engine,
    source: &source::ConfiguredSource,
) -> Result<(Engine, source::ConnectionInfo), SourceError> {
    source
        .check(engine)
        .map(|(scoped, checked)| (scoped, checked.connection))
}

/// Whether an open publication attempt may be waiting for exactly this issue.
/// Discovery leaves such an issue alone: importing it as a ticket of its own
/// would race the attempt that is about to claim it (a lost response is the case
/// this exists for) and leave the original ticket blocked. Once the attempt is
/// attached or ruled out, the next refresh imports the issue if it is still new.
pub(crate) fn awaited_by_open_attempt(
    connection: &Connection,
    engine: &Engine,
    issue: &ExternalIssue,
) -> Result<bool, Error> {
    let provider = &issue.reference.identity.provider;
    let is_github = provider == source::github::PROVIDER;
    let is_plugin = engine.plugin_source(provider).is_some();
    let (issue_site, issue_repository) = if is_github {
        // GitHub identity keeps the port; Project remotes map repositories by hostname.
        (
            source::github::issue_id_site(&issue.reference.identity.id),
            source::github::split_locator(&issue.reference.locator)
                .ok()
                .map(|(repository, _)| repository),
        )
    } else {
        issue
            .repository
            .as_deref()
            .and_then(|remote| remote.split_once('/'))
            .map_or((None, None), |(host, repository)| {
                (Some(host), Some(repository))
            })
    };
    let mut statement = connection.prepare_cached(
        "SELECT a.title, a.body, COALESCE(g.tracker_started_at, c.tracker_started_at, a.started_at),
                a.destination, s.derived_configuration, a.destination_host,
                a.destination_site_unconfirmed, a.destination_partition, a.external_id
         FROM publication_attempts a LEFT JOIN publication_connections c ON c.attempt_id = a.id
         LEFT JOIN source_connections s ON s.id = c.connection_id
         LEFT JOIN github_publication_context g ON g.attempt_id = a.id
         WHERE a.provider = ?1 AND a.status IN ('in_flight', 'unresolved')",
    )?;
    let attempts = statement
        .query_map([provider], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, bool>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (
        title,
        body,
        started_at,
        destination,
        configuration,
        destination_host,
        unconfirmed,
        destination_partition,
        external_id,
    ) in attempts
    {
        let matches_content = || {
            !predates(&issue.created_at, &started_at)
                && (plain(&issue.title) == plain(&title)
                    || (!plain(&body).is_empty() && plain(&issue.body) == plain(&body)))
        };
        if is_plugin {
            if let Some(known) = external_id {
                if known == issue.reference.identity.id {
                    return Ok(true);
                }
                continue;
            }
            // Older attempts without a response cannot prove the installation
            // from a connection's current settings, which may have changed.
            if destination_partition.as_deref() != Some(issue.reference.partition.as_str()) {
                continue;
            }
            if matches_content() {
                return Ok(true);
            }
            continue;
        }
        if issue_site
            .zip(destination_host.as_deref())
            .is_some_and(|(observed, recorded)| {
                let observed = if is_github && unconfirmed {
                    source::github::site_host(observed)
                } else {
                    observed
                };
                observed != recorded
            })
        {
            continue;
        }
        if let Some(issue_repository) = issue_repository {
            let same_repository = if is_github {
                engine.same_destination(provider, &destination, issue_repository)?
            } else if let Some((_, repository)) = engine
                .repository_for_destination(provider, &destination)?
                .as_deref()
                .and_then(|remote| remote.split_once('/'))
            {
                engine.same_destination(provider, repository, issue_repository)?
            } else {
                true
            };
            if !same_repository {
                continue;
            }
        }
        let partition = &issue.reference.partition;
        if let Some(configuration) = configuration
            && !partition.is_empty()
        {
            let configuration: source::DerivedConfiguration = serde_json::from_str(&configuration)?;
            let rules = &configuration.publication;
            // Only use a partition as evidence when the adapter's saved
            // discovery parts actually identify the publication destination.
            if configuration
                .partitions
                .iter()
                .any(|part| same_destination(rules, part, &destination))
                && !same_destination(rules, partition, &destination)
            {
                continue;
            }
        }
        if matches_content() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Format 89: preserve the host that received a publication request.
pub(crate) fn migrate_destination_host(connection: &Connection) -> Result<(), Error> {
    crate::format::add_column_if_missing(
        connection,
        "publication_attempts",
        "destination_host",
        "TEXT",
    )?;
    // An unresolved attempt with a recorded issue has the response from its
    // original create call. A succeeded attempt may instead reflect an attachment
    // made during recovery, so its issue URL does not establish the original host.
    let mut statement = connection.prepare(
        "SELECT id, destination, external_id, locator, url FROM publication_attempts \
         WHERE provider = ?1 AND status = 'unresolved' AND destination_host IS NULL \
               AND external_id IS NOT NULL AND url IS NOT NULL",
    )?;
    let attempts = statement
        .query_map([source::github::PROVIDER], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, destination, external_id, locator, url) in attempts {
        if let Some(remote) = source::github::repository_from_issue_url(&locator, &url)
            && let Some((host, repository)) = remote.split_once('/')
            && repository.eq_ignore_ascii_case(&destination)
            && source::github::issue_id_host(&external_id) == Some(host)
        {
            connection.execute(
                "UPDATE publication_attempts SET destination_host = ?2 WHERE id = ?1",
                params![id, host],
            )?;
        }
    }
    Ok(())
}

/// Format 97: keep complete GitHub destinations, including nondefault ports.
pub(crate) fn migrate_destination_sites(connection: &Connection) -> Result<(), Error> {
    use source::github::{PROVIDER, issue_id_site, issue_site_from_url, site_host, split_locator};

    crate::format::add_column_if_missing(
        connection,
        "publication_attempts",
        "destination_site_unconfirmed",
        "INTEGER NOT NULL DEFAULT 0 CHECK (destination_site_unconfirmed IN (0, 1))",
    )?;
    let mut statement = connection.prepare(
        "SELECT a.id, a.destination_host, a.status, a.destination, a.external_id,
                a.locator, a.url, c.site
         FROM publication_attempts a
         LEFT JOIN publication_connections p ON p.attempt_id = a.id
         LEFT JOIN source_connections c
              ON c.id = p.connection_id AND c.provider = a.provider AND c.contract_version >= 2
         WHERE a.provider = ?1 AND a.status IN ('unresolved', 'in_flight')",
    )?;
    let attempts = statement
        .query_map([PROVIDER], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, recorded, status, destination, external_id, locator, url, binding) in attempts {
        let recorded = recorded.as_deref();
        let exact = recorded.filter(|site| *site != site_host(site));
        // Contract 1 bindings were inferred during migration. Their configured
        // site may reflect the current endpoint instead of the original port.
        let bound = binding
            .as_deref()
            .map(|site| if site.is_empty() { "github.com" } else { site })
            .filter(|site| recorded == Some(site_host(site)));
        let response = if status == "unresolved"
            && let (Some(id), Some(locator), Some(url)) = (external_id, locator, url)
            && let Ok((repository, _)) = split_locator(&locator)
            && repository.eq_ignore_ascii_case(&destination)
        {
            issue_site_from_url(&locator, &url).filter(|site| {
                issue_id_site(&id) == Some(site)
                    && recorded.is_none_or(|old| old == site_host(site))
            })
        } else {
            None
        };
        if let Some(site) = exact.or(bound).or(response.as_deref()) {
            record_publication_site(connection, &id, site)?;
        } else if recorded.is_some() {
            connection.execute(
                "UPDATE publication_attempts SET destination_site_unconfirmed = 1 WHERE id = ?1",
                [&id],
            )?;
        }
    }
    Ok(())
}

pub(super) fn record_publication_site(
    connection: &Connection,
    attempt: &str,
    site: &str,
) -> Result<(), Error> {
    use source::github::{
        PROVIDER, issue_id_site, legacy_reference_partition, scope_host_only_issue_id,
        scope_legacy_issue_id, split_locator, unverified_issue_id,
    };
    connection.execute(
        "UPDATE publication_attempts
         SET destination_host = ?2, destination_site_unconfirmed = 0 WHERE id = ?1",
        params![attempt, site],
    )?;
    // A positive create response belongs to the site we verified. Older
    // responses used hostname-only IDs, even if the selected site had a port.
    let recorded: Option<(String, String, String)> = connection
        .query_row(
            "SELECT external_id, locator, destination FROM publication_attempts
             WHERE id = ?1 AND provider = ?2 AND status = 'unresolved'
               AND external_id IS NOT NULL AND locator IS NOT NULL",
            params![attempt, PROVIDER],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((external_id, locator, destination)) = recorded
        && let Ok((repository, _)) = split_locator(&locator)
        && repository.eq_ignore_ascii_case(&destination)
    {
        let external_id = scope_host_only_issue_id(&external_id, site)
            .or_else(|| {
                unverified_issue_id(&external_id)
                    .and_then(|id| scope_legacy_issue_id(id, Some(site)))
            })
            .unwrap_or(external_id);
        if issue_id_site(&external_id) == Some(site) {
            let partition = legacy_reference_partition(PROVIDER, &external_id, &locator);
            connection.execute(
                "UPDATE publication_attempts SET external_id = ?2, partition = ?3 WHERE id = ?1",
                params![attempt, external_id, partition],
            )?;
        }
    }
    Ok(())
}

pub(super) struct PreviewDestinations {
    pub(super) selected: Option<String>,
    pub(super) available: Vec<String>,
    pub(super) empty_help: Option<&'static str>,
}

pub(super) fn preview_destinations(
    connection: &Connection,
    scoped: &Engine,
    provider: &str,
    target: Option<&ConfiguredSource>,
    ticket: &Subject,
    selected: Option<String>,
    available: Vec<String>,
) -> Result<PreviewDestinations, Error> {
    if !target.is_some_and(source::github_integration::is_integration_target) {
        return Ok(PreviewDestinations {
            selected,
            available,
            empty_help: None,
        });
    }
    let available = github_publication_repositories(connection, ticket)?;
    let site = scoped
        .issue_site(provider)?
        .unwrap_or_else(|| "github.com".into());
    let empty_help = (selected.is_none() && available.is_empty())
        .then_some("Set a Project remote or add a GitHub repository in Settings › Ticket sources.");
    Ok(PreviewDestinations {
        selected: selected.map(|name| format!("{site}/{name}")),
        available,
        empty_help,
    })
}

pub(super) const DESTINATION_HOST_NOT_ALLOWED: &str =
    "No publication destination is configured on the selected GitHub host.";

pub(super) fn required_destination_site(
    engine: &Engine,
    provider: &str,
    destination: &str,
) -> Result<Option<String>, SourceError> {
    let site = configured_destination_site(engine, provider, destination)?;
    if provider == source::github::PROVIDER && site.is_none() {
        return Err(host_configuration_error(
            "A valid GitHub host is required to publish this ticket.".into(),
        ));
    }
    Ok(site)
}

pub(super) fn record_attempt_binding(
    transaction: &Connection,
    target: &ConfiguredSource,
    connection_id: &str,
    attempt_id: &str,
    destination_host: Option<&str>,
) -> Result<(), Error> {
    if source::github_integration::is_integration_target(target) {
        transaction.execute(
            "INSERT INTO github_publication_context (attempt_id, host) VALUES (?1, ?2)",
            params![attempt_id, destination_host],
        )?;
    } else {
        transaction.execute(
            "INSERT INTO publication_connections (attempt_id, connection_id) VALUES (?1, ?2)",
            params![attempt_id, connection_id],
        )?;
    }
    Ok(())
}

pub(super) fn claim_attempt(
    transaction: &Connection,
    started: &Started,
    connection: &source::ConnectionInfo,
    tracker_time: Option<&str>,
    now: &str,
) -> Result<bool, Error> {
    let attempt = &started.attempt_id;
    let integrated = source::github_integration::is_integration_target(&started.source);
    if integrated {
        let ticket = subject(transaction, &started.reference)?;
        let host = started.source.github_site();
        let destination = format!("{host}/{}", started.request.destination);
        let (current, host_allowed) = publication_target(
            transaction,
            source::GITHUB_INTEGRATION,
            &ticket,
            Some(&destination),
        )?;
        let current = current.ok_or(Error::InvalidProjectRemote)?;
        let publication = &current.derived.publication;
        let lost_configured_destinations = publication.destinations.is_empty()
            && !started.source.derived.publication.destinations.is_empty();
        if !host_allowed
            || current.revision != started.source.revision
            || lost_configured_destinations
            || !destination_allowed(publication, &started.request.destination)
        {
            return Ok(false);
        }
    }
    let changed = transaction.execute(
        "UPDATE publication_attempts AS a
         SET lease_expires_at = MAX(
             strftime('%Y-%m-%dT%H:%M:%fZ', ?2, ?3),
             strftime('%Y-%m-%dT%H:%M:%fZ', a.lease_expires_at, '+1 second')
         )
         WHERE a.id = ?1 AND a.status = 'in_flight'
           AND julianday(a.lease_expires_at) > julianday(?2)
           AND (?5 OR EXISTS (
               SELECT 1 FROM publication_connections p
               JOIN source_connections c ON c.id = p.connection_id
               WHERE p.attempt_id = a.id AND c.revision = ?4
           ))",
        params![
            attempt,
            now,
            format!("+{DISPATCH_LEASE_SECONDS} seconds"),
            started.source.revision,
            integrated,
        ],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    source::record_verified_account(transaction, &started.source, connection)?;
    if integrated {
        transaction.execute(
            "UPDATE github_publication_context SET tracker_started_at = ?2, login = ?3, account_key = ?4 WHERE attempt_id = ?1",
            params![attempt, tracker_time, connection.account, connection.account_key()],
        )?;
    } else {
        transaction.execute(
            "UPDATE publication_connections SET tracker_started_at = ?2 WHERE attempt_id = ?1",
            params![attempt, tracker_time],
        )?;
    }
    Ok(true)
}

pub(super) fn site_confirmation_source(
    transaction: &Connection,
    attempt: &PublicationAttempt,
    ticket: &Subject,
    original_host: &str,
) -> Result<Option<ConfiguredSource>, Error> {
    let source = publication_connection(transaction, attempt)?;
    Ok(
        if attempt.provider == source::GITHUB_INTEGRATION
            && source
                .as_ref()
                .is_none_or(source::github_integration::is_integration_target)
        {
            let host = source::github_integration::normalized_host(original_host)?;
            let scoped_integration = source::github_integration::workflow_target(
                transaction,
                &host,
                ticket.project_id.as_deref(),
                &[],
            )?;
            Some(scoped_integration)
        } else {
            source
        },
    )
}

pub(super) fn confirm_publication_site(
    transaction: &Connection,
    attempt: &PublicationAttempt,
    current: &str,
) -> Result<(), Error> {
    record_publication_site(transaction, &attempt.id, current)?;
    if attempt.provider == source::GITHUB_INTEGRATION {
        transaction.execute(
            "UPDATE github_publication_context SET host = ?2 WHERE attempt_id = ?1 AND host IN (?2, ?3)",
            params![attempt.id, current, source::github::site_host(current)],
        )?;
    }
    Ok(())
}

pub(super) fn resolution_source(
    database: &Connection,
    engine: &Engine,
    ticket: &Subject,
    attempt: &PublicationAttempt,
    resolution: &Resolution,
    unverified: impl Fn(SourceError) -> Error,
) -> Result<(ConfiguredSource, bool), Error> {
    let program_binding = super::plugin::recovery_binding(database, &attempt.id)?;
    let original_source =
        bound_resolution_source(database, engine, attempt, program_binding.as_ref())?;
    let recovery = original_source.is_none();
    let source = match (original_source, resolution) {
        (Some(source), Resolution::AttachUsingConnection { connection, .. })
            if source.saved.id != *connection =>
        {
            return Err(unverified(publication_connection_error(format!(
                "use the original connection {} for this attempt",
                source.saved.id
            ))));
        }
        (Some(source), _) => source,
        (None, Resolution::Attach { .. } | Resolution::AttachUsingConnection { .. })
            if program_binding.is_some() =>
        {
            let connection = match resolution {
                Resolution::AttachUsingConnection { connection, .. } => Some(connection),
                _ => None,
            };
            program_recovery_source(database, engine, attempt, program_binding.as_ref(), connection.map(String::as_str))?
                .ok_or_else(|| unverified(publication_connection_error(
                    "Reconnect the original plugin with the same account and installation, then choose that connection to attach the issue.",
                )))?
        }
        (None, Resolution::AttachUsingConnection { connection, .. })
            if attempt.provider == source::github::PROVIDER =>
        {
            configured_source(database, connection)?
                .filter(|source| source.saved.provider == attempt.provider)
                .ok_or_else(|| {
                    unverified(publication_connection_error(
                        "choose a saved GitHub connection on the original host",
                    ))
                })?
        }
        (None, Resolution::Attach { .. }) if attempt.provider == source::GITHUB_INTEGRATION => {
            let host = attempt.destination_host.as_deref().ok_or_else(|| {
                unverified(host_configuration_error(
                    "Verify the original GitHub host before attaching an issue.".into(),
                ))
            })?;
            source::github_integration::workflow_target(
                database,
                host,
                ticket.project_id.as_deref(),
                std::slice::from_ref(&attempt.destination),
            )?
        }
        (None, _) => return Err(unverified(publication_connection_missing())),
    };
    Ok((source, recovery))
}

pub(super) fn bound_resolution_source(
    database: &Connection,
    engine: &Engine,
    attempt: &PublicationAttempt,
    program_binding: Option<&super::plugin::RecoveryBinding>,
) -> Result<Option<ConfiguredSource>, Error> {
    let original = publication_connection(database, attempt)?;
    if let Some(binding) = program_binding {
        return super::plugin::recovery_source(engine, attempt, binding, original);
    }
    Ok(original)
}

pub(super) fn program_recovery_source(
    database: &Connection,
    engine: &Engine,
    attempt: &PublicationAttempt,
    program_binding: Option<&super::plugin::RecoveryBinding>,
    connection: Option<&str>,
) -> Result<Option<ConfiguredSource>, Error> {
    let Some(binding) = program_binding else {
        return Ok(None);
    };
    let candidates = match connection {
        Some(id) => configured_source(database, id)?.into_iter().collect(),
        None => source::configured_sources(database)?,
    };
    super::plugin::recovery_source(engine, attempt, binding, candidates)
}

pub(super) fn recovery_source_changed(
    transaction: &Connection,
    source: &ConfiguredSource,
    ticket: &Subject,
    attempt: &PublicationAttempt,
) -> Result<bool, Error> {
    Ok(
        if source::github_integration::is_integration_target(source) {
            let current = subject(transaction, &ticket.reference)?;
            let host = attempt
                .destination_host
                .as_deref()
                .ok_or(Error::InvalidProjectRemote)?;
            source::github_integration::workflow_target(
                transaction,
                host,
                current.project_id.as_deref(),
                &[],
            )?
            .revision
                != source.revision
        } else {
            !configured_source(transaction, &source.saved.id)?
                .is_some_and(|current| current.revision == source.revision)
        },
    )
}

pub(super) fn record_recovery_binding(
    transaction: &Connection,
    attempt: &PublicationAttempt,
    recovery: Option<(&ConfiguredSource, &source::ConnectionInfo)>,
) -> Result<(), Error> {
    if let Some((source, account)) = recovery
        && source::github_integration::is_integration_target(source)
    {
        transaction.execute(
            "INSERT INTO github_publication_context (attempt_id, host, login, account_key)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(attempt_id) DO UPDATE SET login = excluded.login,
               account_key = excluded.account_key WHERE login IS NULL",
            params![
                attempt.id,
                source.github_site(),
                account.account,
                account.account_key()
            ],
        )?;
    } else if let Some((source, _)) = recovery
        && super::plugin::recovery_binding(transaction, &attempt.id)?.is_some()
    {
        // Record the verified attachment for replay and refresh routing. This
        // recovery never creates a repeat permit for the replacement connection.
        transaction.execute(
            "INSERT INTO publication_connections (attempt_id, connection_id) VALUES (?1, ?2)
             ON CONFLICT(attempt_id) DO UPDATE SET connection_id = excluded.connection_id,
                 repeat_binding = NULL",
            params![attempt.id, source.saved.id],
        )?;
    }
    Ok(())
}

pub(super) fn tracker_started_at(
    connection: &Connection,
    id: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .query_row(
            "SELECT tracker_started_at FROM github_publication_context WHERE attempt_id = ?1
             UNION ALL SELECT tracker_started_at FROM publication_connections WHERE attempt_id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

pub(super) fn bind_published_ticket(
    transaction: &Connection,
    sent: &Sent<'_>,
    identity: &source::ExternalIdentity,
) -> Result<(), Error> {
    let connection_id: Option<String> = transaction
        .query_row(
            "SELECT connection_id FROM publication_connections WHERE attempt_id = ?1",
            [sent.attempt_id],
            |row| row.get(0),
        )
        .optional()?;
    // An explicit recovery can select how to refresh the verified issue
    // without attributing the historical create to that connection.
    if let Some(connection_id) = connection_id.as_deref().or(sent
        .recovery_connection
        .filter(|id| *id != source::GITHUB_INTEGRATION))
    {
        // Adoption cascades discovery's affinity. The connection that confirmed
        // publication takes precedence over the one that happened to import it.
        transaction.execute(
            "UPDATE source_connection_tickets SET connection_id = ?2
             WHERE ticket_id = ?1 AND connection_id <> ?2",
            params![sent.ticket_id, connection_id],
        )?;
        source::bind_ticket(transaction, sent.ticket_id, connection_id)?;
    } else if identity.provider == source::GITHUB_INTEGRATION {
        let host: Option<String> = transaction
            .query_row(
                "SELECT destination_host FROM publication_attempts WHERE id = ?1
             AND (EXISTS (SELECT 1 FROM github_publication_context WHERE attempt_id = ?1) OR ?2)",
                params![
                    sent.attempt_id,
                    sent.recovery_connection == Some(source::GITHUB_INTEGRATION)
                ],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        if let Some(host) = host {
            let repository = format!("{host}/{}", sent.destination);
            source::github_integration::bind_ticket(transaction, sent.ticket_id, &repository)?;
        }
    }
    Ok(())
}

pub(super) use source::github::site_host as site_hostname;

pub(super) fn has_unbound_attach_site(attempt: &PublicationAttempt) -> bool {
    attempt.provider == source::GITHUB_INTEGRATION
        && attempt.destination_host.is_some()
        && !attempt.destination_site_unconfirmed
}

pub(super) fn public_binding_id(source: ConfiguredSource) -> Option<String> {
    (!source::github_integration::is_integration_target(&source)).then_some(source.saved.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;

    #[test]
    fn github_discovery_holds_an_issue_at_its_complete_publication_site() {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
        let ticket = workspace.create_ticket("Candidate").unwrap();
        workspace.connection.execute(
            "INSERT INTO publication_attempts (
                id, ticket_id, provider, destination, destination_host, title, body, status,
                started_at, lease_expires_at, updated_at
             ) VALUES ('attempt', ?1, 'github', 'o/r', 'git.example.test:8443', 'Candidate', '', 'unresolved',
                '2026-01-01T00:00:00Z', '2026-01-01T00:06:00Z', '2026-01-01T00:06:00Z')",
            [&ticket.id],
        ).unwrap();
        let engine = Engine::builtin();
        let mut issue: ExternalIssue = serde_json::from_value(serde_json::json!({
            "reference": {
                "identity": {"provider": "github", "id": "@git.example.test:8443:12"},
                "locator": "o/r#7",
                "partition": "@git.example.test:8443/o/r"
            },
            "display": "o/r#7",
            "url": "https://git.example.test:8443/o/r/issues/7",
            "repository": "git.example.test/o/r",
            "title": "Candidate",
            "body": "",
            "state": {"category": "open", "name": "Open"},
            "assignees": [],
            "labels": [],
            "author": "octo",
            "created_at": "2026-01-01T00:01:00Z",
            "updated_at": "2026-01-01T00:01:00Z"
        }))
        .unwrap();
        let held = |issue: &ExternalIssue| {
            awaited_by_open_attempt(&workspace.connection, &engine, issue).unwrap()
        };
        assert!(held(&issue));
        let attempt = workspace
            .publication_attempts(&ticket.reference)
            .unwrap()
            .remove(0);
        assert!(verify_unbound_issue(&attempt, &issue, "octo").is_ok());
        issue.reference.identity.id = "@git.example.test:9443:12".into();
        assert!(!held(&issue));
        assert!(verify_unbound_issue(&attempt, &issue, "octo").is_err());

        // A legacy hostname without a confirmed port can still be this site.
        workspace
            .connection
            .execute(
                "UPDATE publication_attempts
             SET destination_host = 'git.example.test', destination_site_unconfirmed = 1
             WHERE id = 'attempt'",
                [],
            )
            .unwrap();
        assert!(held(&issue));
        issue.reference.identity.id = "@other.example.test:9443:12".into();
        assert!(!held(&issue));
    }
}
