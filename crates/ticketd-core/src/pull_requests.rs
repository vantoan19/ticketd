//! Observations of linked pull requests. Authored evidence lives in the
//! Workspace. GitHub responses live in a separate, device-local cache.

mod attention;
mod cache;
mod refresh;

pub(crate) use refresh::GithubPullRequestRefresher;

pub use attention::GithubPullRequestAttention;

use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::embedded_attachments;

pub(crate) const PULL_REQUEST_BACKGROUND_INTERVAL: TimeDelta = TimeDelta::minutes(5);
const FOREGROUND_INTERVAL: TimeDelta = TimeDelta::minutes(1);

use rusqlite::OptionalExtension;

use crate::{
    Error, Evidence, Workspace,
    source::{
        SourceError,
        github::{GH_NOT_INSTALLED, GithubSource, PULL_REQUEST_HOST},
    },
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GithubPullRequest {
    pub repository: String,
    pub number: u32,
}

impl GithubPullRequest {
    pub(crate) fn is_valid(&self) -> bool {
        self.number > 0
            && self.repository.len() <= 140
            && self
                .repository
                .split_once('/')
                .is_some_and(|(owner, name)| repository_part(owner) && repository_part(name))
    }

    /// Identifies a GitHub pull request supported by the watch cache.
    pub fn from_url(value: &str) -> Option<Self> {
        let url = Url::parse(value).ok()?;
        if !matches!(url.scheme(), "http" | "https")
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

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PullRequestChangesSource {
    Ticket { id: String, evidence_id: String },
    Chat { id: String },
}

#[derive(Debug, Serialize)]
pub struct PullRequestChanges {
    pub changes: crate::chats::turn_changes::TurnChangesView,
    /// GitHub could have more commits than this read could enumerate.
    pub commits_incomplete: bool,
}

pub struct PullRequestChangesRead {
    key: GithubPullRequest,
    login: Option<String>,
}

impl Workspace {
    pub fn prepare_pull_request_changes(
        &self,
        source: PullRequestChangesSource,
        mut key: GithubPullRequest,
    ) -> Result<PullRequestChangesRead, Error> {
        if !key.is_valid() {
            return Err(Error::Chat(
                "This GitHub pull request link is invalid.".into(),
            ));
        }
        key.repository.make_ascii_lowercase();
        let project = match source {
            PullRequestChangesSource::Ticket { id, evidence_id } => {
                let reference = self.ticket_reference_of(&id)?.unwrap_or(id);
                let ticket = self.show_ticket(&reference)?;
                let evidence = self
                    .ticket_evidence(&ticket.reference, &evidence_id)?
                    .filter(|item| item.kind == crate::EvidenceKind::PullRequest)
                    .and_then(|item| GithubPullRequest::from_url(&item.value));
                if evidence.as_ref() != Some(&key) {
                    return Err(Error::Chat(
                        "This pull request is no longer on the ticket.".into(),
                    ));
                }
                ticket.project_id
            }
            PullRequestChangesSource::Chat { id } => self
                .chat(&id)?
                .links
                .into_iter()
                .find(|link| link.kind == crate::ChatLinkKind::Project)
                .map(|link| link.id),
        };
        Ok(PullRequestChangesRead {
            key,
            login: self.github_project_login(project.as_deref(), PULL_REQUEST_HOST)?,
        })
    }
}

impl PullRequestChangesRead {
    pub fn read(self, commit: Option<&str>) -> Result<PullRequestChanges, Error> {
        let (github, _) =
            GithubSource::for_pull_requests().pull_request_credential(self.login.as_deref())?;
        Ok(github.read_pull_request_changes(&self.key, commit)?)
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

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestState {
    Open,
    Draft,
    Merged,
    Closed,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

impl GithubPullRequestObservation {
    fn fresh_until(&self) -> Option<DateTime<Utc>> {
        match self.state {
            GithubPullRequestState::Open | GithubPullRequestState::Draft => self
                .last_checked_at
                .checked_add_signed(PULL_REQUEST_BACKGROUND_INTERVAL),
            GithubPullRequestState::Merged | GithubPullRequestState::Closed => None,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestReviewDecision {
    Approved,
    ChangesRequested,
    Required,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestReview {
    pub decision: GithubPullRequestReviewDecision,
    pub reviewer: Option<String>,
    pub submitted_at: Option<DateTime<Utc>>,
    pub url: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubPullRequestCheckSource {
    Head,
    TestMerge,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestRevision {
    pub sha: String,
    pub source: GithubPullRequestCheckSource,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

impl GithubPullRequestCheckState {
    pub(crate) fn status(self) -> GithubPullRequestCheckStatus {
        use GithubPullRequestCheckStatus as Status;
        match self {
            Self::Failed
            | Self::Cancelled
            | Self::TimedOut
            | Self::ActionRequired
            | Self::Stale
            | Self::StartupFailure
            | Self::Error => Status::Failed,
            Self::Running => Status::Running,
            Self::Pending | Self::Queued | Self::Waiting => Status::Pending,
            Self::Unknown => Status::Unavailable,
            Self::Passed | Self::Neutral | Self::Skipped => Status::Passed,
        }
    }
}

impl GithubPullRequestCheckStatus {
    pub(crate) fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestCheck {
    pub id: String,
    pub name: String,
    pub state: GithubPullRequestCheckState,
    pub url: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequestChecks {
    pub status: GithubPullRequestCheckStatus,
    pub head_sha: String,
    pub revision: Option<GithubPullRequestRevision>,
    pub items: Vec<GithubPullRequestCheck>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct GithubPullRequestWatch {
    pub key: GithubPullRequest,
    pub observation: Option<GithubPullRequestObservation>,
    pub fresh_until: Option<DateTime<Utc>>,
    pub problem: Option<GithubPullRequestProblem>,
    pub login: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The sidecar's attempt order as a decimal string for the desktop bridge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt_order: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CachedWatch {
    account_id: Option<String>,
    login: Option<String>,
    observation: Option<GithubPullRequestObservation>,
    problem: Option<GithubPullRequestProblem>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    awaiting_check_pages: bool,
    #[serde(skip)]
    attempted_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    attempt_order: Option<i64>,
}

impl CachedWatch {
    fn present(self, key: GithubPullRequest, pinned_login: Option<&str>) -> GithubPullRequestWatch {
        GithubPullRequestWatch {
            key,
            fresh_until: self
                .observation
                .as_ref()
                .and_then(GithubPullRequestObservation::fresh_until),
            observation: self.observation,
            problem: self.problem,
            login: self.login.or_else(|| pinned_login.map(str::to_owned)),
            attempt_order: self.attempt_order.map(|order| order.to_string()),
        }
    }

    fn is_recent(&self, now: DateTime<Utc>) -> bool {
        self.problem.is_none()
            && self.observation.as_ref().is_some_and(|observed| {
                (TimeDelta::zero()..FOREGROUND_INTERVAL).contains(&(now - observed.last_checked_at))
            })
    }
}

/// The last commit of a pull request, as far as this computer has read it with any
/// account.
pub(crate) fn known_head(
    workspace: &rusqlite::Connection,
    key: &GithubPullRequest,
) -> Result<Option<String>, Error> {
    let Some(cache) = cache::open_existing(workspace)? else {
        return Ok(None);
    };
    let observation: Option<String> = cache
        .query_row(
            "SELECT observation FROM pull_request_observations
              WHERE repository = ?1 AND number = ?2 ORDER BY attempt_started DESC LIMIT 1",
            rusqlite::params![key.repository, key.number],
            |row| row.get(0),
        )
        .optional()?;
    Ok(observation
        .and_then(|json| serde_json::from_str::<GithubPullRequestObservation>(&json).ok())
        .and_then(|observed| observed.checks)
        .map(|checks| checks.head_sha))
}

pub(crate) struct TicketPullRequestScope {
    ticket_id: String,
    pin: Option<String>,
    pub(crate) keys: Vec<GithubPullRequest>,
}

impl Workspace {
    pub(crate) fn ticket_pull_request_scope(
        &self,
        ticket_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<TicketPullRequestScope, Error> {
        let mut statement = self.connection.prepare(
            "SELECT value FROM evidence WHERE ticket_id = ?1 AND kind = 'pull_request'
             ORDER BY created_at DESC, number DESC",
        )?;
        let mut rows = statement.query([ticket_id])?;
        let mut seen = HashSet::new();
        let mut keys = Vec::new();
        while keys.len() < limit {
            let Some(row) = rows.next()? else { break };
            let value: String = row.get(0)?;
            if let Some(key) = GithubPullRequest::from_url(&value)
                && seen.insert(key.clone())
                && seen.len() > offset
            {
                keys.push(key);
            }
        }
        Ok(TicketPullRequestScope {
            ticket_id: ticket_id.to_owned(),
            pin: self.pull_request_login(ticket_id)?,
            keys,
        })
    }

    pub(crate) fn cached_pull_requests(
        &self,
        scope: TicketPullRequestScope,
        github: &GithubSource,
        clock: &dyn Fn() -> DateTime<Utc>,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        let TicketPullRequestScope {
            ticket_id,
            pin,
            keys,
        } = scope;
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let (_, fingerprint) = match github.pull_request_credential(pin.as_deref()) {
            Ok(credential) => credential,
            Err(error) => {
                return Ok(with_problem(
                    keys,
                    pin.as_deref(),
                    account_problem(&error, pin.as_deref(), clock()),
                ));
            }
        };
        let account = cache::open_existing(&self.connection)?
            .map(|connection| {
                let workspace_id = embedded_attachments::workspace_id(&self.connection)?;
                Ok::<_, Error>(cache::Account::new(connection, workspace_id, fingerprint))
            })
            .transpose()?;
        let watches = match account {
            Some(account) => account.read(&keys, pin.as_deref(), clock())?,
            None => keys.iter().map(|_| CachedWatch::default()).collect(),
        };
        self.present_pull_request_watches(
            &ticket_id,
            pin.as_deref(),
            github,
            fingerprint,
            clock,
            keys.into_iter().zip(watches),
        )
    }

    fn present_pull_request_watches(
        &self,
        ticket_id: &str,
        pin: Option<&str>,
        github: &GithubSource,
        fingerprint: [u8; 32],
        clock: &dyn Fn() -> DateTime<Utc>,
        watches: impl IntoIterator<Item = (GithubPullRequest, CachedWatch)>,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        // The GitHub CLI can switch credentials and the ticket can move Projects
        // during either a cache read or a refresh. Check the pin after the local
        // credential lookup, which can take longer than the Workspace read.
        let still_selected = github.matches_pull_request_credential(pin, fingerprint);
        let current_pin = self.read(|_| self.pull_request_login(ticket_id))?;
        if !still_selected || current_pin.as_deref() != pin {
            return Ok(with_problem(
                watches.into_iter().map(|(key, _)| key),
                current_pin.as_deref(),
                GithubPullRequestProblem::LoginChanged,
            ));
        }
        // Project the in-memory deadline onto UTC after the credential checks,
        // sampling the monotonic and wall clocks together.
        let retry = github
            .pull_request_retry_until(Some(&fingerprint))
            .and_then(|until| {
                let remaining = until.checked_duration_since(Instant::now())?;
                clock().checked_add_signed(TimeDelta::from_std(remaining).ok()?)
            });
        Ok(watches
            .into_iter()
            .map(|(key, cached)| {
                let mut watch = cached.present(key, pin);
                if let Some(retry) = retry {
                    apply_rate_limit(&mut watch.problem, retry);
                }
                watch
            })
            .collect())
    }

    pub fn linked_pull_requests(
        &self,
        reference: &str,
        read: GithubPullRequestRead,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        self.linked_pull_requests_with_progress(reference, read, || {})
    }

    pub fn linked_pull_requests_with_progress(
        &self,
        reference: &str,
        read: GithubPullRequestRead,
        on_progress: impl Fn(),
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        GithubPullRequestRefresher::shared().read_ticket_with_progress(
            self,
            reference,
            read,
            &GithubSource::for_pull_requests(),
            &on_progress,
        )
    }

    /// Updates due observations on this device and reports whether a watch read could change.
    pub fn refresh_linked_pull_requests(&self, foreground: Option<&str>) -> Result<bool, Error> {
        self.refresh_linked_pull_requests_with_progress(foreground, || {})
    }

    pub fn refresh_linked_pull_requests_with_progress(
        &self,
        foreground: Option<&str>,
        on_progress: impl Fn(),
    ) -> Result<bool, Error> {
        GithubPullRequestRefresher::shared().tick_with_progress(
            self,
            foreground,
            &GithubSource::for_pull_requests(),
            &on_progress,
        )
    }

    #[cfg(any(test, feature = "test-schema"))]
    pub(crate) fn read_linked_pull_requests(
        &self,
        reference: &str,
        read: GithubPullRequestRead,
        github: &GithubSource,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        GithubPullRequestRefresher::new(Utc::now).read_ticket_with_progress(
            self,
            reference,
            read,
            github,
            &|| {},
        )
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

fn with_problem(
    keys: impl IntoIterator<Item = GithubPullRequest>,
    pin: Option<&str>,
    problem: GithubPullRequestProblem,
) -> Vec<GithubPullRequestWatch> {
    keys.into_iter()
        .map(|key| GithubPullRequestWatch {
            key,
            observation: None,
            fresh_until: None,
            problem: Some(problem.clone()),
            login: pin.map(str::to_owned),
            attempt_order: None,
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

fn apply_rate_limit(problem: &mut Option<GithubPullRequestProblem>, retry: DateTime<Utc>) {
    match problem {
        Some(GithubPullRequestProblem::RateLimited { retry_at }) => {
            *retry_at = (*retry_at).max(Some(retry));
        }
        Some(problem) if hides_observation(problem) => {}
        _ => {
            *problem = Some(GithubPullRequestProblem::RateLimited {
                retry_at: Some(retry),
            });
        }
    }
}

fn sign_in_problem(pin: Option<&str>) -> GithubPullRequestProblem {
    if pin.is_some() {
        GithubPullRequestProblem::ProjectLoginUnavailable
    } else {
        GithubPullRequestProblem::GithubSignIn
    }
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
        | SourceError::SignIn { .. } => sign_in_problem(pin),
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
        retry_at: retry_deadline(retry_after.unwrap_or(60), now),
    }
}

fn retry_deadline(seconds: u64, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    i64::try_from(seconds)
        .ok()
        .and_then(TimeDelta::try_seconds)
        .and_then(|delay| now.checked_add_signed(delay))
}
