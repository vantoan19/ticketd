//! Observations of linked pull requests. Authored evidence lives in the
//! Workspace. GitHub responses live in a separate, device-local cache.

mod attention;
mod cache;
mod refresh;

pub(crate) use refresh::GithubPullRequestRefresher;

pub use attention::GithubPullRequestAttention;

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use url::Url;

pub(crate) const PULL_REQUEST_BACKGROUND_INTERVAL: TimeDelta = TimeDelta::minutes(5);
const FOREGROUND_INTERVAL: TimeDelta = TimeDelta::minutes(1);

use crate::{
    Error, Evidence, Workspace,
    source::{
        SourceError,
        github::{GH_NOT_INSTALLED, GithubConnector, PULL_REQUEST_HOST},
    },
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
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
    #[serde(skip)]
    attempted_at: Option<DateTime<Utc>>,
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
                now.signed_duration_since(observed.last_checked_at) < FOREGROUND_INTERVAL
            })
    }
}

impl Workspace {
    pub fn linked_pull_requests(
        &self,
        reference: &str,
        read: GithubPullRequestRead,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        GithubPullRequestRefresher::shared().read_ticket(
            self,
            reference,
            read,
            &GithubConnector::for_pull_requests(),
        )
    }

    /// Updates due observations on this device and reports whether the cache changed.
    pub fn refresh_linked_pull_requests(&self, foreground: Option<&str>) -> Result<bool, Error> {
        GithubPullRequestRefresher::shared().tick(
            self,
            foreground,
            &GithubConnector::for_pull_requests(),
        )
    }

    #[cfg(any(test, feature = "test-schema"))]
    pub(crate) fn read_linked_pull_requests(
        &self,
        reference: &str,
        read: GithubPullRequestRead,
        github: &GithubConnector,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        GithubPullRequestRefresher::new(Utc::now).read_ticket(self, reference, read, github)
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

fn revoke_account(
    cache: &cache::Account,
    watches: &mut [(GithubPullRequest, CachedWatch)],
    problem: GithubPullRequestProblem,
    started: DateTime<Utc>,
) -> Result<bool, Error> {
    let changed = cache.revoke(started)?;
    for (_, cached) in watches {
        *cached = CachedWatch {
            problem: Some(problem.clone()),
            ..Default::default()
        };
    }
    Ok(changed)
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

fn account_problem(
    error: &SourceError,
    pin: Option<&str>,
    now: DateTime<Utc>,
) -> GithubPullRequestProblem {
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
        SourceError::RateLimited { retry_after_secs } => rate_limited(*retry_after_secs, now),
        _ => GithubPullRequestProblem::GithubUnavailable,
    }
}

fn pull_request_problem(
    error: &SourceError,
    pin: Option<&str>,
    now: DateTime<Utc>,
) -> GithubPullRequestProblem {
    match error {
        SourceError::Forbidden(_) | SourceError::NotFound(_) => {
            GithubPullRequestProblem::AccessDenied
        }
        SourceError::Unauthenticated(_) | SourceError::SignIn { .. } => {
            account_problem(error, pin, now)
        }
        SourceError::RateLimited { retry_after_secs } => rate_limited(*retry_after_secs, now),
        _ => GithubPullRequestProblem::ReadUnavailable,
    }
}

fn rate_limited(retry_after: Option<u64>, now: DateTime<Utc>) -> GithubPullRequestProblem {
    GithubPullRequestProblem::RateLimited {
        retry_at: i64::try_from(retry_after.unwrap_or(60))
            .ok()
            .and_then(TimeDelta::try_seconds)
            .and_then(|delay| now.checked_add_signed(delay)),
    }
}
