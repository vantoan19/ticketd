use std::{
    cmp::Reverse,
    collections::HashSet,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::{
    GithubPullRequest, GithubPullRequestCheck, GithubPullRequestCheckSource,
    GithubPullRequestCheckState, GithubPullRequestCheckStatus, GithubPullRequestChecks,
    GithubPullRequestObservation, GithubPullRequestReview, GithubPullRequestReviewDecision,
    GithubPullRequestRevision, GithubPullRequestState,
};

use super::{
    Api, ConnectionInfo, DEFAULT_API_URL, GithubConnector, RequestError, SourceError,
    api::Operation, classify, response_json,
};

pub(crate) const HOST: &str = "github.com";

const MAX_CHECK_PAGES: usize = 10;
const READ_DEADLINE: Duration = Duration::from_secs(30);

const CHECK_FIELDS: &str = r#"
fragment CheckFields on StatusCheckRollupContextConnection {
  totalCount
  pageInfo { hasNextPage endCursor }
  nodes {
    __typename
    ... on CheckRun {
      id name status conclusion permalink startedAt
      checkSuite {
        app { id slug }
        createdAt updatedAt
        workflowRun { event runNumber runAttempt workflow { id } }
      }
    }
    ... on StatusContext { id context state targetUrl createdAt updatedAt }
  }
}"#;

const WATCH_QUERY: &str = r#"
query PullRequestWatch($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      title state isDraft mergedAt closedAt
      reviewDecision
      latestOpinionatedReviews(last: 20) { nodes { state submittedAt url author { login } } }
      headRefOid mergeable
      potentialMergeCommit { ...RevisionChecks }
      commits(last: 1) { nodes { commit { ...RevisionChecks } } }
    }
  }
}
fragment RevisionChecks on Commit {
  oid
  statusCheckRollup {
    id
    contexts(first: 50) { ...CheckFields }
  }
}"#;

const CHECK_PAGE_QUERY: &str = r#"
query PullRequestCheckPage($id: ID!, $cursor: String!) {
  node(id: $id) {
    ... on StatusCheckRollup {
      contexts(first: 50, after: $cursor) { ...CheckFields }
    }
  }
}"#;

#[cfg(feature = "test-schema")]
impl crate::Workspace {
    /// Let CLI integration tests populate the cache through an actual refresh.
    pub fn refresh_pull_requests_with_fixture(
        &self,
        reference: &str,
        credential: &str,
        reply: impl Fn(&str, Option<&[u8]>) -> (u16, Value) + Send + Sync + 'static,
    ) -> Result<Vec<crate::GithubPullRequestWatch>, crate::Error> {
        let credential = super::credentials::Secret::new(credential);
        let api = Api::new(
            move |_, _, _| Ok(credential.clone()),
            move |request: &super::transport::HttpRequest| {
                let (status, body) = reply(&request.url, request.body.as_deref());
                Ok(super::HttpResponse {
                    status,
                    body: body.to_string().into_bytes(),
                    ..Default::default()
                })
            },
        );
        self.read_linked_pull_requests(
            reference,
            crate::GithubPullRequestRead::Refresh,
            &GithubConnector::using_api(DEFAULT_API_URL.into(), api),
        )
    }
}

pub(crate) struct PullRequestRead {
    pub(crate) observation: GithubPullRequestObservation,
    pages: Option<CheckPages>,
    deadline: Instant,
}

struct CheckPages {
    rollup: CheckRollup,
    // The test merge can have a raw rollup containing only non-PR workflow
    // events. In that case GitHub's applicable checks are on the head.
    head_fallback: Option<CheckSelection>,
}

struct CheckSelection {
    revision: GithubPullRequestRevision,
    rollup: Option<CheckRollup>,
}

impl PullRequestRead {
    pub(crate) fn needs_check_pages(&self) -> bool {
        self.pages.is_some()
    }

    pub(crate) fn complete(
        mut self,
        github: &GithubConnector,
    ) -> Result<GithubPullRequestObservation, RequestError> {
        if let Some(pages) = self.pages
            && let Some(checks) = self.observation.checks.as_mut()
        {
            let mut items = github.complete_check_items(pages.rollup, self.deadline)?;
            if items.as_ref().is_some_and(Vec::is_empty)
                && checks.revision.as_ref().is_some_and(|revision| {
                    revision.source == GithubPullRequestCheckSource::TestMerge
                })
            {
                if let Some(head) = pages.head_fallback {
                    checks.revision = Some(head.revision);
                    items = match head.rollup {
                        Some(rollup) => github.complete_check_items(rollup, self.deadline)?,
                        None => Some(Vec::new()),
                    };
                } else {
                    checks.revision = None;
                    items = None;
                }
            }
            apply_check_items(checks, items);
        }
        Ok(self.observation)
    }
}

fn apply_check_items(
    checks: &mut GithubPullRequestChecks,
    items: Option<Vec<GithubPullRequestCheck>>,
) {
    match items {
        Some(items) => {
            checks.status = check_status(&items);
            checks.items = items;
        }
        None => checks.status = GithubPullRequestCheckStatus::Unavailable,
    }
}

impl GithubConnector {
    pub(crate) fn for_pull_requests() -> Self {
        // The linked URL selects the public API, regardless of GH_HOST.
        Self::using_api(DEFAULT_API_URL.into(), Api::system())
    }

    pub(crate) fn pull_request_credential(
        &self,
        login: Option<&str>,
    ) -> Result<(Self, [u8; 32]), SourceError> {
        let api = self
            .api
            .as_ref()
            .ok_or_else(|| SourceError::Protocol("the GitHub transport is unavailable".into()))?
            .for_account(login)
            .for_workflow(HOST)?;
        let fingerprint = api
            .credential_fingerprint()
            .ok_or_else(super::missing_credential)?;
        Ok((Self::using_api(self.api_url.clone(), api), fingerprint))
    }

    pub(crate) fn pull_request_shared_retry_until(&self) -> Option<Instant> {
        self.pull_request_retry_until(None)
    }

    pub(crate) fn pull_request_retry_until(
        &self,
        fingerprint: Option<&[u8; 32]>,
    ) -> Option<Instant> {
        let api = self.api.as_ref()?;
        api.retry_until(
            HOST,
            &format!("{}/user", self.api_url),
            Operation::Read,
            fingerprint,
        )
        .max(api.retry_until(HOST, &self.graphql_url(), Operation::GraphQl, fingerprint))
        .filter(|until| *until > Instant::now())
    }

    pub(crate) fn matches_pull_request_credential(
        &self,
        login: Option<&str>,
        fingerprint: [u8; 32],
    ) -> bool {
        self.pull_request_credential(login)
            .is_ok_and(|(_, current)| current == fingerprint)
    }

    pub(crate) fn with_pull_request_budget(
        mut self,
        budget: impl Fn(Instant) -> Result<(), SourceError> + Send + Sync + 'static,
    ) -> Self {
        self.api = self.api.map(|api| api.with_request_budget(budget));
        self
    }

    pub(crate) fn verify_pull_request_account(
        &self,
        login: Option<&str>,
    ) -> Result<ConnectionInfo, RequestError> {
        let config = super::super::github_integration::host_configuration(HOST, login);
        self.user_connection(&config)
    }

    pub(crate) fn read_pull_request(
        &self,
        key: &GithubPullRequest,
    ) -> Result<PullRequestRead, RequestError> {
        let (owner, name) = key.repository.split_once('/').ok_or_else(incomplete_pr)?;
        let deadline = Instant::now() + READ_DEADLINE;
        let response = self.pull_request_graphql(
            WATCH_QUERY,
            json!({ "owner": owner, "name": name, "number": key.number }),
            deadline,
        )?;
        let errors = graphql_errors(&response);
        let pr = match response.pointer("/data/repository/pullRequest") {
            Some(value) if !value.is_null() => value,
            _ if errors.iter().any(|error| error["type"] == "FORBIDDEN") => {
                return Err(SourceError::Forbidden(
                    "GitHub denied access to the pull request".into(),
                )
                .into());
            }
            Some(Value::Null) => return Err(pull_request_not_found().into()),
            _ if response.pointer("/data/repository") == Some(&Value::Null)
                || errors.iter().any(|error| error["type"] == "NOT_FOUND") =>
            {
                return Err(pull_request_not_found().into());
            }
            _ => return Err(incomplete_pr().into()),
        };
        let lifecycle = PullRequestResponse::deserialize(pr).map_err(|_| incomplete_pr())?;
        let (state, ended_at) = match lifecycle.state {
            PullRequestState::Open if lifecycle.is_draft => (GithubPullRequestState::Draft, None),
            PullRequestState::Open => (GithubPullRequestState::Open, None),
            PullRequestState::Merged => (GithubPullRequestState::Merged, lifecycle.merged_at),
            PullRequestState::Closed => (GithubPullRequestState::Closed, lifecycle.closed_at),
        };
        let active = lifecycle.state == PullRequestState::Open;
        let (checks, pages) = if active {
            revision_checks(pr, errors)
        } else {
            (None, None)
        };
        Ok(PullRequestRead {
            observation: GithubPullRequestObservation {
                title: lifecycle.title,
                state,
                ended_at,
                review: if active { review(pr) } else { None },
                checks,
                last_checked_at: Utc::now(),
            },
            pages,
            deadline,
        })
    }

    fn pull_request_graphql(
        &self,
        query: &str,
        variables: Value,
        deadline: Instant,
    ) -> Result<Value, RequestError> {
        let body = json!({ "query": format!("{query}{CHECK_FIELDS}"), "variables": variables })
            .to_string();
        let response = self.raw_request(
            Operation::GraphQl,
            &self.graphql_url(),
            Some(body.as_bytes()),
            Some(deadline),
        )?;
        Ok(response_json(&classify(response, "the pull request")?)?)
    }

    fn complete_check_items(
        &self,
        rollup: CheckRollup,
        deadline: Instant,
    ) -> Result<Option<Vec<GithubPullRequestCheck>>, RequestError> {
        let mut page = rollup.contexts;
        let total = page.total_count;
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for number in 1..=MAX_CHECK_PAGES {
            if page.total_count != total {
                return Ok(None);
            }
            for item in page.nodes {
                if !seen.insert(item.id().to_owned()) {
                    return Ok(None);
                }
                items.push(item);
            }
            if !page.page_info.has_next_page {
                return Ok((items.len() == total).then(|| current_checks(items)));
            }
            if number == MAX_CHECK_PAGES || items.len() >= total {
                return Ok(None);
            }
            let Some(cursor) = page.page_info.end_cursor else {
                return Ok(None);
            };
            let response = match self.pull_request_graphql(
                CHECK_PAGE_QUERY,
                json!({ "id": rollup.id, "cursor": cursor }),
                deadline,
            ) {
                Ok(response) => response,
                // Source failures and rate limits must reach the refresh coordinator so
                // it can preserve or revoke the last observation and back off.
                Err(
                    error @ (RequestError::SharedRateLimit(_)
                    | RequestError::CombinedRateLimit { .. }
                    | RequestError::LocalPrimaryRateLimit { .. }),
                ) => {
                    return Err(error);
                }
                Err(RequestError::Source(error)) if error.failure_code().interrupts_source() => {
                    return Err(error.into());
                }
                Err(_) => return Ok(None),
            };
            if !graphql_errors(&response).is_empty() {
                return Ok(None);
            }
            let Some(next) = response
                .pointer("/data/node/contexts")
                .and_then(|contexts| CheckPage::deserialize(contexts).ok())
            else {
                return Ok(None);
            };
            page = next;
        }
        Ok(None)
    }
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum PullRequestState {
    Open,
    Closed,
    Merged,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestResponse {
    title: String,
    state: PullRequestState,
    is_draft: bool,
    merged_at: Option<DateTime<Utc>>,
    closed_at: Option<DateTime<Utc>>,
}

fn incomplete_pr() -> SourceError {
    SourceError::Protocol("GitHub returned an incomplete pull request".into())
}

fn pull_request_not_found() -> SourceError {
    SourceError::NotFound("the pull request was not found, or the credential cannot see it".into())
}

fn graphql_errors(response: &Value) -> &[Value] {
    response["errors"].as_array().map_or(&[], Vec::as_slice)
}

fn check_field_failed(errors: &[Value], field: &str) -> bool {
    errors.iter().any(|error| {
        error
            .pointer("/path/2")
            .and_then(Value::as_str)
            .is_none_or(|name| name == field)
    })
}

fn git_sha(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|sha| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn github_link(value: &Value) -> Option<String> {
    let url = Url::parse(value.as_str()?).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some(HOST)
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

fn review(pr: &Value) -> Option<GithubPullRequestReview> {
    use GithubPullRequestReviewDecision::{Approved, ChangesRequested, Required};
    let name = pr["reviewDecision"].as_str()?;
    let decision = match name {
        "APPROVED" => Approved,
        "CHANGES_REQUESTED" => ChangesRequested,
        "REVIEW_REQUIRED" => Required,
        _ => return None,
    };
    let latest = pr
        .pointer("/latestOpinionatedReviews/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|review| review["state"] == name)
        .max_by_key(|review| DateTime::<Utc>::deserialize(&review["submittedAt"]).ok());
    Some(GithubPullRequestReview {
        decision,
        reviewer: latest
            .and_then(|review| review.pointer("/author/login")?.as_str())
            .map(str::to_owned),
        submitted_at: latest.and_then(|review| DateTime::deserialize(&review["submittedAt"]).ok()),
        url: latest.and_then(|review| github_link(&review["url"])),
    })
}

fn revision_checks(
    pr: &Value,
    errors: &[Value],
) -> (Option<GithubPullRequestChecks>, Option<CheckPages>) {
    let Some(head_sha) = git_sha(&pr["headRefOid"]) else {
        return (None, None);
    };
    let mut checks = GithubPullRequestChecks {
        head_sha: head_sha.to_owned(),
        revision: None,
        status: GithubPullRequestCheckStatus::Unavailable,
        items: Vec::new(),
    };
    let Some((CheckSelection { revision, rollup }, head_fallback)) =
        applicable_checks(pr, errors, head_sha)
    else {
        return (Some(checks), None);
    };
    // A potential merge commit can be absent while GitHub calculates it.
    // With no reported head checks yet, this is still pending.
    if rollup.is_none() && pr["potentialMergeCommit"].is_null() && pr["mergeable"] == "UNKNOWN" {
        checks.status = GithubPullRequestCheckStatus::Pending;
        return (Some(checks), None);
    }
    checks.revision = Some(revision);
    match rollup {
        Some(rollup) if rollup.contexts.page_info.has_next_page => {
            checks.status = GithubPullRequestCheckStatus::Pending;
            (
                Some(checks),
                Some(CheckPages {
                    rollup,
                    head_fallback,
                }),
            )
        }
        Some(rollup) => {
            let page = rollup.contexts;
            apply_check_items(
                &mut checks,
                page.is_complete().then(|| current_checks(page.nodes)),
            );
            (Some(checks), None)
        }
        None => {
            checks.status = GithubPullRequestCheckStatus::NoChecks;
            (Some(checks), None)
        }
    }
}

fn applicable_checks(
    pr: &Value,
    errors: &[Value],
    head_sha: &str,
) -> Option<(CheckSelection, Option<CheckSelection>)> {
    // GitHub uses its current test merge iff it has reported checks. Both
    // candidates are read within the PR snapshot, including for fork heads.
    let merge = pr.get("potentialMergeCommit")?;
    if check_field_failed(errors, "potentialMergeCommit") {
        return None;
    }
    if !merge.is_null()
        && let Some(rollup) = rollup(merge)?
    {
        let head_fallback = rollup
            .contexts
            .page_info
            .has_next_page
            .then(|| head_checks(pr, errors, head_sha))
            .flatten();
        return Some((
            CheckSelection {
                revision: GithubPullRequestRevision {
                    sha: git_sha(&merge["oid"])?.to_owned(),
                    source: GithubPullRequestCheckSource::TestMerge,
                },
                rollup: Some(rollup),
            },
            head_fallback,
        ));
    }
    Some((head_checks(pr, errors, head_sha)?, None))
}

fn head_checks(pr: &Value, errors: &[Value], head_sha: &str) -> Option<CheckSelection> {
    if check_field_failed(errors, "commits") {
        return None;
    }
    let head = pr.pointer("/commits/nodes/0/commit")?;
    if git_sha(&head["oid"])? != head_sha {
        return None;
    }
    Some(CheckSelection {
        revision: GithubPullRequestRevision {
            sha: head_sha.to_owned(),
            source: GithubPullRequestCheckSource::Head,
        },
        rollup: rollup(head)?,
    })
}

fn rollup(commit: &Value) -> Option<Option<CheckRollup>> {
    match commit.get("statusCheckRollup")? {
        Value::Null => Some(None),
        value => {
            let rollup = CheckRollup::deserialize(value).ok()?;
            let page = &rollup.contexts;
            if page.total_count == 0 {
                (page.nodes.is_empty() && !page.page_info.has_next_page).then_some(None)
            } else if page.is_complete() && page.nodes.iter().all(|check| !check.eligible()) {
                Some(None)
            } else {
                Some(Some(rollup))
            }
        }
    }
}

#[derive(Deserialize)]
struct CheckRollup {
    id: String,
    contexts: CheckPage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckPage {
    total_count: usize,
    nodes: Vec<CheckContext>,
    page_info: PageInfo,
}

impl CheckPage {
    fn is_complete(&self) -> bool {
        let mut ids = HashSet::new();
        !self.page_info.has_next_page
            && self.nodes.len() == self.total_count
            && self.nodes.iter().all(|item| ids.insert(item.id()))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename", rename_all_fields = "camelCase")]
enum CheckContext {
    CheckRun {
        id: String,
        name: String,
        status: String,
        conclusion: Option<String>,
        permalink: Option<Value>,
        started_at: Option<DateTime<Utc>>,
        check_suite: Option<CheckSuite>,
    },
    StatusContext {
        id: String,
        context: String,
        state: String,
        target_url: Option<Value>,
        created_at: Option<DateTime<Utc>>,
        updated_at: Option<DateTime<Utc>>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckSuite {
    app: Option<CheckApp>,
    created_at: Option<DateTime<Utc>>,
    updated_at: Option<DateTime<Utc>>,
    workflow_run: Option<WorkflowRun>,
}

#[derive(Deserialize)]
struct CheckApp {
    id: String,
    slug: Option<String>,
}

#[derive(Deserialize)]
struct ProviderNode {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkflowRun {
    event: Option<String>,
    run_number: u32,
    run_attempt: u32,
    workflow: ProviderNode,
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum CheckIdentity<'a> {
    Workflow {
        app: &'a str,
        workflow: &'a str,
        execution: u32,
        event: Option<&'a str>,
        name: &'a str,
    },
    StatusContext(&'a str),
}

impl CheckContext {
    fn id(&self) -> &str {
        match self {
            Self::CheckRun { id, .. } | Self::StatusContext { id, .. } => id,
        }
    }

    fn identity(&self) -> Option<CheckIdentity<'_>> {
        match self {
            Self::CheckRun {
                name, check_suite, ..
            } => {
                let suite = check_suite.as_ref()?;
                let app = &suite.app.as_ref()?.id;
                // Integrators can reuse an external reference across separate
                // checks, even when the checks have the same name.
                let run = suite.workflow_run.as_ref()?;
                Some(CheckIdentity::Workflow {
                    app,
                    workflow: &run.workflow.id,
                    execution: run.run_number,
                    event: run.event.as_deref(),
                    name,
                })
            }
            Self::StatusContext { context, .. } => Some(CheckIdentity::StatusContext(context)),
        }
    }

    fn eligible(&self) -> bool {
        let Self::CheckRun {
            check_suite: Some(suite),
            ..
        } = self
        else {
            return true;
        };
        if suite.app.as_ref().and_then(|app| app.slug.as_deref()) != Some("github-actions") {
            return true;
        }
        // GitHub omits these Actions workflow events from pull request outcomes.
        // Keep unfamiliar events and checks from other apps when their scope is unclear.
        !matches!(
            suite
                .workflow_run
                .as_ref()
                .and_then(|run| run.event.as_deref()),
            Some(
                "branch_protection_rule"
                    | "check_run"
                    | "check_suite"
                    | "create"
                    | "delete"
                    | "discussion"
                    | "discussion_comment"
                    | "fork"
                    | "gollum"
                    | "issue_comment"
                    | "issues"
                    | "label"
                    | "milestone"
                    | "page_build"
                    | "project"
                    | "project_card"
                    | "project_column"
                    | "public"
                    | "pull_request_review_comment"
                    | "registry_package"
                    | "release"
                    | "repository_dispatch"
                    | "schedule"
                    | "status"
                    | "watch"
                    | "workflow_call"
                    | "workflow_dispatch"
                    | "workflow_run"
            )
        )
    }

    fn attempt_order(&self) -> (u32, u32, Option<DateTime<Utc>>) {
        match self {
            Self::CheckRun {
                started_at,
                check_suite,
                ..
            } => {
                let suite = check_suite.as_ref();
                let workflow = suite.and_then(|suite| suite.workflow_run.as_ref());
                (
                    workflow.map_or(0, |run| run.run_number),
                    workflow.map_or(0, |run| run.run_attempt),
                    started_at
                        .or_else(|| suite.and_then(|suite| suite.updated_at.or(suite.created_at))),
                )
            }
            Self::StatusContext {
                created_at,
                updated_at,
                ..
            } => (0, 0, updated_at.or(*created_at)),
        }
    }

    fn into_check(self) -> GithubPullRequestCheck {
        use GithubPullRequestCheckState::*;
        let (id, name, state, url) = match self {
            Self::CheckRun {
                id,
                name,
                status,
                conclusion,
                permalink,
                ..
            } => {
                let state = match status.as_str() {
                    "COMPLETED" => match conclusion.as_deref() {
                        Some("SUCCESS") => Passed,
                        Some("FAILURE") => Failed,
                        Some("NEUTRAL") => Neutral,
                        Some("SKIPPED") => Skipped,
                        Some("CANCELLED") => Cancelled,
                        Some("TIMED_OUT") => TimedOut,
                        Some("ACTION_REQUIRED") => ActionRequired,
                        Some("STALE") => Stale,
                        Some("STARTUP_FAILURE") => StartupFailure,
                        _ => Unknown,
                    },
                    "IN_PROGRESS" => Running,
                    "QUEUED" => Queued,
                    "WAITING" => Waiting,
                    "PENDING" | "REQUESTED" => Pending,
                    _ => Unknown,
                };
                (id, name, state, permalink)
            }
            Self::StatusContext {
                id,
                context,
                state,
                target_url,
                ..
            } => {
                let state = match state.as_str() {
                    "SUCCESS" => Passed,
                    "FAILURE" => Failed,
                    "ERROR" => Error,
                    "EXPECTED" | "PENDING" => Pending,
                    _ => Unknown,
                };
                (id, context, state, target_url)
            }
        };
        GithubPullRequestCheck {
            id,
            name,
            state,
            url: url.as_ref().and_then(github_link),
        }
    }
}

fn current_checks(mut items: Vec<CheckContext>) -> Vec<GithubPullRequestCheck> {
    items.retain(CheckContext::eligible);
    items.sort_by_key(|item| Reverse(item.attempt_order()));
    let mut attempts = HashSet::new();
    let mut ambiguous = HashSet::new();
    for item in &items {
        if let Some(key @ CheckIdentity::Workflow { .. }) = item.identity()
            && !attempts.insert((key.clone(), item.attempt_order().1))
        {
            ambiguous.insert(key);
        }
    }

    // The execution and attempt identify a workflow rerun. A name shared by
    // multiple jobs in an attempt cannot identify which job an older check ran.
    let mut seen = HashSet::new();
    let retained = items
        .iter()
        .map(|item| {
            let Some(key) = item.identity() else {
                return true;
            };
            if ambiguous.contains(&key) {
                return true;
            }
            seen.insert(key)
        })
        .collect::<Vec<_>>();
    items
        .into_iter()
        .zip(retained)
        .filter(|(_, keep)| *keep)
        .map(|(item, _)| item.into_check())
        .collect()
}

fn check_status(items: &[GithubPullRequestCheck]) -> GithubPullRequestCheckStatus {
    use GithubPullRequestCheckStatus as Status;
    let priority = |status: &Status| match status {
        Status::Failed => 0,
        Status::Running => 1,
        Status::Pending => 2,
        Status::Unavailable => 3,
        Status::Passed => 4,
        Status::NoChecks => 5,
    };
    items
        .iter()
        .map(|check| check.state.status())
        .min_by_key(priority)
        .unwrap_or(Status::NoChecks)
}
