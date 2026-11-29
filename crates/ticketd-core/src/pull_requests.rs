//! Observations of linked pull requests. Authored evidence lives in the
//! Workspace. GitHub responses live in a separate, device-local cache.

mod attention;
mod cache;

pub use attention::GithubPullRequestAttention;

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    Error, Evidence, Workspace, embedded_attachments, relationships,
    source::{
        SourceError,
        github::{GH_NOT_INSTALLED, GithubConnector, PULL_REQUEST_HOST},
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct GithubPullRequest {
    pub repository: String,
    pub number: u32,
}

impl GithubPullRequest {
    pub(crate) fn from_url(value: &str) -> Option<Self> {
        let url = Url::parse(value).ok()?;
        if url.scheme() != "https"
            || url.host_str() != Some(PULL_REQUEST_HOST)
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let mut segments = url.path().trim_end_matches('/').split('/').skip(1);
        let owner = segments.next().filter(|owner| repository_part(owner))?;
        let name = segments.next().filter(|name| repository_part(name))?;
        if segments.next()? != "pull" {
            return None;
        }
        let number = segments.next()?.parse::<u32>().ok().filter(|n| *n > 0)?;
        Some(Self {
            repository: format!("{owner}/{name}").to_ascii_lowercase(),
            number,
        })
    }
}

fn repository_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// All authored records for the same PR, newest first.
#[derive(Debug, Serialize)]
pub struct LinkedPullRequest {
    pub key: GithubPullRequest,
    pub evidence: Vec<Evidence>,
}

pub(crate) fn group_linked_evidence(
    items: impl IntoIterator<Item = (GithubPullRequest, Evidence)>,
) -> Vec<LinkedPullRequest> {
    let mut groups: Vec<LinkedPullRequest> = Vec::new();
    let mut positions = HashMap::new();
    for (key, item) in items {
        let position = *positions.entry(key.clone()).or_insert_with(|| {
            let position = groups.len();
            groups.push(LinkedPullRequest {
                key,
                evidence: Vec::new(),
            });
            position
        });
        groups[position].evidence.push(item);
    }
    groups
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestRead {
    /// Reuses the last observation verified for the currently selected credential.
    /// The GitHub CLI resolves the credential locally. No HTTPS requests are made.
    Cached,
    /// Refreshes links with no recent successful read.
    IfStale,
    /// Refreshes all of the ticket's linked pull requests.
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestState {
    Open,
    Draft,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestObservation {
    pub title: String,
    pub state: GithubPullRequestState,
    pub ended_at: Option<DateTime<Utc>>,
    pub last_checked_at: DateTime<Utc>,
    #[serde(default)]
    pub review: Option<GithubPullRequestReview>,
    #[serde(default)]
    pub checks: Option<GithubPullRequestChecks>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestReviewDecision {
    Approved,
    ChangesRequested,
    Required,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestReview {
    pub decision: GithubPullRequestReviewDecision,
    pub reviewer: Option<String>,
    pub submitted_at: Option<DateTime<Utc>>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestCheckStatus {
    Pending,
    Running,
    Failed,
    Passed,
    NoChecks,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestCheckSource {
    Head,
    TestMerge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestRevision {
    pub sha: String,
    pub source: GithubPullRequestCheckSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestCheckState {
    Pending,
    Queued,
    Running,
    Waiting,
    Passed,
    Failed,
    Neutral,
    Skipped,
    Cancelled,
    TimedOut,
    ActionRequired,
    Stale,
    StartupFailure,
    Error,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestCheck {
    pub id: String,
    pub name: String,
    pub state: GithubPullRequestCheckState,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestChecks {
    pub status: GithubPullRequestCheckStatus,
    pub head_sha: String,
    pub revision: Option<GithubPullRequestRevision>,
    pub items: Vec<GithubPullRequestCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GithubPullRequestProblem {
    GithubCliMissing,
    GithubSignIn,
    GithubUnavailable,
    ProjectLoginUnavailable,
    LoginChanged,
    AccessDenied,
    ReadUnavailable,
    RateLimited { retry_at: Option<DateTime<Utc>> },
}

#[derive(Debug, Clone, Serialize)]
pub struct GithubPullRequestWatch {
    pub key: GithubPullRequest,
    pub observation: Option<GithubPullRequestObservation>,
    pub problem: Option<GithubPullRequestProblem>,
    pub login: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CachedWatch {
    account_id: Option<String>,
    login: Option<String>,
    observation: Option<GithubPullRequestObservation>,
    problem: Option<GithubPullRequestProblem>,
}

impl CachedWatch {
    fn present(self, key: GithubPullRequest, pinned_login: Option<&str>) -> GithubPullRequestWatch {
        GithubPullRequestWatch {
            key,
            observation: self.observation,
            problem: self.problem,
            login: self.login.or_else(|| pinned_login.map(str::to_owned)),
        }
    }

    fn is_recent(&self, now: DateTime<Utc>) -> bool {
        self.problem.is_none()
            && self.observation.as_ref().is_some_and(|observed| {
                now.signed_duration_since(observed.last_checked_at)
                    .num_seconds()
                    < 60
            })
    }
}

impl Workspace {
    pub fn linked_pull_requests(
        &self,
        reference: &str,
        read: GithubPullRequestRead,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        self.read_linked_pull_requests(reference, read, &GithubConnector::for_pull_requests())
    }

    pub(crate) fn read_linked_pull_requests(
        &self,
        reference: &str,
        read: GithubPullRequestRead,
        github: &GithubConnector,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        let (ticket_id, pin, keys) = self.read(|_| {
            let ticket_id = relationships::id(&self.connection, reference)?;
            let pin = self.pull_request_login(&ticket_id)?;
            let keys = self
                .linked_pull_request_evidence(&ticket_id)?
                .into_iter()
                .map(|link| link.key)
                .collect::<Vec<_>>();
            Ok((ticket_id, pin, keys))
        })?;
        if keys.is_empty() {
            return Ok(Vec::new());
        }

        let pin = pin.as_deref();
        let started = Utc::now();
        let (scoped, fingerprint) = match github.pull_request_credential(pin) {
            Ok(credential) => credential,
            Err(error) => return Ok(with_problem(keys, pin, account_problem(&error, pin))),
        };
        let cache = cache::open(&self.connection)?;
        let workspace_id = embedded_attachments::workspace_id(&self.connection)?;
        let cache = cache::Account::new(cache, workspace_id, fingerprint);
        let mut watches = keys
            .into_iter()
            .map(|key| {
                let cached = cache.get(&key, pin)?;
                Ok((key, cached))
            })
            .collect::<Result<Vec<_>, Error>>()?;

        let needs_check = |cached: &CachedWatch| match read {
            GithubPullRequestRead::Cached => false,
            GithubPullRequestRead::IfStale => !cached.is_recent(started),
            GithubPullRequestRead::Refresh => true,
        };
        let refreshed = watches.iter().any(|(_, cached)| needs_check(cached));
        if refreshed {
            refresh_watches(&cache, &scoped, &mut watches, pin, started, needs_check)?;
        }

        // A ticket can move Projects or the GitHub CLI can switch accounts
        // while HTTPS is in flight. Re-read the ticket's current selection
        // before returning anything read with the former credential.
        let still_selected = !refreshed
            || github
                .pull_request_credential(pin)
                .is_ok_and(|(_, current)| current == fingerprint);
        let current_pin = self.read(|_| self.pull_request_login(&ticket_id))?;
        if !still_selected || current_pin.as_deref() != pin {
            return Ok(with_problem(
                watches.into_iter().map(|(key, _)| key),
                current_pin.as_deref(),
                GithubPullRequestProblem::LoginChanged,
            ));
        }
        Ok(watches
            .into_iter()
            .map(|(key, cached)| cached.present(key, pin))
            .collect())
    }

    fn pull_request_login(&self, ticket_id: &str) -> Result<Option<String>, Error> {
        let project = self.connection.query_row(
            "SELECT project_id FROM tickets WHERE id = ?1",
            [ticket_id],
            |row| row.get::<_, Option<String>>(0),
        )?;
        self.github_project_login(project.as_deref(), PULL_REQUEST_HOST)
    }
}

fn refresh_watches(
    cache: &cache::Account,
    github: &GithubConnector,
    watches: &mut [(GithubPullRequest, CachedWatch)],
    pin: Option<&str>,
    started: DateTime<Utc>,
    needs_check: impl Fn(&CachedWatch) -> bool,
) -> Result<(), Error> {
    let account = match github.verify_pull_request_account(pin) {
        Ok(account) => account,
        Err(error) => {
            let problem = account_problem(&error, pin);
            if hides_observation(&problem) {
                return revoke_account(cache, watches, problem, started);
            }
            for (key, cached) in watches {
                cached.problem = Some(problem.clone());
                if cached.account_id.is_some() {
                    cache.put(key, cached, started)?;
                    *cached = cache.get(key, pin)?;
                }
            }
            return Ok(());
        }
    };

    let mut rate_limit: Option<GithubPullRequestProblem> = None;
    for (key, cached) in watches.iter_mut() {
        if cached.account_id != account.account_id {
            *cached = CachedWatch::default();
        }
        if !needs_check(cached) {
            continue;
        }
        cached.login = Some(account.account.clone());
        cached.account_id = account.account_id.clone();
        let result = match &rate_limit {
            Some(problem) => Err(problem.clone()),
            None => github
                .read_pull_request(key)
                .map_err(|error| pull_request_problem(&error, pin)),
        };
        match result {
            Ok(observed) => {
                cached.observation = Some(observed);
                cached.problem = None;
            }
            Err(
                problem @ (GithubPullRequestProblem::GithubSignIn
                | GithubPullRequestProblem::ProjectLoginUnavailable),
            ) => {
                return revoke_account(cache, watches, problem, started);
            }
            Err(problem) => {
                if hides_observation(&problem) {
                    cached.observation = None;
                }
                if matches!(problem, GithubPullRequestProblem::RateLimited { .. }) {
                    rate_limit = Some(problem.clone());
                }
                cached.problem = Some(problem);
            }
        }
        cache.put(key, cached, started)?;
        *cached = cache.get(key, pin)?;
    }
    Ok(())
}

fn revoke_account(
    cache: &cache::Account,
    watches: &mut [(GithubPullRequest, CachedWatch)],
    problem: GithubPullRequestProblem,
    started: DateTime<Utc>,
) -> Result<(), Error> {
    cache.revoke(started)?;
    for (_, cached) in watches {
        *cached = CachedWatch {
            problem: Some(problem.clone()),
            ..Default::default()
        };
    }
    Ok(())
}

fn with_problem(
    keys: impl IntoIterator<Item = GithubPullRequest>,
    pin: Option<&str>,
    problem: GithubPullRequestProblem,
) -> Vec<GithubPullRequestWatch> {
    keys.into_iter()
        .map(|key| GithubPullRequestWatch {
            key,
            observation: None,
            problem: Some(problem.clone()),
            login: pin.map(str::to_owned),
        })
        .collect()
}

fn hides_observation(problem: &GithubPullRequestProblem) -> bool {
    matches!(
        problem,
        GithubPullRequestProblem::AccessDenied
            | GithubPullRequestProblem::GithubSignIn
            | GithubPullRequestProblem::GithubCliMissing
            | GithubPullRequestProblem::ProjectLoginUnavailable
            | GithubPullRequestProblem::LoginChanged
    )
}

fn account_problem(error: &SourceError, pin: Option<&str>) -> GithubPullRequestProblem {
    match error {
        SourceError::Unavailable(message) if message == GH_NOT_INSTALLED => {
            GithubPullRequestProblem::GithubCliMissing
        }
        SourceError::Unauthenticated(_)
        | SourceError::Forbidden(_)
        | SourceError::NotFound(_)
        | SourceError::SignIn { .. } => {
            if pin.is_some() {
                GithubPullRequestProblem::ProjectLoginUnavailable
            } else {
                GithubPullRequestProblem::GithubSignIn
            }
        }
        SourceError::RateLimited { retry_after_secs } => rate_limited(*retry_after_secs),
        _ => GithubPullRequestProblem::GithubUnavailable,
    }
}

fn pull_request_problem(error: &SourceError, pin: Option<&str>) -> GithubPullRequestProblem {
    match error {
        SourceError::Forbidden(_) | SourceError::NotFound(_) => {
            GithubPullRequestProblem::AccessDenied
        }
        SourceError::Unauthenticated(_) | SourceError::SignIn { .. } => account_problem(error, pin),
        SourceError::RateLimited { retry_after_secs } => rate_limited(*retry_after_secs),
        _ => GithubPullRequestProblem::ReadUnavailable,
    }
}

fn rate_limited(retry_after: Option<u64>) -> GithubPullRequestProblem {
    GithubPullRequestProblem::RateLimited {
        retry_at: retry_after.and_then(|secs| {
            Utc::now().checked_add_signed(TimeDelta::try_seconds(secs.try_into().ok()?)?)
        }),
    }
}
