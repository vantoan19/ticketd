//! Device-local issue-import rules and account choices for the built-in integration.

use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "github_legacy_accounts",
        "device-local migration records for GitHub accounts",
        Unchanged,
    ),
    Table::omitted(
        "github_legacy_repository_rules",
        "device-local GitHub import rules pending review",
        Moves,
    ),
    Table::omitted(
        "github_legacy_status",
        "device-local GitHub refresh status before migration",
        Unchanged,
    ),
    Table::omitted(
        "github_legacy_ticket_bindings",
        "device-local GitHub discovery affinity before migration",
        Unchanged,
    ),
    Table::omitted(
        "github_project_logins",
        "device-local GitHub login choices for Projects",
        Moves,
    ),
    Table::exported(
        "github_publication_context",
        "attempt_id, host, login, account_key, tracker_started_at",
        Moves,
    )
    .legacy_export_order(52),
    Table::omitted(
        "github_repository_rules",
        "device-local GitHub issue import rules",
        Moves,
    ),
    Table::omitted(
        "github_repository_status",
        "device-local GitHub repository refresh scheduling and coverage",
        Moves,
    ),
    Table::omitted(
        "github_ticket_bindings",
        "device-local GitHub ticket refresh bindings",
        Moves,
    ),
    Table::omitted(
        "github_tracked_status",
        "device-local refresh status for GitHub tickets outside import rules",
        Moves,
    ),
]);

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    ConfigValues, ConfiguredSource, ConnectionInfo, DiscoveryPreview, Engine, FieldIssue,
    SavedSource, SourceError, SourceFailure, SourceRepositoryProject,
    configured_storage::GithubRefreshJob, github, stale_source,
};
use crate::{
    Error, Workspace, project_remote::normalize_project_remote, projects, read_scope, write_scope,
};

pub const GITHUB_INTEGRATION: &str = "github";
const PUBLIC_HOST: &str = "github.com";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubRepositoryRule {
    pub repository: String,
    pub assignee: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubRepository {
    #[serde(flatten)]
    pub rule: GithubRepositoryRule,
    pub project: Option<SourceRepositoryProject>,
    pub project_login: Option<String>,
    pub tracked_tickets: u32,
    pub last_refreshed_at: Option<String>,
    pub error: Option<SourceFailure>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubMigrationNotice {
    pub repository: String,
    pub message: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubReadiness {
    Connected,
    NotInstalled,
    NotSignedIn,
    Unavailable,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubHost {
    pub host: String,
    pub state: GithubReadiness,
    pub login: Option<String>,
    pub message: Option<String>,
}

impl GithubHost {
    pub fn check(engine: &Engine, host: &str) -> Result<Self, Error> {
        Ok(host_readiness(engine, &normalized_host(host)?))
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubProjectSite {
    pub project: SourceRepositoryProject,
    pub host: String,
    pub login: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubIntegration {
    pub id: &'static str,
    pub hosts: Vec<GithubHost>,
    pub repositories: Vec<GithubRepository>,
    pub migration_notices: Vec<GithubMigrationNotice>,
    pub project_sites_without_rules: Vec<GithubProjectSite>,
    pub has_tracked_tickets: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubSavedRepositories {
    pub id: &'static str,
    pub repositories: Vec<GithubRepository>,
    pub project_sites_without_rules: Vec<GithubProjectSite>,
    pub has_tracked_tickets: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubReadinessSnapshot {
    pub hosts: Vec<GithubHost>,
    pub migration_notices: Vec<GithubMigrationNotice>,
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE github_repository_rules (
           repository TEXT PRIMARY KEY COLLATE NOCASE, host TEXT NOT NULL, assignee TEXT,
           labels TEXT NOT NULL, revision TEXT NOT NULL, saved_at TEXT NOT NULL
         );
         CREATE TABLE github_repository_status (
           repository TEXT PRIMARY KEY REFERENCES github_repository_rules(repository) ON DELETE CASCADE,
           last_attempt_at TEXT, last_refreshed_at TEXT, error_code TEXT, error_message TEXT,
           failing_since TEXT, retry_after TEXT, partial_message TEXT, last_checked_tickets INTEGER,
           read_partitions TEXT
         );
         CREATE TABLE github_project_logins (
           project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
           host TEXT NOT NULL COLLATE NOCASE, login TEXT NOT NULL,
           PRIMARY KEY (project_id, host)
         );
         CREATE TABLE github_legacy_accounts (
           connection_id TEXT PRIMARY KEY, host TEXT NOT NULL, login TEXT NOT NULL,
           account_key TEXT NOT NULL, saved_at TEXT NOT NULL
         );
         CREATE TABLE github_legacy_repository_rules (
           repository TEXT NOT NULL COLLATE NOCASE, connection_id TEXT NOT NULL REFERENCES github_legacy_accounts(connection_id) ON DELETE CASCADE,
           assignee TEXT, labels TEXT NOT NULL, resolved INTEGER NOT NULL DEFAULT 0,
           PRIMARY KEY (repository, connection_id)
         );
         CREATE TABLE github_legacy_status (
           connection_id TEXT PRIMARY KEY REFERENCES github_legacy_accounts(connection_id) ON DELETE CASCADE,
           last_attempt_at TEXT, last_refreshed_at TEXT, error_code TEXT, error_message TEXT,
           failing_since TEXT, retry_after TEXT, partial_message TEXT, last_checked_tickets INTEGER,
           read_partitions TEXT
         );
         CREATE TABLE github_legacy_ticket_bindings (
           ticket_id TEXT PRIMARY KEY REFERENCES external_identities(ticket_id) ON UPDATE CASCADE ON DELETE CASCADE,
           connection_id TEXT NOT NULL REFERENCES github_legacy_accounts(connection_id) ON DELETE CASCADE
         );
         CREATE TABLE github_ticket_bindings (
           ticket_id TEXT PRIMARY KEY REFERENCES external_identities(ticket_id) ON UPDATE CASCADE ON DELETE CASCADE,
           repository TEXT NOT NULL COLLATE NOCASE
         );
         CREATE INDEX github_ticket_bindings_repository ON github_ticket_bindings(repository);
         CREATE TABLE github_tracked_status (
           job_id TEXT PRIMARY KEY,
           last_attempt_at TEXT, last_refreshed_at TEXT, error_code TEXT, error_message TEXT,
           failing_since TEXT, retry_after TEXT, partial_message TEXT, last_checked_tickets INTEGER,
           read_partitions TEXT
         );
         CREATE TABLE github_publication_context (
           attempt_id TEXT PRIMARY KEY REFERENCES publication_attempts(id) ON DELETE CASCADE,
           host TEXT NOT NULL, login TEXT, account_key TEXT, tracker_started_at TEXT
         );
         INSERT INTO github_legacy_accounts
           SELECT id, CASE WHEN site = '' THEN 'github.com' ELSE lower(site) END, account, account_key, saved_at
           FROM source_connections WHERE provider = 'github';
         INSERT INTO github_legacy_status SELECT s.* FROM source_connection_status s
           JOIN github_legacy_accounts a USING (connection_id);
         INSERT INTO github_legacy_ticket_bindings SELECT t.* FROM source_connection_tickets t
           JOIN github_legacy_accounts a USING (connection_id);
         INSERT INTO github_publication_context
           SELECT p.attempt_id, c.host, c.login, c.account_key, p.tracker_started_at
           FROM publication_connections p JOIN github_legacy_accounts c USING (connection_id);",
    )?;
    let mut rows = connection.prepare(
        "SELECT a.connection_id, a.host, s.configuration FROM github_legacy_accounts a
         JOIN source_connections s ON s.id = a.connection_id ORDER BY a.connection_id",
    )?;
    let configurations = rows
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut repositories = BTreeMap::<String, Vec<(String, GithubRepositoryRule)>>::new();
    for (id, host, configuration) in configurations {
        let config: ConfigValues = serde_json::from_str(&configuration)?;
        let assignee = config
            .get("assignee")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut labels = strings(config.get("labels"));
        labels.sort();
        labels.dedup();
        for name in strings(config.get(super::REPOSITORIES)) {
            let repository = format!("{host}/{name}");
            let normalized = normalize_repository(&repository);
            let rule = GithubRepositoryRule {
                repository: normalized.unwrap_or(repository),
                assignee: assignee.clone(),
                labels: labels.clone(),
            };
            connection.execute(
                "INSERT OR IGNORE INTO github_legacy_repository_rules (repository, connection_id, assignee, labels) VALUES (?1,?2,?3,?4)",
                params![rule.repository, id, rule.assignee, serde_json::to_string(&rule.labels)?],
            )?;
            let candidates = repositories.entry(rule.repository.clone()).or_default();
            if !candidates.iter().any(|(candidate, _)| candidate == &id) {
                candidates.push((id.clone(), rule));
            }
        }
    }
    for (repository, candidates) in repositories {
        let Some((id, rule)) = candidates.first() else {
            continue;
        };
        if normalize_repository(&repository).is_none()
            || candidates
                .iter()
                .skip(1)
                .any(|(_, candidate)| candidate != rule)
        {
            continue;
        }
        let (host, _) = repository_parts(&repository)?;
        let revision = format!("legacy:{id}");
        connection.execute(
            "INSERT INTO github_repository_rules
             SELECT ?1, ?2, ?3, ?4, ?5, saved_at FROM github_legacy_accounts WHERE connection_id = ?6",
            params![repository, host, rule.assignee, serde_json::to_string(&rule.labels)?, revision, id],
        )?;
    }
    for table in [
        "github_repository_rules",
        "github_repository_status",
        "github_project_logins",
        "github_legacy_repository_rules",
        "github_ticket_bindings",
        "github_tracked_status",
        "github_publication_context",
    ] {
        crate::change_token::track(connection, table)?;
    }
    // The migration ladder disables foreign keys until every step has run.
    connection.execute_batch(
        "DELETE FROM publication_connections WHERE connection_id IN (SELECT connection_id FROM github_legacy_accounts);
         DELETE FROM source_connection_tickets WHERE connection_id IN (SELECT connection_id FROM github_legacy_accounts);
         DELETE FROM source_connection_status WHERE connection_id IN (SELECT connection_id FROM github_legacy_accounts);
         DELETE FROM source_secret_references WHERE connection_id IN (SELECT connection_id FROM github_legacy_accounts);
         DELETE FROM source_connections WHERE provider = 'github';",
    )?;
    Ok(())
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn repository_parts(repository: &str) -> Result<(&str, &str), Error> {
    repository
        .split_once('/')
        .ok_or(Error::InvalidProjectRemote)
}

pub(super) fn normalized_host(input: &str) -> Result<String, Error> {
    if input.is_empty()
        || input.contains(['/', '?', '#', '@', '\\'])
        || input.contains(|ch: char| ch.is_whitespace() || ch.is_control())
    {
        return Err(Error::InvalidProjectRemote);
    }
    let hostname = github::site_host(input);
    let candidate = normalize_project_remote(&format!("{hostname}/owner/repo"))
        .ok_or(Error::InvalidProjectRemote)?;
    let (host, _) = repository_parts(&candidate)?;
    let suffix = input
        .strip_prefix(hostname)
        .ok_or(Error::InvalidProjectRemote)?;
    if suffix.is_empty() {
        return Ok(host.into());
    }
    let port = suffix
        .strip_prefix(':')
        .ok_or(Error::InvalidProjectRemote)?;
    let port: u16 = port.parse().map_err(|_| Error::InvalidProjectRemote)?;
    if port == 443 {
        return Ok(host.into());
    }
    if port == 0 {
        return Err(Error::InvalidProjectRemote);
    }
    Ok(format!("{host}:{port}"))
}

pub(super) fn normalize_repository(input: &str) -> Option<String> {
    let (site, path) = input.trim().split_once('/')?;
    let host = normalized_host(site).ok()?;
    let hostname = github::site_host(&host);
    let valid = normalize_project_remote(&format!("{hostname}/{path}"))?;
    let (_, path) = valid.split_once('/')?;
    Some(format!("{host}/{path}").to_ascii_lowercase())
}

pub async fn sign_in_github(
    host: &str,
    canceled: tokio::sync::watch::Receiver<bool>,
    code: impl FnMut(String) -> Result<(), SourceError>,
    browser: impl FnMut(String) -> Result<(), SourceError>,
) -> Result<(), Error> {
    let host = normalized_host(host)?;
    Ok(github::sign_in(&host, canceled, code, browser).await?)
}

fn normalized_rule(mut rule: GithubRepositoryRule) -> Result<GithubRepositoryRule, Error> {
    rule.repository = normalize_repository(&rule.repository).ok_or(Error::InvalidProjectRemote)?;
    rule.assignee = rule
        .assignee
        .map(|assignee| assignee.trim().to_owned())
        .filter(|assignee| !assignee.is_empty());
    rule.labels = rule
        .labels
        .into_iter()
        .map(|label| label.trim().to_owned())
        .filter(|label| !label.is_empty())
        .collect();
    rule.labels.sort();
    rule.labels.dedup();
    Ok(rule)
}

fn project_login(
    connection: &Connection,
    project: Option<&str>,
    host: &str,
) -> Result<Option<String>, Error> {
    let Some(project) = project else {
        return Ok(None);
    };
    Ok(connection
        .prepare_cached(
            "SELECT login FROM github_project_logins WHERE project_id = ?1 AND host = ?2",
        )?
        .query_row(params![project, host], |row| row.get(0))
        .optional()?)
}

pub(super) fn project_route(
    connection: &Connection,
    repository: &str,
) -> Result<Option<SourceRepositoryProject>, Error> {
    let (site, path) = repository_parts(repository)?;
    let remote = format!("{}/{path}", github::site_host(site));
    Ok(connection
        .prepare_cached("SELECT id, name FROM projects WHERE remote = ?1 AND archived = 0")?
        .query_row([&remote], |row| {
            Ok(SourceRepositoryProject {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })
        .optional()?)
}

fn rule_configuration(
    rule: &GithubRepositoryRule,
    login: Option<&str>,
) -> Result<ConfigValues, Error> {
    let (host, name) = repository_parts(&rule.repository)?;
    let mut config = host_configuration(host, login);
    config.insert(super::REPOSITORIES.into(), json!([name]));
    if let Some(assignee) = &rule.assignee {
        config.insert("assignee".into(), json!(assignee));
    }
    if !rule.labels.is_empty() {
        config.insert("labels".into(), json!(rule.labels));
    }
    Ok(config)
}

pub(super) fn host_configuration(host: &str, login: Option<&str>) -> ConfigValues {
    let mut config = [(github::SITE_CONFIG.into(), json!(host))]
        .into_iter()
        .collect::<ConfigValues>();
    if let Some(login) = login {
        config.insert("account".into(), json!(login));
    }
    config
}

pub(super) fn checked_host(
    engine: &Engine,
    host: &str,
    login: Option<&str>,
) -> Result<(Engine, ConnectionInfo), SourceError> {
    let config = host_configuration(host, login);
    let scoped = engine
        .for_connection(GITHUB_INTEGRATION, GITHUB_INTEGRATION, &config)
        .with_workflow_credentials(GITHUB_INTEGRATION, &config)?;
    let account = scoped.check(GITHUB_INTEGRATION, &config)?.connection;
    let actual_host = if account.site.is_empty() {
        PUBLIC_HOST
    } else {
        &account.site
    };
    if actual_host != host
        || login.is_some_and(|login| !login.eq_ignore_ascii_case(&account.account))
    {
        return Err(SourceError::Unauthenticated(format!(
            "Verify the selected GitHub login on {host} and try again."
        )));
    }
    Ok((scoped, account))
}

fn host_readiness(engine: &Engine, host: &str) -> GithubHost {
    let (state, login, message) = match checked_host(engine, host, None) {
        Ok((_, account)) => (GithubReadiness::Connected, Some(account.account), None),
        Err(error) => {
            let state = match &error {
                SourceError::Unavailable(message) if message == github::GH_NOT_INSTALLED => {
                    GithubReadiness::NotInstalled
                }
                SourceError::Unauthenticated(_) | SourceError::SignIn { .. } => {
                    GithubReadiness::NotSignedIn
                }
                _ => GithubReadiness::Unavailable,
            };
            (state, None, Some(error.to_string()))
        }
    };
    GithubHost {
        host: host.into(),
        state,
        login,
        message,
    }
}

#[derive(Debug, Clone)]
pub struct VerifiedGithubLogin {
    pub login: String,
    pub account_id: Option<String>,
}

impl From<ConnectionInfo> for VerifiedGithubLogin {
    fn from(info: ConnectionInfo) -> Self {
        Self {
            login: info.account,
            account_id: info.account_id,
        }
    }
}

#[derive(Clone)]
struct LegacyRule {
    repository: String,
    connection_id: String,
    host: String,
    login: String,
    account_key: String,
    assignee: Option<String>,
    labels: String,
}

impl LegacyRule {
    fn matches(&self, login: &VerifiedGithubLogin) -> bool {
        match github::account_database_id(&self.account_key) {
            Some(id) => {
                login
                    .account_id
                    .as_deref()
                    .and_then(github::account_database_id)
                    == Some(id)
            }
            None => self.login.eq_ignore_ascii_case(&login.login),
        }
    }

    fn same_account(&self, other: &Self) -> bool {
        match (
            github::account_database_id(&self.account_key),
            github::account_database_id(&other.account_key),
        ) {
            (Some(left), Some(right)) => left == right,
            (None, None) => self.login.eq_ignore_ascii_case(&other.login),
            _ => false,
        }
    }
}

fn pending_rules(connection: &Connection) -> Result<Vec<LegacyRule>, Error> {
    let mut statement = connection.prepare(
        "SELECT r.repository,a.host,a.login,a.account_key,r.assignee,r.labels,a.connection_id
         FROM github_legacy_repository_rules r JOIN github_legacy_accounts a USING(connection_id)
         WHERE r.resolved = 0 ORDER BY r.repository, a.connection_id",
    )?;
    Ok(statement
        .query_map([], |row| {
            Ok(LegacyRule {
                repository: row.get(0)?,
                host: row.get(1)?,
                login: row.get(2)?,
                account_key: row.get(3)?,
                assignee: row.get(4)?,
                labels: row.get(5)?,
                connection_id: row.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

// Legacy observations can only describe these filters under the same account.
// Separate the latest attempt from the latest successful read so one failed
// connection does not erase another connection's confirmed coverage.
fn carry_legacy_observations(
    connection: &Connection,
    rule: &GithubRepositoryRule,
    candidates: &[&LegacyRule],
) -> Result<(), Error> {
    if candidates.is_empty() {
        return Ok(());
    }
    let (host, name) = repository_parts(&rule.repository)?;
    let partition = github::partition_name(Some(host), name);
    let config = rule_configuration(rule, None)?;
    let derived =
        github::legacy_derived_configuration(GITHUB_INTEGRATION, host, &config).unwrap_or_default();
    let scoped = super::freshness::scoped_partition(&partition, &derived.discovery_scope);
    let ids = serde_json::to_string(
        &candidates
            .iter()
            .map(|candidate| &candidate.connection_id)
            .collect::<Vec<_>>(),
    )?;
    connection.execute(
        "WITH observed AS (
                SELECT s.*, (SELECT COUNT(*) FROM github_legacy_repository_rules r
                             WHERE r.connection_id = s.connection_id) AS repository_count,
                       EXISTS(SELECT 1 FROM json_each(s.read_partitions) WHERE value IN (?3,?4)) AS covered
                FROM github_legacy_status s WHERE connection_id IN (SELECT value FROM json_each(?1))
              ),
              attempt AS (SELECT * FROM observed ORDER BY last_attempt_at DESC, connection_id LIMIT 1),
              success AS (SELECT * FROM observed WHERE last_refreshed_at IS NOT NULL
                          AND (covered OR (repository_count = 1 AND read_partitions IS NULL))
                          ORDER BY last_refreshed_at DESC, connection_id LIMIT 1)
         INSERT OR REPLACE INTO github_repository_status
             (repository, last_attempt_at, last_refreshed_at, error_code, error_message,
              failing_since, retry_after, partial_message, last_checked_tickets, read_partitions)
         SELECT ?2, a.last_attempt_at, s.last_refreshed_at, a.error_code, a.error_message,
                a.failing_since, a.retry_after, a.partial_message,
                CASE WHEN s.repository_count = 1 THEN s.last_checked_tickets
                     WHEN s.connection_id IS NULL AND a.last_refreshed_at IS NULL AND a.repository_count = 1
                     THEN a.last_checked_tickets END,
                CASE WHEN s.covered THEN json_array(?4)
                     WHEN s.connection_id IS NOT NULL THEN NULL ELSE '[]' END
         FROM attempt a LEFT JOIN success s ON true",
        params![ids, rule.repository, partition, scoped],
    )?;
    Ok(())
}

fn host_names(connection: &Connection) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare(
        "SELECT host FROM github_repository_rules UNION SELECT host FROM github_project_logins
         UNION SELECT host FROM github_legacy_accounts
         UNION SELECT substr(repository, 1, instr(repository, '/') - 1) FROM github_ticket_bindings
         UNION SELECT 'github.com' ORDER BY 1",
    )?;
    Ok(statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

struct ActiveProject {
    id: String,
    name: String,
    remote: Option<String>,
}

struct ProjectLogins {
    by_project_host: HashMap<(String, String), String>,
    hosts_by_project: HashMap<String, Vec<String>>,
}

impl ProjectLogins {
    fn load(connection: &Connection) -> Result<Self, Error> {
        let mut statement = connection
            .prepare_cached("SELECT project_id, host, login FROM github_project_logins")?;
        let mut rows = statement.query([])?;
        let mut by_project_host = HashMap::new();
        let mut hosts_by_project: HashMap<String, Vec<String>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let project_id: String = row.get(0)?;
            let host: String = row.get(1)?;
            let login: String = row.get(2)?;
            by_project_host.insert((project_id.clone(), host.to_ascii_lowercase()), login);
            hosts_by_project.entry(project_id).or_default().push(host);
        }
        Ok(Self {
            by_project_host,
            hosts_by_project,
        })
    }

    fn get(&self, project_id: &str, host: &str) -> Option<String> {
        self.by_project_host
            .get(&(project_id.to_owned(), host.to_ascii_lowercase()))
            .cloned()
    }
}

fn load_active_projects(connection: &Connection) -> Result<Vec<ActiveProject>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id, name, remote FROM projects WHERE archived = 0 ORDER BY name, id",
    )?;
    Ok(statement
        .query_map([], |row| {
            Ok(ActiveProject {
                id: row.get(0)?,
                name: row.get(1)?,
                remote: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn projects_by_remote(projects: &[ActiveProject]) -> HashMap<String, SourceRepositoryProject> {
    let mut map = HashMap::new();
    for project in projects {
        if let Some(remote) = &project.remote {
            map.insert(
                remote.to_ascii_lowercase(),
                SourceRepositoryProject {
                    id: project.id.clone(),
                    name: project.name.clone(),
                },
            );
        }
    }
    map
}

fn local_saved_repositories(connection: &Connection) -> Result<GithubSavedRepositories, Error> {
    let hosts = host_names(connection)?;
    let active_projects = load_active_projects(connection)?;
    let by_remote = projects_by_remote(&active_projects);
    let logins = ProjectLogins::load(connection)?;
    let repositories = repositories_with_data(connection, &by_remote, &logins)?;
    let covered_project_sites: HashSet<(&str, &str)> = repositories
        .iter()
        .filter_map(|entry| {
            let project_id = entry.project.as_ref()?.id.as_str();
            let (site, _) = entry.rule.repository.split_once('/')?;
            Some((project_id, site))
        })
        .collect();
    let mut project_sites_without_rules = Vec::new();
    for project in active_projects {
        // A device-local pin can still serve a linked PR after editing the
        // Project remote. Keep its editor reachable even without a rule.
        let mut sites: BTreeSet<String> = logins
            .hosts_by_project
            .get(&project.id)
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        if let Some((hostname, _)) = project
            .remote
            .as_deref()
            .and_then(|remote| remote.split_once('/'))
        {
            let mut matching = hosts
                .iter()
                .filter(|host| github::site_host(host) == hostname)
                .peekable();
            if matching.peek().is_none() {
                sites.insert(hostname.into());
            }
            sites.extend(matching.cloned());
        }
        for host in sites {
            if covered_project_sites.contains(&(project.id.as_str(), host.as_str())) {
                continue;
            }
            let login = logins.get(&project.id, &host);
            project_sites_without_rules.push(GithubProjectSite {
                login,
                project: SourceRepositoryProject {
                    id: project.id.clone(),
                    name: project.name.clone(),
                },
                host,
            });
        }
    }
    let has_tracked_tickets: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM external_identities i
         JOIN external_ownership o USING(ticket_id)
         LEFT JOIN source_connection_removals removed USING(ticket_id)
         WHERE i.provider = 'github' AND o.authority = 'external' AND removed.ticket_id IS NULL
           AND (EXISTS (SELECT 1 FROM github_ticket_bindings b WHERE b.ticket_id = i.ticket_id)
             OR EXISTS (SELECT 1 FROM github_legacy_ticket_bindings b WHERE b.ticket_id = i.ticket_id)))",
        [],
        |row| row.get(0),
    )?;
    Ok(GithubSavedRepositories {
        id: GITHUB_INTEGRATION,
        repositories,
        project_sites_without_rules,
        has_tracked_tickets,
    })
}

impl Workspace {
    pub fn github_repositories(&self) -> Result<Vec<GithubRepository>, Error> {
        self.read(|workspace| repositories(&workspace.connection))
    }

    /// Reads saved GitHub repositories, project sites, and tracked status from SQLite only.
    pub fn github_saved_repositories(&self) -> Result<GithubSavedRepositories, Error> {
        self.read(|workspace| local_saved_repositories(&workspace.connection))
    }

    /// Returns the configured GitHub host names for readiness probing.
    pub fn github_host_names(&self) -> Result<Vec<String>, Error> {
        self.read(|workspace| host_names(&workspace.connection))
    }

    /// Checks GitHub CLI readiness for configured hosts and reconciles any legacy rules.
    pub fn github_readiness_with(
        &mut self,
        engine: &Engine,
        mut readiness: impl FnMut(&str) -> Result<GithubHost, Error>,
    ) -> Result<GithubReadinessSnapshot, Error> {
        let names = self.read(|workspace| host_names(&workspace.connection))?;
        let hosts = names
            .iter()
            .map(String::as_str)
            .map(&mut readiness)
            .collect::<Result<Vec<_>, _>>()?;
        let migration_notices = self.reconcile_github_migration(|host, login| {
            checked_host(engine, host, login)
                .ok()
                .map(|(_, account)| account.into())
        })?;
        Ok(GithubReadinessSnapshot {
            hosts,
            migration_notices,
        })
    }

    pub fn github_integration(&mut self, engine: &Engine) -> Result<GithubIntegration, Error> {
        self.github_integration_with_readiness(engine, |host| GithubHost::check(engine, host))
    }

    /// Reads current local settings, letting the desktop reuse recent host checks.
    pub fn github_integration_with_readiness(
        &mut self,
        engine: &Engine,
        readiness: impl FnMut(&str) -> Result<GithubHost, Error>,
    ) -> Result<GithubIntegration, Error> {
        let readiness = self.github_readiness_with(engine, readiness)?;
        let saved = self.github_saved_repositories()?;
        Ok(GithubIntegration {
            id: saved.id,
            hosts: readiness.hosts,
            repositories: saved.repositories,
            migration_notices: readiness.migration_notices,
            project_sites_without_rules: saved.project_sites_without_rules,
            has_tracked_tickets: saved.has_tracked_tickets,
        })
    }

    pub fn github_host_readiness(&self, engine: &Engine, host: &str) -> Result<GithubHost, Error> {
        GithubHost::check(engine, host)
    }

    /// Resolve device-local migration candidates against a verified snapshot. The
    /// account lookup runs outside the write transaction, including on retries.
    pub fn reconcile_github_migration(
        &mut self,
        verify: impl Fn(&str, Option<&str>) -> Option<VerifiedGithubLogin>,
    ) -> Result<Vec<GithubMigrationNotice>, Error> {
        let pending = pending_rules(&self.connection)?;
        if pending.is_empty() {
            return Ok(Vec::new());
        }
        let hosts: BTreeSet<_> = pending.iter().map(|rule| rule.host.as_str()).collect();
        let active: BTreeMap<_, _> = hosts
            .into_iter()
            .map(|host| (host.to_owned(), verify(host, None)))
            .collect();
        let routes = CachedProjectRoutes::load(&self.connection)?;
        let mut named = BTreeMap::new();
        for rule in &pending {
            if normalize_repository(&rule.repository).is_none() {
                continue;
            }
            let (project, pin) = routes.route_for(&rule.repository)?;
            let active = active.get(&rule.host).and_then(Option::as_ref);
            let to_verify = pin.as_deref().or_else(|| {
                (project.is_some() && active.is_some_and(|login| !rule.matches(login)))
                    .then_some(rule.login.as_str())
            });
            if let Some(login) =
                to_verify.filter(|login| super::ValueFormat::Handle.is_valid(login))
            {
                named
                    .entry((rule.host.clone(), login.to_ascii_lowercase()))
                    .or_insert_with(|| verify(&rule.host, Some(login)));
            }
        }
        write_scope::run(&self.connection, |transaction| {
            let pending = pending_rules(transaction)?;
            let mut notices = Vec::new();
            for group in pending.chunk_by(|left, right| left.repository == right.repository) {
                let Some(rule) = group.first() else { continue };
                let repository = &rule.repository;
                let notice = if normalize_repository(repository).is_none() {
                    Some("The previous GitHub repository has an invalid name. Add its corrected name to resume import.".into())
                } else if group
                    .iter()
                    .any(|other| rule.assignee != other.assignee || rule.labels != other.labels)
                {
                    Some("Previous GitHub connections saved different filters. Review and save the filters to resume import.".into())
                } else if !super::ValueFormat::Handle.is_valid(&rule.login) {
                    Some("The previous GitHub login could not be identified. Review the Project login and save the filters to resume import.".into())
                } else {
                    let (project, pin) = repository_route(transaction, repository)?;
                    let active = active.get(&rule.host).and_then(Option::as_ref);
                    let named = |login: &str| {
                        named
                            .get(&(rule.host.clone(), login.to_ascii_lowercase()))
                            .and_then(Option::as_ref)
                    };
                    let matches_all = |login: &VerifiedGithubLogin| {
                        group.iter().all(|candidate| candidate.matches(login))
                    };
                    if let Some(pin) = pin {
                        if named(&pin).is_some_and(matches_all)
                            || active.is_some_and(|login| {
                                login.login.eq_ignore_ascii_case(&pin) && matches_all(login)
                            })
                        {
                            None
                        } else {
                            Some(format!(
                                "The previous GitHub login {} could not be verified with the Project's selected login. Review the Project login and save the filters to resume import.",
                                rule.login
                            ))
                        }
                    } else if active.is_some_and(matches_all) {
                        None
                    } else if group.iter().any(|other| !rule.same_account(other)) {
                        Some("Previous GitHub connections used different logins for this repository. Review the Project login and save the filters to resume import.".into())
                    } else if active.is_none() {
                        Some(format!(
                            "The active GitHub login on {} could not be verified. The previous login is {}.",
                            rule.host, rule.login
                        ))
                    } else if let Some(project) = project {
                        if let Some(account) =
                            named(&rule.login).filter(|account| matches_all(account))
                        {
                            transaction.execute(
                                "INSERT INTO github_project_logins VALUES (?1,?2,?3) ON CONFLICT DO NOTHING",
                                params![project.id, rule.host, account.login],
                            )?;
                            None
                        } else {
                            Some(format!(
                                "The previous GitHub login {} could not be verified as the account originally used. Review the Project login and filters before resuming import.",
                                rule.login
                            ))
                        }
                    } else {
                        Some(format!(
                            "The previous GitHub login {} differs from the active login and no active Project claims this repository.",
                            rule.login
                        ))
                    }
                };
                if let Some(message) = notice {
                    notices.push(GithubMigrationNotice {
                        repository: repository.clone(),
                        message,
                    });
                } else {
                    carry_legacy_observations(
                        transaction,
                        &GithubRepositoryRule {
                            repository: repository.clone(),
                            assignee: rule.assignee.clone(),
                            labels: serde_json::from_str(&rule.labels)?,
                        },
                        &group.iter().collect::<Vec<_>>(),
                    )?;
                    transaction.execute("UPDATE github_legacy_repository_rules SET resolved = 1 WHERE repository = ?1", [repository])?;
                }
            }
            Ok(notices)
        })
    }

    /// The explicit Project choice, scoped to the repository host. A missing
    /// choice uses the GitHub CLI's active login on that host.
    pub fn github_project_login(
        &self,
        project: Option<&str>,
        host: &str,
    ) -> Result<Option<String>, Error> {
        project_login(&self.connection, project, &normalized_host(host)?)
    }

    pub fn set_github_project_login(
        &mut self,
        engine: &Engine,
        project: &str,
        host: &str,
        login: Option<&str>,
    ) -> Result<(), Error> {
        let host = normalized_host(host)?;
        let verified = login
            .map(|login| {
                if !super::ValueFormat::Handle.is_valid(login) {
                    return Err(SourceError::InvalidConfiguration(vec![
                        FieldIssue::for_field("login", "enter a GitHub login name"),
                    ]));
                }
                checked_host(engine, &host, Some(login)).map(|(_, account)| account.account)
            })
            .transpose()?;
        write_scope::run(&self.connection, |transaction| {
            projects::ensure_active(transaction, project)?;
            let changed = if let Some(login) = &verified {
                transaction.execute(
                    "INSERT INTO github_project_logins VALUES (?1,?2,?3)
                     ON CONFLICT(project_id,host) DO UPDATE SET login = excluded.login
                     WHERE github_project_logins.login <> excluded.login COLLATE NOCASE",
                    params![project, host, login],
                )?
            } else {
                transaction.execute(
                    "DELETE FROM github_project_logins WHERE project_id = ?1 AND host = ?2",
                    params![project, host],
                )?
            };
            if changed > 0 {
                transaction.execute(
                    "DELETE FROM github_repository_status WHERE repository IN (
                       SELECT r.repository FROM github_repository_rules r JOIN projects p ON p.id = ?1
                       WHERE r.host = ?2 AND p.remote = ?3 || '/' || substr(r.repository, length(r.host) + 2) COLLATE NOCASE
                     )",
                    params![project, host, github::site_host(&host)],
                )?;
            }
            Ok(())
        })
    }

    pub fn preview_github_repository(
        &self,
        engine: &Engine,
        rule: GithubRepositoryRule,
    ) -> Result<DiscoveryPreview, Error> {
        self.check_github_repository(engine, &normalized_rule(rule)?)
            .map(|(preview, _, _)| preview)
    }

    pub fn save_github_repository(
        &mut self,
        engine: &Engine,
        rule: GithubRepositoryRule,
    ) -> Result<GithubRepository, Error> {
        let rule = normalized_rule(rule)?;
        let (_, route, checked) = self.check_github_repository(engine, &rule)?;
        let verified: VerifiedGithubLogin = checked.into();
        write_scope::run(&self.connection, |transaction| {
            if repository_route(transaction, &rule.repository)? != route {
                return Err(stale_source());
            }
            let labels = serde_json::to_string(&rule.labels)?;
            let pending = pending_rules(transaction)?;
            let matching = pending
                .iter()
                .filter(|candidate| {
                    candidate.repository == rule.repository
                        && candidate.assignee == rule.assignee
                        && candidate.labels == labels
                        && candidate.matches(&verified)
                })
                .collect::<Vec<_>>();
            save_rule(transaction, &rule)?;
            carry_legacy_observations(transaction, &rule, &matching)?;
            repositories(transaction)?
                .into_iter()
                .find(|entry| entry.rule.repository == rule.repository)
                .ok_or(Error::SourceRepositoryNotListed(rule.repository.clone()))
        })
    }

    fn check_github_repository(
        &self,
        engine: &Engine,
        rule: &GithubRepositoryRule,
    ) -> Result<(DiscoveryPreview, RepositoryRoute, ConnectionInfo), Error> {
        let route = read_scope::run(&self.connection, |connection| {
            repository_route(connection, &rule.repository)
        })?;
        let (host, _) = repository_parts(&rule.repository)?;
        let mut config = rule_configuration(rule, route.1.as_deref())?;
        let scoped = engine
            .for_connection(GITHUB_INTEGRATION, GITHUB_INTEGRATION, &config)
            .with_workflow_credentials(GITHUB_INTEGRATION, &config)?;
        config.remove(github::SITE_CONFIG);
        let validated = scoped.normalize_draft(GITHUB_INTEGRATION, &config)?;
        let (preview, _, checked) =
            self.preview_source_with_config(&scoped, GITHUB_INTEGRATION, &validated)?;
        if scoped.issue_site(GITHUB_INTEGRATION)?.as_deref() != Some(host) {
            return Err(Error::InvalidProjectRemote);
        }
        Ok((preview, route, checked))
    }

    pub fn remove_github_repository(&mut self, repository: &str) -> Result<(), Error> {
        let repository = normalize_repository(repository).ok_or(Error::InvalidProjectRemote)?;
        write_scope::run(&self.connection, |transaction| {
            if transaction.execute(
                "DELETE FROM github_repository_rules WHERE repository = ?1",
                [&repository],
            )? == 0
            {
                return Err(Error::SourceRepositoryNotListed(repository.clone()));
            }
            transaction.execute(
                "UPDATE github_legacy_repository_rules SET resolved = 1 WHERE repository = ?1",
                [&repository],
            )?;
            transaction.execute(
                "DELETE FROM github_tracked_status WHERE job_id = ?1",
                [GithubRefreshJob::Tracked(&repository).id()],
            )?;
            let (host, name) = repository_parts(&repository)?;
            let partition = github::partition_name(Some(host), name);
            transaction.execute(
                "INSERT INTO source_connection_removals (ticket_id, removed_at)
                 SELECT i.ticket_id, strftime('%Y-%m-%dT%H:%M:%fZ','now') FROM external_identities i
                 JOIN external_ownership o USING(ticket_id)
                 LEFT JOIN github_ticket_bindings b USING(ticket_id)
                 LEFT JOIN github_legacy_ticket_bindings l USING(ticket_id)
                 WHERE i.provider = 'github' AND o.authority = 'external' AND (
                   i.partition = ?2 COLLATE NOCASE OR (i.partition IS NULL AND i.repository = ?1 COLLATE NOCASE)
                   OR (b.repository = ?1 AND NOT EXISTS (SELECT 1 FROM github_repository_rules r
                       WHERE r.repository = CASE WHEN substr(i.partition, 1, 1) = '@'
                         THEN substr(i.partition, 2) ELSE 'github.com/' || i.partition END))
                   OR (b.repository IS NULL AND EXISTS (
                         SELECT 1 FROM github_legacy_repository_rules rr
                         WHERE rr.connection_id = l.connection_id AND rr.repository = ?1)
                       AND NOT EXISTS (
                         SELECT 1 FROM github_legacy_repository_rules rr JOIN github_repository_rules r USING(repository)
                         WHERE rr.connection_id = l.connection_id)
                       AND NOT EXISTS (SELECT 1 FROM github_repository_rules r
                         WHERE r.repository = CASE WHEN substr(i.partition, 1, 1) = '@'
                           THEN substr(i.partition, 2) ELSE 'github.com/' || i.partition END))
                 ) ON CONFLICT DO NOTHING",
                params![repository, partition],
            )?;
            Ok(())
        })
    }
}

type RepositoryRoute = (Option<SourceRepositoryProject>, Option<String>);

fn repository_route(connection: &Connection, repository: &str) -> Result<RepositoryRoute, Error> {
    let (host, _) = repository_parts(repository)?;
    let project = project_route(connection, repository)?;
    let login = project_login(
        connection,
        project.as_ref().map(|project| project.id.as_str()),
        host,
    )?;
    Ok((project, login))
}

pub(super) fn save_rule(connection: &Connection, rule: &GithubRepositoryRule) -> Result<(), Error> {
    let (host, name) = repository_parts(&rule.repository)?;
    connection.execute(
        "DELETE FROM github_repository_status WHERE repository = ?1 AND EXISTS (
           SELECT 1 FROM github_legacy_repository_rules WHERE repository = ?1 AND resolved = 0)",
        [&rule.repository],
    )?;
    let labels = serde_json::to_string(&rule.labels)?;
    let updated = connection.execute(
        "INSERT INTO github_repository_rules VALUES (?1,?2,?3,?4,?5,strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         ON CONFLICT(repository) DO UPDATE SET assignee = excluded.assignee, labels = excluded.labels, revision = excluded.revision
         WHERE github_repository_rules.assignee IS NOT excluded.assignee OR github_repository_rules.labels != excluded.labels",
        params![rule.repository, host, rule.assignee, labels, uuid::Uuid::new_v4().to_string()],
    )?;
    if updated != 0 {
        connection.execute(
            "UPDATE github_repository_status SET read_partitions = '[]' WHERE repository = ?1",
            [&rule.repository],
        )?;
        let partition = github::partition_name(Some(host), name);
        connection.execute(
            "DELETE FROM source_connection_removals WHERE ticket_id IN
             (SELECT i.ticket_id FROM external_identities i
              LEFT JOIN github_ticket_bindings b USING(ticket_id)
              LEFT JOIN github_legacy_ticket_bindings l USING(ticket_id)
              WHERE i.provider = 'github' AND (i.partition = ?1 COLLATE NOCASE OR b.repository = ?2
                OR (b.repository IS NULL AND EXISTS (
                    SELECT 1 FROM github_legacy_repository_rules rr
                    WHERE rr.connection_id = l.connection_id AND rr.repository = ?2))))",
            params![partition, rule.repository],
        )?;
        connection.execute(
            "UPDATE source_sync SET discovery_matches = NULL WHERE ticket_id IN
             (SELECT ticket_id FROM external_identities WHERE provider = 'github' AND partition = ?1 COLLATE NOCASE)",
            [partition],
        )?;
    }
    connection.execute(
        "UPDATE github_legacy_repository_rules SET resolved = 1 WHERE repository = ?1",
        [&rule.repository],
    )?;
    Ok(())
}

struct RuleRow {
    repository: String,
    host: String,
    assignee: Option<String>,
    labels: String,
    last_refreshed_at: Option<String>,
    error_code: Option<String>,
    error_message: Option<String>,
}

fn repositories(connection: &Connection) -> Result<Vec<GithubRepository>, Error> {
    let active_projects = load_active_projects(connection)?;
    let by_remote = projects_by_remote(&active_projects);
    let logins = ProjectLogins::load(connection)?;
    repositories_with_data(connection, &by_remote, &logins)
}

fn repositories_with_data(
    connection: &Connection,
    projects_by_remote: &HashMap<String, SourceRepositoryProject>,
    logins: &ProjectLogins,
) -> Result<Vec<GithubRepository>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT r.repository, r.host, r.assignee, r.labels, s.last_refreshed_at, s.error_code, s.error_message
         FROM github_repository_rules r LEFT JOIN github_repository_status s USING(repository)
         ORDER BY r.repository",
    )?;
    let rules = statement
        .query_map([], |row| {
            Ok(RuleRow {
                repository: row.get(0)?,
                host: row.get(1)?,
                assignee: row.get(2)?,
                labels: row.get(3)?,
                last_refreshed_at: row.get(4)?,
                error_code: row.get(5)?,
                error_message: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rules.is_empty() {
        return Ok(Vec::new());
    }
    let mut rule_repos: HashSet<String> = HashSet::with_capacity(rules.len());
    let mut partition_to_rule: HashMap<String, String> = HashMap::with_capacity(rules.len());
    let mut needs_legacy_failures = false;
    for rule in &rules {
        let repo_lower = rule.repository.to_ascii_lowercase();
        let expected_partition = if rule.host == PUBLIC_HOST {
            rule.repository.chars().skip(11).collect::<String>()
        } else {
            format!("@{}", rule.repository)
        }
        .to_ascii_lowercase();
        partition_to_rule.insert(expected_partition, repo_lower.clone());
        rule_repos.insert(repo_lower);
        if rule.error_code.is_none() {
            needs_legacy_failures = true;
        }
    }
    let mut counts: HashMap<String, usize> = HashMap::with_capacity(rules.len());
    {
        let mut ticket_stmt = connection.prepare_cached(
            "SELECT i.partition, b.repository
             FROM external_identities i
             JOIN external_ownership o USING(ticket_id)
             JOIN tickets t ON t.id = i.ticket_id
             LEFT JOIN github_ticket_bindings b USING(ticket_id)
             WHERE i.provider = 'github' AND o.authority = 'external' AND t.trashed = 0",
        )?;
        let mut rows = ticket_stmt.query([])?;
        while let Some(row) = rows.next()? {
            let partition: Option<String> = row.get(0)?;
            let bound: Option<String> = row.get(1)?;
            let mut matched_by_partition = None;
            if let Some(ref part) = partition {
                let part_lower = part.to_ascii_lowercase();
                if let Some(repo_key) = partition_to_rule.get(&part_lower) {
                    *counts.entry(repo_key.clone()).or_insert(0) += 1;
                    matched_by_partition = Some(repo_key.as_str());
                }
            }
            if let Some(ref bound_repo) = bound {
                let bound_lower = bound_repo.to_ascii_lowercase();
                let other_rule_exists = partition
                    .as_deref()
                    .is_some_and(|part| rule_repos.contains(&repository_for_partition(part)));
                if !other_rule_exists
                    && matched_by_partition != Some(bound_lower.as_str())
                    && rule_repos.contains(&bound_lower)
                {
                    *counts.entry(bound_lower).or_insert(0) += 1;
                }
            }
        }
    }
    let mut legacy_failures = if needs_legacy_failures {
        load_pending_legacy_failures(connection)?
    } else {
        HashMap::new()
    };
    let mut repositories = Vec::with_capacity(rules.len());
    for rule in rules {
        let (site, path) = repository_parts(&rule.repository)?;
        let remote_key = format!("{}/{path}", github::site_host(site)).to_ascii_lowercase();
        let project = projects_by_remote.get(&remote_key).cloned();
        let project_login = project
            .as_ref()
            .and_then(|project| logins.get(&project.id, site));
        let repo_lower = rule.repository.to_ascii_lowercase();
        let tracked_tickets =
            u32::try_from(counts.get(&repo_lower).copied().unwrap_or(0)).unwrap_or(u32::MAX);
        let legacy_failure = if rule.error_code.is_none() {
            legacy_failures.remove(&repo_lower)
        } else {
            None
        };
        repositories.push(GithubRepository {
            rule: GithubRepositoryRule {
                repository: rule.repository,
                assignee: rule.assignee,
                labels: serde_json::from_str(&rule.labels)?,
            },
            project,
            project_login,
            tracked_tickets,
            last_refreshed_at: rule.last_refreshed_at,
            error: rule
                .error_code
                .map(|code| SourceFailure {
                    code,
                    message: rule.error_message.unwrap_or_default(),
                })
                .or(legacy_failure),
        });
    }
    Ok(repositories)
}

fn load_pending_legacy_failures(
    connection: &Connection,
) -> Result<HashMap<String, SourceFailure>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT r.repository, a.login, s.error_code, s.error_message
         FROM github_legacy_repository_rules r
         JOIN github_legacy_accounts a USING(connection_id)
         JOIN github_legacy_status s USING(connection_id)
         WHERE r.resolved = 0 AND s.error_code IS NOT NULL
         ORDER BY s.last_attempt_at DESC, r.connection_id",
    )?;
    let mut rows = statement.query([])?;
    let mut grouped: HashMap<String, (String, Vec<String>)> = HashMap::new();
    while let Some(row) = rows.next()? {
        let repository: String = row.get(0)?;
        let login: String = row.get(1)?;
        let error_code: String = row.get(2)?;
        let message: Option<String> = row.get(3)?;
        let entry = grouped
            .entry(repository.to_ascii_lowercase())
            .or_insert_with(|| (error_code, Vec::new()));
        if let Some(message) = message {
            let detail = format!("Previous GitHub login {login}: {message}");
            if !entry.1.contains(&detail) {
                entry.1.push(detail);
            }
        }
    }
    Ok(grouped
        .into_iter()
        .map(|(repo, (code, messages))| {
            (
                repo,
                SourceFailure {
                    code,
                    message: messages.join("\n"),
                },
            )
        })
        .collect())
}

pub(super) fn repository_for_partition(partition: &str) -> String {
    partition
        .strip_prefix('@')
        .map_or_else(|| format!("{PUBLIC_HOST}/{partition}"), str::to_owned)
        .to_ascii_lowercase()
}

pub(super) fn tracked_job<'a>(
    repository: Option<&'a str>,
    legacy: Option<&'a str>,
) -> Option<GithubRefreshJob<'a>> {
    repository
        .map(GithubRefreshJob::Tracked)
        .or_else(|| legacy.map(GithubRefreshJob::Legacy))
}

const ACTIVE_RULE: &str = "NOT EXISTS (
    SELECT 1 FROM github_legacy_repository_rules l WHERE l.repository = r.repository AND l.resolved = 0
)";

pub(super) fn active_repository_rules(
    connection: &Connection,
    repositories: impl Iterator<Item = String>,
) -> Result<std::collections::HashSet<String>, Error> {
    let repositories: std::collections::HashSet<_> = repositories.collect();
    if repositories.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let mut statement = connection.prepare_cached(&format!(
        "SELECT r.repository FROM json_each(?1) repos
         JOIN github_repository_rules r ON r.repository = repos.value WHERE {ACTIVE_RULE}"
    ))?;
    Ok(statement
        .query_map([serde_json::to_string(&repositories)?], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(super) fn all_active_repository_rules(
    connection: &Connection,
) -> Result<std::collections::HashSet<String>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT lower(r.repository) FROM github_repository_rules r WHERE {ACTIVE_RULE}"
    ))?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(super) fn selected_job(
    connection: &Connection,
    ticket_id: &str,
    partition: &str,
) -> Result<Option<String>, Error> {
    let repository = repository_for_partition(partition);
    let has_rule: bool = connection
        .prepare_cached(&format!(
            "SELECT EXISTS(SELECT 1 FROM github_repository_rules r WHERE r.repository = ?1 AND {ACTIVE_RULE})"
        ))?
        .query_row([&repository], |row| row.get(0))?;
    if has_rule {
        return Ok(Some(GithubRefreshJob::Rule(&repository).id()));
    }
    selected_bound_job(connection, ticket_id)
}

pub(super) fn selected_bound_job(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Option<String>, Error> {
    let bindings: (Option<String>, Option<String>) = connection
        .prepare_cached(
            "SELECT b.repository, l.connection_id FROM external_identities i
             LEFT JOIN github_ticket_bindings b USING(ticket_id)
             LEFT JOIN github_legacy_ticket_bindings l USING(ticket_id) WHERE i.ticket_id = ?1",
        )?
        .query_row([ticket_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(tracked_job(bindings.0.as_deref(), bindings.1.as_deref()).map(GithubRefreshJob::id))
}

pub(super) fn bind_ticket(
    connection: &Connection,
    ticket_id: &str,
    repository: &str,
) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO github_ticket_bindings (ticket_id, repository)
         SELECT ?1, ?2 FROM external_ownership WHERE ticket_id = ?1 AND authority = 'external'
         ON CONFLICT(ticket_id) DO UPDATE SET repository = excluded.repository
         WHERE github_ticket_bindings.repository <> excluded.repository",
        params![ticket_id, repository],
    )?;
    Ok(())
}

struct CachedProjectRoutes {
    by_remote: HashMap<String, SourceRepositoryProject>,
    logins: ProjectLogins,
}

impl CachedProjectRoutes {
    fn load(connection: &Connection) -> Result<Self, Error> {
        let active_projects = load_active_projects(connection)?;
        let by_remote = projects_by_remote(&active_projects);
        let logins = ProjectLogins::load(connection)?;
        Ok(Self { by_remote, logins })
    }

    fn route_for(&self, repository: &str) -> Result<RepositoryRoute, Error> {
        let (site, path) = repository_parts(repository)?;
        let remote_key = format!("{}/{path}", github::site_host(site)).to_ascii_lowercase();
        let project = self.by_remote.get(&remote_key).cloned();
        let login = project
            .as_ref()
            .and_then(|project| self.logins.get(&project.id, site));
        Ok((project, login))
    }

    fn login_for(&self, repository: &str) -> Result<Option<String>, Error> {
        let (site, path) = repository_parts(repository)?;
        let remote_key = format!("{}/{path}", github::site_host(site)).to_ascii_lowercase();
        Ok(self
            .by_remote
            .get(&remote_key)
            .and_then(|project| self.logins.get(&project.id, site)))
    }
}

fn rule_job(
    rule: GithubRepositoryRule,
    login: Option<String>,
    saved_revision: String,
    saved_at: String,
) -> Result<ConfiguredSource, Error> {
    let (host, _) = repository_parts(&rule.repository)?;
    let mut config = rule_configuration(&rule, login.as_deref())?;
    config.remove(github::SITE_CONFIG);
    let revision = serde_json::to_string(&(saved_revision, &login))?;
    Ok(ConfiguredSource {
        saved: SavedSource {
            id: GithubRefreshJob::Rule(&rule.repository).id(),
            name: rule.repository.clone(),
            provider: GITHUB_INTEGRATION.into(),
            config: config.clone(),
            account: login.unwrap_or_default(),
            saved_at,
            secret_fields: Vec::new(),
            session_secret_fields: Vec::new(),
        },
        derived: github::legacy_derived_configuration(GITHUB_INTEGRATION, host, &config)
            .unwrap_or_default(),
        revision,
        site: if host == PUBLIC_HOST {
            String::new()
        } else {
            host.into()
        },
        credentials: crate::keys::References::new(),
        credential_binding: None,
        permitted_env: Default::default(),
        account_key: String::new(),
        github_integration: true,
    })
}

pub(super) fn refresh_job(
    connection: &Connection,
    job: GithubRefreshJob<'_>,
) -> Result<Option<ConfiguredSource>, Error> {
    if let GithubRefreshJob::Rule(repository) = job {
        let row: Option<(String, Option<String>, String, String, String)> = connection
            .prepare_cached(
                "SELECT r.repository, r.assignee, r.labels, r.revision, r.saved_at
                 FROM github_repository_rules r
                 WHERE r.repository = ?1
                   AND NOT EXISTS (
                       SELECT 1 FROM github_legacy_repository_rules l
                       WHERE l.repository = r.repository AND l.resolved = 0
                   )",
            )?
            .query_row([repository], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .optional()?;
        let Some((stored_repository, assignee, labels, saved_revision, saved_at)) = row else {
            return Ok(None);
        };
        if stored_repository != repository {
            return Ok(None);
        }
        let rule = GithubRepositoryRule {
            repository: stored_repository,
            assignee,
            labels: serde_json::from_str(&labels)?,
        };
        let (_, login) = repository_route(connection, &rule.repository)?;
        return Ok(Some(rule_job(rule, login, saved_revision, saved_at)?));
    }
    let target = job.id();
    Ok(refresh_jobs(connection)?
        .into_iter()
        .find(|entry| entry.saved.id == target))
}

pub(super) fn refresh_jobs(connection: &Connection) -> Result<Vec<ConfiguredSource>, Error> {
    let mut routes: Option<CachedProjectRoutes> = None;
    let mut jobs = Vec::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT r.repository, r.assignee, r.labels, r.revision, r.saved_at
             FROM github_repository_rules r WHERE NOT EXISTS (
                 SELECT 1 FROM github_legacy_repository_rules l WHERE l.repository = r.repository AND l.resolved = 0)
             ORDER BY r.repository",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let repository: String = row.get(0)?;
            let rule = GithubRepositoryRule {
                repository,
                assignee: row.get(1)?,
                labels: serde_json::from_str(&row.get::<_, String>(2)?)?,
            };
            let cached_routes = match &routes {
                Some(cached) => cached,
                None => routes.insert(CachedProjectRoutes::load(connection)?),
            };
            let login = cached_routes.login_for(&rule.repository)?;
            let saved_revision: String = row.get(3)?;
            let saved_at: String = row.get(4)?;
            jobs.push(rule_job(rule, login, saved_revision, saved_at)?);
        }
    }
    {
        let mut statement = connection.prepare_cached(
            "SELECT b.repository, a.connection_id, a.host, a.login, a.account_key, MIN(i.locator)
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
             ORDER BY b.repository, a.connection_id",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let repository: Option<String> = row.get(0)?;
            let legacy: Option<String> = row.get(1)?;
            let Some(job) = tracked_job(repository.as_deref(), legacy.as_deref()) else {
                continue;
            };
            let (host, login, account_key, name): (String, Option<String>, String, String) =
                match job {
                    GithubRefreshJob::Tracked(repository) => {
                        let (host, name) = repository_parts(repository)?;
                        let cached_routes = match &routes {
                            Some(cached) => cached,
                            None => routes.insert(CachedProjectRoutes::load(connection)?),
                        };
                        (
                            host.into(),
                            cached_routes.login_for(repository)?,
                            String::new(),
                            name.into(),
                        )
                    }
                    GithubRefreshJob::Legacy(_) => {
                        let locator: String = row.get(5)?;
                        let Ok((name, _)) = github::split_locator(&locator) else {
                            continue;
                        };
                        (row.get(2)?, row.get(3)?, row.get(4)?, name.into())
                    }
                    GithubRefreshJob::Rule(_) => continue,
                };
            let revision = serde_json::to_string(&(&host, &login, &account_key))?;
            let mut source = workflow_source(&host, login, account_key, &[name], revision);
            // A connector request still needs a schema-valid configuration; this
            // job owns only the issues explicitly bound to it.
            source.derived.partitions.clear();
            source.saved.id = job.id();
            jobs.push(source);
        }
    }
    Ok(jobs)
}

impl Workspace {
    pub(super) fn reconcile_github_with_engine(&mut self, engine: &Engine) -> Result<(), Error> {
        self.reconcile_github_migration(|host, login| {
            checked_host(engine, host, login)
                .ok()
                .map(|(_, account)| account.into())
        })?;
        Ok(())
    }

    /// Binds a workflow to the selected Project login on this host, or to the
    /// currently active login. Every request uses the verified credential.
    pub fn github_account_for_project(
        &self,
        engine: &Engine,
        project: Option<&str>,
        host: &str,
    ) -> Result<(Engine, ConnectionInfo), Error> {
        let host = normalized_host(host)?;
        let login = self.github_project_login(project, &host)?;
        Ok(checked_host(engine, &host, login.as_deref())?)
    }
}

pub(super) fn is_integration_target(source: &ConfiguredSource) -> bool {
    source.github_integration
}

pub(super) fn workflow_target(
    connection: &Connection,
    host: &str,
    project: Option<&str>,
    destinations: &[String],
) -> Result<ConfiguredSource, Error> {
    let login = project_login(connection, project, host)?;
    let revision = serde_json::to_string(&(host, &login))?;
    Ok(workflow_source(
        host,
        login,
        String::new(),
        destinations,
        revision,
    ))
}

pub(super) fn recovery_target(
    host: &str,
    login: Option<String>,
    account_key: Option<String>,
    destination: &str,
) -> ConfiguredSource {
    workflow_source(
        host,
        login,
        account_key.unwrap_or_default(),
        &[destination.to_owned()],
        String::new(),
    )
}

fn workflow_source(
    host: &str,
    login: Option<String>,
    account_key: String,
    destinations: &[String],
    revision: String,
) -> ConfiguredSource {
    let mut config = host_configuration(host, login.as_deref());
    config.remove(github::SITE_CONFIG);
    config.insert(super::REPOSITORIES.into(), json!(destinations));
    ConfiguredSource {
        derived: github::legacy_derived_configuration(GITHUB_INTEGRATION, host, &config)
            .unwrap_or_default(),
        saved: SavedSource {
            id: GITHUB_INTEGRATION.into(),
            name: github::DISPLAY_NAME.into(),
            provider: GITHUB_INTEGRATION.into(),
            config,
            account: login.unwrap_or_default(),
            saved_at: String::new(),
            secret_fields: Vec::new(),
            session_secret_fields: Vec::new(),
        },
        revision,
        site: if host == PUBLIC_HOST {
            String::new()
        } else {
            host.into()
        },
        credentials: crate::keys::References::new(),
        credential_binding: None,
        permitted_env: Default::default(),
        account_key,
        github_integration: true,
    }
}

pub(super) fn resolve_assignee<'a>(
    provider: &str,
    config: &'a ConfigValues,
    login: &str,
) -> std::borrow::Cow<'a, ConfigValues> {
    if provider == GITHUB_INTEGRATION
        && config.get("assignee").and_then(Value::as_str) == Some("@me")
    {
        let mut config = config.clone();
        config.insert("assignee".into(), json!(login));
        return std::borrow::Cow::Owned(config);
    }
    std::borrow::Cow::Borrowed(config)
}

pub(super) fn forget_device_settings(connection: &Connection) -> Result<(), Error> {
    if crate::backup::table_exists(connection, "github_repository_rules")? {
        connection.execute_batch(
            "DELETE FROM github_repository_status;
             DELETE FROM github_repository_rules;
             DELETE FROM github_project_logins;
             DELETE FROM github_ticket_bindings;
             DELETE FROM github_tracked_status;
             DELETE FROM github_legacy_ticket_bindings;
             DELETE FROM github_legacy_status;
             DELETE FROM github_legacy_repository_rules;
             DELETE FROM github_legacy_accounts;",
        )?;
    }
    Ok(())
}

pub(super) fn retain_device_settings(
    restored: &Connection,
    current: &Connection,
) -> Result<(), Error> {
    let hold_order = super::configured_storage::has_hold_order(current)?;
    for (select, copy) in [
        (
            "SELECT * FROM github_repository_rules",
            "INSERT INTO github_repository_rules VALUES (?1,?2,?3,?4,?5,?6)",
        ),
        (
            if hold_order {
                "SELECT * FROM github_repository_status"
            } else {
                "SELECT *, NULL FROM github_repository_status"
            },
            "INSERT INTO github_repository_status VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        ),
        (
            if hold_order {
                "SELECT * FROM github_tracked_status"
            } else {
                "SELECT *, NULL FROM github_tracked_status"
            },
            "INSERT INTO github_tracked_status VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        ),
        (
            "SELECT * FROM github_legacy_accounts",
            "INSERT INTO github_legacy_accounts VALUES (?1,?2,?3,?4,?5)",
        ),
        (
            "SELECT * FROM github_legacy_status",
            "INSERT INTO github_legacy_status VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        ),
        (
            "SELECT * FROM github_legacy_repository_rules",
            "INSERT INTO github_legacy_repository_rules VALUES (?1,?2,?3,?4,?5)",
        ),
        (
            "SELECT * FROM github_project_logins",
            "INSERT INTO github_project_logins SELECT ?1,?2,?3 WHERE EXISTS(SELECT 1 FROM projects WHERE id = ?1)",
        ),
    ] {
        let mut statement = current.prepare(select)?;
        let width = statement.column_count();
        let mut rows = statement.query([])?;
        let mut insert = restored.prepare(copy)?;
        while let Some(row) = rows.next()? {
            let values = (0..width)
                .map(|index| row.get::<_, rusqlite::types::Value>(index))
                .collect::<Result<Vec<_>, _>>()?;
            insert.execute(rusqlite::params_from_iter(values))?;
        }
    }
    for (select, copy) in [
        (
            "SELECT b.ticket_id, b.repository, i.external_id FROM github_ticket_bindings b JOIN external_identities i USING(ticket_id)",
            "INSERT INTO github_ticket_bindings (ticket_id,repository)
             SELECT ticket_id, ?2 FROM external_identities WHERE ticket_id = ?1 AND provider = 'github' AND external_id = ?3",
        ),
        (
            "SELECT b.ticket_id, b.connection_id, i.external_id FROM github_legacy_ticket_bindings b JOIN external_identities i USING(ticket_id)",
            "INSERT INTO github_legacy_ticket_bindings (ticket_id,connection_id)
             SELECT ticket_id, ?2 FROM external_identities WHERE ticket_id = ?1 AND provider = 'github' AND external_id = ?3",
        ),
    ] {
        let mut statement = current.prepare(select)?;
        let mut rows = statement.query([])?;
        let mut insert = restored.prepare(copy)?;
        while let Some(row) = rows.next()? {
            insert.execute(params![
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?
            ])?;
        }
    }
    Ok(())
}

impl Workspace {
    /// A version of local GitHub settings for desktop consumers that need to reload
    /// their previews after someone changes repositories or Project login choices.
    pub fn github_integration_revision(&self) -> Result<Option<String>, Error> {
        Ok(self.connection.query_row(
            "SELECT group_concat(value, ',') FROM (
                SELECT revision AS value FROM github_repository_rules
                UNION ALL SELECT project_id || '/' || host || '/' || login FROM github_project_logins
                ORDER BY value
             )",
            [],
            |row| row.get(0),
        )?)
    }
}
