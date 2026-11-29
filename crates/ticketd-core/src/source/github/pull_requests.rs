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
    Api, ConnectionInfo, Connector, DEFAULT_API_URL, GithubConnector, SourceError, api::Operation,
    classify, response_json,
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
        app { id }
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

    pub(crate) fn verify_pull_request_account(
        &self,
        login: Option<&str>,
    ) -> Result<ConnectionInfo, SourceError> {
        let config = super::super::github_integration::host_configuration(HOST, login);
        Ok(self.check_connection(&config)?.connection)
    }

    pub(crate) fn read_pull_request(
        &self,
        key: &GithubPullRequest,
    ) -> Result<GithubPullRequestObservation, SourceError> {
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
                ));
            }
            Some(Value::Null) => return Err(pull_request_not_found()),
            _ if response.pointer("/data/repository") == Some(&Value::Null)
                || errors.iter().any(|error| error["type"] == "NOT_FOUND") =>
            {
                return Err(pull_request_not_found());
            }
            _ => return Err(incomplete_pr()),
        };
        let lifecycle = PullRequestResponse::deserialize(pr).map_err(|_| incomplete_pr())?;
        let (state, ended_at) = match lifecycle.state {
            PullRequestState::Open if lifecycle.is_draft => (GithubPullRequestState::Draft, None),
            PullRequestState::Open => (GithubPullRequestState::Open, None),
            PullRequestState::Merged => (GithubPullRequestState::Merged, lifecycle.merged_at),
            PullRequestState::Closed => (GithubPullRequestState::Closed, lifecycle.closed_at),
        };
        let active = lifecycle.state == PullRequestState::Open;
        Ok(GithubPullRequestObservation {
            title: lifecycle.title,
            state,
            ended_at,
            review: if active { review(pr) } else { None },
            checks: if active {
                self.revision_checks(pr, errors, deadline)?
            } else {
                None
            },
            last_checked_at: Utc::now(),
        })
    }

    fn pull_request_graphql(
        &self,
        query: &str,
        variables: Value,
        deadline: Instant,
    ) -> Result<Value, SourceError> {
        let body = json!({ "query": format!("{query}{CHECK_FIELDS}"), "variables": variables })
            .to_string();
        let response = self.raw_request(
            Operation::GraphQl,
            &self.graphql_url(),
            Some(body.as_bytes()),
            Some(deadline),
        )?;
        response_json(&classify(response, "the pull request")?)
    }

    fn revision_checks(
        &self,
        pr: &Value,
        errors: &[Value],
        deadline: Instant,
    ) -> Result<Option<GithubPullRequestChecks>, SourceError> {
        let Some(head_sha) = git_sha(&pr["headRefOid"]) else {
            return Ok(None);
        };
        let mut checks = GithubPullRequestChecks {
            head_sha: head_sha.to_owned(),
            revision: None,
            status: GithubPullRequestCheckStatus::Unavailable,
            items: Vec::new(),
        };
        let Some((revision, rollup)) = applicable_checks(pr, errors, head_sha) else {
            return Ok(Some(checks));
        };
        // A potential merge commit can be absent while GitHub calculates it.
        // With no reported head checks yet, this is still pending.
        if rollup.is_none() && pr["potentialMergeCommit"].is_null() && pr["mergeable"] == "UNKNOWN"
        {
            checks.status = GithubPullRequestCheckStatus::Pending;
            return Ok(Some(checks));
        }
        checks.revision = Some(revision);
        if let Some(items) = self.complete_check_items(rollup, deadline)? {
            checks.status = check_status(&items);
            checks.items = items;
        }
        Ok(Some(checks))
    }

    fn complete_check_items(
        &self,
        rollup: Option<CheckRollup>,
        deadline: Instant,
    ) -> Result<Option<Vec<GithubPullRequestCheck>>, SourceError> {
        let Some(rollup) = rollup else {
            return Ok(Some(Vec::new()));
        };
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
                // Provider-wide failures must reach the refresh coordinator so
                // it can preserve or revoke the last observation and back off.
                Err(error) if error.failure_code().interrupts_source() => return Err(error),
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

fn applicable_checks(
    pr: &Value,
    errors: &[Value],
    head_sha: &str,
) -> Option<(GithubPullRequestRevision, Option<CheckRollup>)> {
    // GitHub uses its current test merge iff it has reported checks. Both
    // candidates are read within the PR snapshot, including for fork heads.
    let merge = pr.get("potentialMergeCommit")?;
    if check_field_failed(errors, "potentialMergeCommit") {
        return None;
    }
    if !merge.is_null()
        && let Some(rollup) = rollup(merge)?
    {
        return Some((
            GithubPullRequestRevision {
                sha: git_sha(&merge["oid"])?.to_owned(),
                source: GithubPullRequestCheckSource::TestMerge,
            },
            Some(rollup),
        ));
    }
    if check_field_failed(errors, "commits") {
        return None;
    }
    let head = pr.pointer("/commits/nodes/0/commit")?;
    if git_sha(&head["oid"])? != head_sha {
        return None;
    }
    Some((
        GithubPullRequestRevision {
            sha: head_sha.to_owned(),
            source: GithubPullRequestCheckSource::Head,
        },
        rollup(head)?,
    ))
}

fn rollup(commit: &Value) -> Option<Option<CheckRollup>> {
    match commit.get("statusCheckRollup")? {
        Value::Null => Some(None),
        value => {
            let rollup = CheckRollup::deserialize(value).ok()?;
            if rollup.contexts.total_count > 0 {
                Some(Some(rollup))
            } else {
                (rollup.contexts.nodes.is_empty() && !rollup.contexts.page_info.has_next_page)
                    .then_some(None)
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
    app: Option<ProviderNode>,
    created_at: Option<DateTime<Utc>>,
    updated_at: Option<DateTime<Utc>>,
    workflow_run: Option<WorkflowRun>,
}

#[derive(Deserialize)]
struct ProviderNode {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkflowRun {
    event: String,
    run_number: u32,
    run_attempt: u32,
    workflow: ProviderNode,
}

#[derive(Eq, Hash, PartialEq)]
enum CheckIdentity {
    App {
        app: String,
        workflow: Option<(String, String)>,
        name: String,
    },
    StatusContext(String),
}

impl CheckContext {
    fn id(&self) -> &str {
        match self {
            Self::CheckRun { id, .. } | Self::StatusContext { id, .. } => id,
        }
    }

    fn identity(&self) -> Option<CheckIdentity> {
        match self {
            Self::CheckRun {
                name, check_suite, ..
            } => {
                let suite = check_suite.as_ref()?;
                Some(CheckIdentity::App {
                    app: suite.app.as_ref()?.id.clone(),
                    workflow: suite
                        .workflow_run
                        .as_ref()
                        .map(|run| (run.workflow.id.clone(), run.event.clone())),
                    name: name.clone(),
                })
            }
            Self::StatusContext { context, .. } => {
                Some(CheckIdentity::StatusContext(context.clone()))
            }
        }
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
    // The rollup can contain both older and current attempts for a check.
    // Scope the name to its app, workflow and event so related runs replace
    // one another while equally named checks from other jobs survive.
    items.sort_by_key(|item| Reverse(item.attempt_order()));
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|item| item.identity().is_none_or(|key| seen.insert(key)))
        .map(CheckContext::into_check)
        .collect()
}

fn check_status(items: &[GithubPullRequestCheck]) -> GithubPullRequestCheckStatus {
    use GithubPullRequestCheckState::*;
    use GithubPullRequestCheckStatus as Status;
    let priority = |check: &GithubPullRequestCheck| match check.state {
        Failed | Cancelled | TimedOut | ActionRequired | Stale | StartupFailure | Error => {
            (0, Status::Failed)
        }
        Running => (1, Status::Running),
        Pending | Queued | Waiting => (2, Status::Pending),
        Unknown => (3, Status::Unavailable),
        Passed | Neutral | Skipped => (4, Status::Passed),
    };
    items
        .iter()
        .map(priority)
        .min_by_key(|(priority, _)| *priority)
        .map_or(Status::NoChecks, |(_, status)| status)
}
