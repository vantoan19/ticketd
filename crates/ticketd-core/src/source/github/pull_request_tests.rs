use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};

use super::{
    DEFAULT_API_URL, GithubConnector, HttpRequest, HttpResponse,
    api::Api,
    credentials::Secret,
    transport::{HttpTransport, TransportError},
};
use crate::{
    EvidenceInput, EvidenceKind, GithubPullRequestCheckSource, GithubPullRequestCheckStatus,
    GithubPullRequestRead, GithubPullRequestState, SyncKind, Ticket, Workspace,
    pull_requests::GithubPullRequestRefresher,
};

fn refresher_with_elapsed_clock(
    started: DateTime<Utc>,
    elapsed: &Arc<AtomicUsize>,
) -> GithubPullRequestRefresher {
    let now = Arc::clone(elapsed);
    let budget_elapsed = Arc::clone(elapsed);
    let budget_started = Instant::now();
    GithubPullRequestRefresher::new(move || {
        started + TimeDelta::seconds(now.load(Ordering::Relaxed) as i64)
    })
    .with_budget_clock(move || {
        budget_started + Duration::from_secs(budget_elapsed.load(Ordering::Relaxed) as u64)
    })
}

#[test]
fn watch_uses_reported_merge_commit_checks_and_keeps_review_independent() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);

    let connector = github("fixture", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        assert_eq!(request.url, "https://api.github.com/graphql");
        let body: serde_json::Value =
            serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        assert_eq!(
            body["variables"],
            json!({"owner": "upstream", "name": "repo", "number": 5})
        );
        Ok(pull_request_response(json!({
            "oid": MERGE_SHA,
            "statusCheckRollup": rollup(&[json!({
                "__typename": "CheckRun", "id": "merge-failure", "name": "Merge build",
                "status": "COMPLETED", "conclusion": "FAILURE",
                "permalink": "https://github.com/upstream/repo/runs/91"
            })])
        })))
    });
    let watches = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &connector,
        )
        .unwrap();
    let snapshot = serde_json::to_value(watches[0].observation.as_ref().unwrap()).unwrap();
    assert_eq!(snapshot["review"]["decision"], "approved");
    assert_eq!(snapshot["review"]["reviewer"], "maintainer");
    assert_eq!(snapshot["checks"]["status"], "failed");
    assert_eq!(
        snapshot["checks"]["revision"],
        json!({"sha": MERGE_SHA, "source": "test_merge"})
    );
    assert_eq!(snapshot["checks"]["items"][0]["name"], "Merge build");
}

const HEAD_SHA: &str = "a111111111111111111111111111111111111111";
const MERGE_SHA: &str = "b222222222222222222222222222222222222222";
const NEXT_SHA: &str = "c333333333333333333333333333333333333333";

#[test]
fn http_github_evidence_is_watched_with_its_https_equivalent() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let http = "http://github.com:80/upstream/repo/pull/5/files?diff=split#diff-a";
    for value in [
        http,
        "http://git.example.com/upstream/repo/pull/5",
        "http://github.com:8080/upstream/repo/pull/5",
        "http://user:password@github.com/upstream/repo/pull/5",
        "http://github.com/upstream/repo/issues/5",
    ] {
        workspace
            .record_evidence(
                &ticket.reference,
                EvidenceInput {
                    kind: EvidenceKind::PullRequest,
                    name: "Saved link".into(),
                    value: value.into(),
                    editing_agent: None,
                },
                true,
            )
            .unwrap();
    }

    let page = workspace
        .evidence_view_page(&ticket.reference, 10, 0)
        .unwrap();
    assert_eq!(page.ordinary_total, 4);
    assert_eq!(page.pull_requests.len(), 1);
    let link = &page.pull_requests[0];
    assert_eq!(link.evidence.len(), 2);
    assert!(link.evidence.iter().any(|item| item.value == http));
    let connector = github("fixture", |request: &HttpRequest| {
        if request.url == "https://api.github.com/user" {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        assert_eq!(request.url, "https://api.github.com/graphql");
        let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        assert_eq!(
            body["variables"],
            json!({"owner": "upstream", "name": "repo", "number": 5})
        );
        Ok(pull_request_response(Value::Null))
    });
    let watches = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &connector,
        )
        .unwrap();
    assert_eq!(watches.len(), 1);
    assert_eq!(watches[0].key, link.key);
    assert!(watches[0].observation.is_some());
}

fn linked_ticket(workspace: &mut Workspace) -> Ticket {
    let ticket = workspace.create_ticket("Work").unwrap();
    workspace
        .add_evidence(
            &ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Fork PR".into(),
                value: "https://github.com/Upstream/Repo/pull/5".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    ticket
}

fn json_response(body: serde_json::Value) -> HttpResponse {
    HttpResponse {
        status: 200,
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    }
}

fn rollup(checks: &[serde_json::Value]) -> serde_json::Value {
    json!({"id": "rollup", "contexts": {
        "totalCount": checks.len(), "nodes": checks,
        "pageInfo": {"hasNextPage": false, "endCursor": null}
    }})
}

fn pull_request_response(merge: serde_json::Value) -> HttpResponse {
    json_response(pull_request_body(merge))
}

fn pull_request_body(merge: Value) -> Value {
    json!({"data": {"repository": {"pullRequest": {
        "title": "Provider-only private title", "state": "OPEN", "isDraft": true,
        "mergedAt": null, "closedAt": null, "mergeable": "MERGEABLE",
        "reviewDecision": "APPROVED", "latestOpinionatedReviews": {"nodes": [{
            "state": "APPROVED", "submittedAt": "2026-11-29T09:00:00Z",
            "url": "https://github.com/upstream/repo/pull/5#pullrequestreview-31",
            "author": {"login": "maintainer"}
        }]},
        "headRefOid": HEAD_SHA,
        "commits": {"nodes": [{"commit": {
            "oid": HEAD_SHA,
            "statusCheckRollup": rollup(&[json!({
                "__typename": "StatusContext", "id": "head-success", "context": "Head build",
                "state": "SUCCESS", "targetUrl": null
            })])
        }}]},
        "potentialMergeCommit": merge
    }}}})
}

#[test]
fn watch_replaces_merge_checks_and_reruns_and_requires_a_complete_empty_read() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let reads = AtomicUsize::new(0);
    let connector = github("fixture", move |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let mut response = pull_request_body(json!({"oid": MERGE_SHA, "statusCheckRollup": null}));
        let pr = response
            .pointer_mut("/data/repository/pullRequest")
            .unwrap();
        let read = reads.fetch_add(1, Ordering::Relaxed);
        if read < 3 {
            let sha = if read == 0 { MERGE_SHA } else { NEXT_SHA };
            let run = match read {
                0 => json!({"status": "COMPLETED", "conclusion": "FAILURE"}),
                1 => json!({"status": "QUEUED", "conclusion": null}),
                _ => json!({"status": "COMPLETED", "conclusion": "SUCCESS"}),
            };
            pr["potentialMergeCommit"] = json!({
                "oid": sha,
                "statusCheckRollup": rollup(&[json!({
                    "__typename": "CheckRun", "id": format!("run-{sha}"), "name": "Build",
                    "status": run["status"], "conclusion": run["conclusion"],
                    "permalink": null,
                })])
            });
        } else {
            let head = pr.pointer_mut("/commits/nodes/0/commit").unwrap();
            head["statusCheckRollup"] = Value::Null;
            if read == 4 {
                response["errors"] = json!([{
                    "type": "FORBIDDEN",
                    "path": ["repository", "pullRequest", "commits", "nodes", 0, "commit", "statusCheckRollup"]
                }]);
            }
        }
        Ok(json_response(response))
    });
    use GithubPullRequestCheckSource::{Head, TestMerge};
    use GithubPullRequestCheckStatus::*;
    for (status, revision) in [
        (Failed, Some((MERGE_SHA, TestMerge))),
        (Pending, Some((NEXT_SHA, TestMerge))),
        (Passed, Some((NEXT_SHA, TestMerge))),
        (NoChecks, Some((HEAD_SHA, Head))),
        (Unavailable, None),
    ] {
        let watches = workspace
            .read_linked_pull_requests(
                &ticket.reference,
                GithubPullRequestRead::Refresh,
                &connector,
            )
            .unwrap();
        let observation = watches[0].observation.as_ref().unwrap();
        let checks = observation.checks.as_ref().unwrap();
        assert_eq!(checks.status, status);
        assert_eq!(
            checks
                .revision
                .as_ref()
                .map(|rev| (rev.sha.as_str(), rev.source)),
            revision
        );
        assert_eq!(
            checks.items.len(),
            usize::from(matches!(status, Failed | Pending | Passed))
        );
        assert_eq!(
            observation.review.as_ref().unwrap().reviewer.as_deref(),
            Some("maintainer")
        );
    }
}

#[test]
fn watch_reads_later_checks_from_the_selected_commit_rollup() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let connector = github("fixture", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        if body["variables"].get("cursor").is_some() {
            assert_eq!(
                body["variables"],
                json!({"id": "rollup", "cursor": "first-page"})
            );
            let mut second = rollup(&[json!({
                "__typename": "StatusContext", "id": "late-test", "context": "Runner tests",
                "state": "FAILURE", "targetUrl": null
            })]);
            second["contexts"]["totalCount"] = json!(2);
            return Ok(json_response(json!({"data": {"node": second}})));
        }
        let mut first = rollup(&[json!({
            "__typename": "StatusContext", "id": "early-test", "context": "Runner lint",
            "state": "SUCCESS", "targetUrl": null
        })]);
        first["contexts"]["totalCount"] = json!(2);
        first["contexts"]["pageInfo"] = json!({"hasNextPage": true, "endCursor": "first-page"});
        Ok(pull_request_response(json!({
            "oid": MERGE_SHA, "statusCheckRollup": first
        })))
    });

    let watches = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &connector,
        )
        .unwrap();
    let checks = watches[0]
        .observation
        .as_ref()
        .unwrap()
        .checks
        .as_ref()
        .unwrap();
    assert_eq!(checks.status, GithubPullRequestCheckStatus::Failed);
    assert_eq!(
        checks
            .items
            .iter()
            .map(|check| check.name.as_str())
            .collect::<Vec<_>>(),
        ["Runner lint", "Runner tests"]
    );
}

#[test]
fn actions_checks_excluded_from_pull_requests_do_not_select_the_merge_revision() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    for paginated in [false, true] {
        let provider = github("excluded-merge-jobs", move |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                return Ok(json_response(json!({"login": "reader", "id": 41})));
            }
            let query: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
            let later_page = query["variables"]["cursor"] == "next";
            let mut page = rollup(&[json!({
                "__typename": "CheckRun",
                "id": if later_page { "manual-2" } else { "manual-1" },
                "name": "Manual",
                "status": "COMPLETED",
                "conclusion": "FAILURE",
                "checkSuite": {
                    "app": {"id": "actions", "slug": "github-actions"},
                    "workflowRun": {
                        "event": "workflow_dispatch",
                        "workflow": {"id": "manual"},
                        "runNumber": 1,
                        "runAttempt": 1
                    }
                }
            })]);
            if paginated {
                page["contexts"]["totalCount"] = json!(2);
                if !later_page {
                    page["contexts"]["pageInfo"] =
                        json!({"hasNextPage": true, "endCursor": "next"});
                }
            }
            if later_page {
                return Ok(json_response(json!({"data": {"node": page}})));
            }
            Ok(pull_request_response(
                json!({"oid": MERGE_SHA, "statusCheckRollup": page}),
            ))
        });
        let watch = workspace
            .read_linked_pull_requests(&ticket.reference, GithubPullRequestRead::Refresh, &provider)
            .unwrap()
            .remove(0);
        let checks = watch.observation.unwrap().checks.unwrap();
        let revision = checks.revision.unwrap();
        assert_eq!(revision.source, GithubPullRequestCheckSource::Head);
        assert_eq!(revision.sha, HEAD_SHA);
        assert_eq!(checks.status, GithubPullRequestCheckStatus::Passed);
    }
}

#[test]
fn a_rerun_supersedes_its_old_failure_without_hiding_same_named_checks() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let connector = github("fixture", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let run = |id, workflow, event, attempt, started, status, conclusion| {
            json!({
                "__typename": "CheckRun", "id": id, "name": "Build",
                "status": status, "conclusion": conclusion, "permalink": null,
                "startedAt": started,
                "checkSuite": {
                    "app": {"id": "actions", "slug": "github-actions"}, "createdAt": "2026-11-29T09:00:00Z",
                    "updatedAt": "2026-11-29T10:00:00Z",
                    "workflowRun": {
                        "event": event, "workflow": {"id": workflow},
                        "runNumber": 14, "runAttempt": attempt
                    }
                }
            })
        };
        let mut next_execution = run(
            "next-execution",
            "ci",
            "pull_request",
            1,
            None,
            "QUEUED",
            None,
        );
        next_execution["checkSuite"]["workflowRun"]["runNumber"] = json!(15);
        let mut third_party = run(
            "third-party",
            "ci",
            "workflow_dispatch",
            1,
            None,
            "QUEUED",
            None,
        );
        third_party["checkSuite"]["app"] = json!({"id": "external-app", "slug": "external"});
        Ok(pull_request_response(json!({
            "oid": MERGE_SHA,
            "statusCheckRollup": rollup(&[
                run("old-attempt", "ci", "pull_request", 1, Some("2026-11-29T09:05:00Z"), "COMPLETED", Some("FAILURE")),
                run("new-attempt", "ci", "pull_request", 2, None, "QUEUED", None),
                run("other-workflow", "release", "pull_request", 1, Some("2026-11-29T09:10:00Z"), "COMPLETED", Some("SUCCESS")),
                run("other-event", "ci", "push", 1, Some("2026-11-29T09:15:00Z"), "COMPLETED", Some("SUCCESS")),
                run("parallel-failure", "parallel", "pull_request", 1, None, "COMPLETED", Some("FAILURE")),
                run("parallel-success", "parallel", "pull_request", 1, Some("2026-11-29T09:15:00Z"), "COMPLETED", Some("SUCCESS")),
                run("manual-failure", "manual", "workflow_dispatch", 1, None, "COMPLETED", Some("FAILURE")),
                next_execution,
                third_party,
            ])
        })))
    });
    let watches = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &connector,
        )
        .unwrap();
    let checks = watches[0]
        .observation
        .as_ref()
        .unwrap()
        .checks
        .as_ref()
        .unwrap();
    assert_eq!(checks.status, GithubPullRequestCheckStatus::Failed);
    let mut visible = checks
        .items
        .iter()
        .map(|check| check.id.as_str())
        .collect::<Vec<_>>();
    visible.sort_unstable();
    assert_eq!(
        visible,
        [
            "new-attempt",
            "next-execution",
            "other-event",
            "other-workflow",
            "parallel-failure",
            "parallel-success",
            "third-party"
        ]
    );
}

#[test]
fn an_external_build_reference_does_not_supersede_distinct_checks() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let connector = github("fixture", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let run = |id, name, started, conclusion| {
            json!({
                "__typename": "CheckRun", "id": id, "name": name, "externalId": "build-123",
                "status": "COMPLETED", "conclusion": conclusion, "permalink": null,
                "startedAt": started, "checkSuite": {"app": {"id": "ci-app"}}
            })
        };
        Ok(pull_request_response(json!({
            "oid": MERGE_SHA,
            "statusCheckRollup": rollup(&[
                run("test", "Test", "2026-11-29T09:05:00Z", "FAILURE"),
                run("lint-linux", "Lint", "2026-11-29T09:10:00Z", "SUCCESS"),
                run("lint-macos", "Lint", "2026-11-29T09:15:00Z", "SUCCESS"),
            ])
        })))
    });
    let watches = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &connector,
        )
        .unwrap();
    let checks = watches[0]
        .observation
        .as_ref()
        .unwrap()
        .checks
        .as_ref()
        .unwrap();
    assert_eq!(checks.status, GithubPullRequestCheckStatus::Failed);
    let mut visible = checks
        .items
        .iter()
        .map(|check| check.id.as_str())
        .collect::<Vec<_>>();
    visible.sort_unstable();
    assert_eq!(visible, ["lint-linux", "lint-macos", "test"]);
}

#[test]
fn a_delayed_read_cannot_replace_the_newer_head_or_its_cached_check_results() {
    use chrono::{TimeDelta, Utc};

    use crate::pull_requests::GithubPullRequestRefresher;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let (in_flight, started) = mpsc::channel();
    let (release, respond) = mpsc::channel();
    let respond = Mutex::new(respond);
    let old = github("fixture", move |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        in_flight.send(()).unwrap();
        respond
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        Ok(pull_request_response(Value::Null))
    });
    let new = github("fixture", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let mut response = pull_request_body(Value::Null);
        let pr = response
            .pointer_mut("/data/repository/pullRequest")
            .unwrap();
        pr["headRefOid"] = json!(NEXT_SHA);
        pr["commits"]["nodes"][0]["commit"] = json!({"oid": NEXT_SHA, "statusCheckRollup": rollup(&[
            json!({"__typename": "StatusContext", "id": "new-run", "context": "Next build",
                "state": "PENDING", "targetUrl": null})
        ])});
        Ok(json_response(response))
    });
    let earlier_attempt_at = Utc::now();
    let later_attempt_at = earlier_attempt_at - TimeDelta::minutes(1);
    let earlier = GithubPullRequestRefresher::new(move || earlier_attempt_at);
    let later = GithubPullRequestRefresher::new(move || later_attempt_at);
    std::thread::scope(|scope| {
        let delayed = scope.spawn(|| {
            earlier
                .read_ticket(
                    &Workspace::open(&path).unwrap(),
                    &ticket.reference,
                    GithubPullRequestRead::Refresh,
                    &old,
                )
                .unwrap()
        });
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let latest = later
            .read_ticket(
                &workspace,
                &ticket.reference,
                GithubPullRequestRead::Refresh,
                &new,
            )
            .unwrap();
        release.send(()).unwrap();
        let cached = workspace
            .read_linked_pull_requests(
                &ticket.reference,
                GithubPullRequestRead::Cached,
                &github("fixture", Offline),
            )
            .unwrap();
        let delayed = delayed.join().unwrap();
        let expected = latest[0]
            .observation
            .as_ref()
            .unwrap()
            .checks
            .as_ref()
            .unwrap();
        assert_eq!(expected.head_sha, NEXT_SHA);
        assert_eq!(expected.status, GithubPullRequestCheckStatus::Pending);
        for observed in [&delayed[0], &cached[0]] {
            assert_eq!(
                observed.observation.as_ref().unwrap().checks.as_ref(),
                Some(expected)
            );
        }
    });
}

struct PrivatePullRequest;

impl HttpTransport for PrivatePullRequest {
    fn send(&self, request: &HttpRequest, _: Duration) -> Result<HttpResponse, TransportError> {
        Ok(match request.url.strip_prefix(DEFAULT_API_URL).unwrap() {
            "/user" => json_response(json!({"login": "reader", "id": 41})),
            "/graphql" => pull_request_response(serde_json::Value::Null),
            _ => panic!("unexpected request {}", request.url),
        })
    }
}

struct Offline;

impl HttpTransport for Offline {
    fn send(&self, request: &HttpRequest, _: Duration) -> Result<HttpResponse, TransportError> {
        panic!("a cache read contacted GitHub at {}", request.url)
    }
}

fn github(token: &'static str, transport: impl HttpTransport + 'static) -> GithubConnector {
    GithubConnector::using_api(
        DEFAULT_API_URL.into(),
        Api::new(move |_, _, _| Ok(Secret::new(token)), transport),
    )
}

fn github_with_switching_active_credential(original: &'static str) -> GithubConnector {
    let lookups = AtomicUsize::new(0);
    GithubConnector::using_api(
        DEFAULT_API_URL.into(),
        Api::new(
            move |_, pin, _| {
                assert_eq!(pin, None);
                let token = if lookups.fetch_add(1, Ordering::Relaxed) == 0 {
                    original
                } else {
                    "new-token"
                };
                Ok(Secret::new(token))
            },
            Offline,
        ),
    )
}

#[test]
fn ticket_attention_counts_distinct_current_prs_with_one_credential_recheck() {
    use chrono::{TimeDelta, Utc};

    use super::api::Operation;
    use crate::GithubPullRequestProblem;

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let first = linked_ticket(&mut workspace);
    let second = linked_ticket(&mut workspace);
    let empty = workspace.create_ticket("No linked PR").unwrap();
    for number in [5, 6, 7] {
        workspace
            .add_evidence(
                &first.reference,
                EvidenceInput {
                    kind: EvidenceKind::PullRequest,
                    name: format!("PR {number}"),
                    value: format!("https://github.com/upstream/repo/pull/{number}/files"),
                    editing_agent: None,
                },
            )
            .unwrap();
    }
    let seeded = github("reader-token", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        let number = body["variables"]["number"].as_u64().unwrap();
        let mut snapshot = pull_request_body(json!({
            "oid": MERGE_SHA,
            "statusCheckRollup": rollup(&[json!({
                "__typename": "StatusContext", "id": "check", "context": "Build",
                "state": if number == 6 { "PENDING" } else { "FAILURE" }, "targetUrl": null
            })])
        }));
        let pr = snapshot
            .pointer_mut("/data/repository/pullRequest")
            .unwrap();
        pr["reviewDecision"] = json!("CHANGES_REQUESTED");
        pr["state"] = json!(if number == 7 { "CLOSED" } else { "OPEN" });
        Ok(json_response(snapshot))
    });
    workspace
        .read_linked_pull_requests(&first.reference, GithubPullRequestRead::Refresh, &seeded)
        .unwrap();

    let credential_reads = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = credential_reads.clone();
    let api = Api::new(
        move |_, _, _| {
            counted.fetch_add(1, Ordering::Relaxed);
            Ok(Secret::new("reader-token"))
        },
        |request: &HttpRequest| {
            // The only allowed transport call seeds a pause without writing a cache hold.
            assert!(request.url.ends_with("/graphql") && request.body.is_none());
            Ok(HttpResponse {
                status: 200,
                headers: [
                    ("date".into(), "Sun, 06 Nov 1994 08:49:37 GMT".into()),
                    ("x-ratelimit-remaining".into(), "0".into()),
                    ("x-ratelimit-reset".into(), "784112377".into()),
                ]
                .into(),
                ..Default::default()
            })
        },
    );
    let cached = GithubConnector::using_api(DEFAULT_API_URL.into(), api.clone());
    let now = Utc::now();
    let scope = [
        first.reference.clone(),
        second.reference.clone(),
        empty.reference,
    ];
    let rows = workspace
        .read_ticket_pull_request_attention(&scope, now, &cached)
        .unwrap();
    assert_eq!(credential_reads.load(Ordering::Relaxed), 2);
    let counts = rows
        .iter()
        .map(|row| {
            (
                row.reference.as_str(),
                row.checks_failed_until.len(),
                row.changes_requested_until.len(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        counts,
        [
            (first.reference.as_str(), 1, 2),
            (second.reference.as_str(), 1, 1)
        ]
    );
    assert!(
        workspace
            .read_ticket_pull_request_attention(&scope, now + TimeDelta::minutes(5), &cached)
            .unwrap()
            .is_empty()
    );
    assert!(
        workspace
            .read_ticket_pull_request_attention(&scope, now, &github("other-token", Offline))
            .unwrap()
            .is_empty()
    );

    api.request(
        "github.com",
        &format!("{DEFAULT_API_URL}/graphql"),
        Operation::GraphQl,
        None,
        None,
    )
    .unwrap();
    let watches = workspace
        .read_linked_pull_requests(&first.reference, GithubPullRequestRead::Cached, &cached)
        .unwrap();
    assert!(watches.iter().any(|watch| {
        watch.observation.is_some()
            && matches!(
                watch.problem,
                Some(GithubPullRequestProblem::RateLimited { .. })
            )
    }));
    assert!(
        workspace
            .read_ticket_pull_request_attention(&scope, now, &cached)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn saved_links_observe_a_private_fork_pr_and_reopen_only_for_the_verified_credential() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Work").unwrap();
    let link = "https://github.com/Upstream/Repo/pull/5";
    workspace
        .add_evidence(
            &ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Saved evidence".into(),
                value: link.into(),
                editing_agent: None,
            },
        )
        .unwrap();

    let observed = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &github("verified-credential", PrivatePullRequest),
        )
        .unwrap();
    let snapshot = observed[0].observation.as_ref().unwrap();
    assert_eq!(snapshot.title, "Provider-only private title");
    assert_eq!(snapshot.state, GithubPullRequestState::Draft);
    assert!(snapshot.last_checked_at <= chrono::Utc::now());

    let synced = serde_json::to_string(
        &workspace
            .export_sync_record(SyncKind::Ticket, &ticket.id)
            .unwrap(),
    )
    .unwrap();
    assert!(synced.contains(link));
    assert!(!synced.contains("Provider-only private title"));

    drop(workspace);
    let workspace = Workspace::open(&path).unwrap();
    let cached = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &github("verified-credential", Offline),
        )
        .unwrap();
    assert_eq!(cached[0].observation, observed[0].observation);

    let other_account = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &github("unverified-credential", Offline),
        )
        .unwrap();
    assert!(other_account[0].observation.is_none());

    let rolled_back = snapshot.last_checked_at - TimeDelta::hours(1);
    let reopened = GithubPullRequestRefresher::new(move || rolled_back)
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::IfStale,
            &github("verified-credential", PrivatePullRequest),
        )
        .unwrap();
    assert_eq!(
        reopened[0].observation.as_ref().unwrap().last_checked_at,
        rolled_back,
    );
}

#[test]
fn cached_read_handles_unfinished_and_legacy_sidecars_without_writing() {
    let directory = tempfile::tempdir().unwrap();
    let cache_path = directory.path().join("workspace.sqlite3.pull-requests");
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let cached = || {
        workspace.read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &github("reader-token", Offline),
        )
    };
    std::fs::File::create(&cache_path).unwrap();
    for partial_schema in [false, true] {
        if partial_schema {
            rusqlite::Connection::open(&cache_path)
                .unwrap()
                .execute_batch(
                    "CREATE TABLE pull_request_observations (
                        credential BLOB NOT NULL, repository TEXT NOT NULL, number INTEGER NOT NULL,
                        attempt_started INTEGER NOT NULL, observation TEXT NOT NULL,
                        PRIMARY KEY (credential, repository, number)
                     );",
                )
                .unwrap();
        }
        let contents = std::fs::read(&cache_path).unwrap();
        let watches = cached().unwrap();
        assert_eq!(watches.len(), 1);
        assert!(watches[0].observation.is_none());
        assert!(watches[0].problem.is_none());
        assert_eq!(std::fs::read(&cache_path).unwrap(), contents);
    }

    let refreshed = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &github("reader-token", PrivatePullRequest),
        )
        .unwrap();
    assert!(refreshed[0].observation.is_some());

    let sidecar = rusqlite::Connection::open(&cache_path).unwrap();
    sidecar
        .execute_batch(
            "UPDATE pull_request_observations SET attempt_started = attempted_at;
             ALTER TABLE pull_request_observations DROP COLUMN attempted_at;
             ALTER TABLE pull_request_revocations DROP COLUMN attempted_at;
             DROP TABLE pull_request_attempt_sequence;
             DROP TABLE pull_request_credential_state;",
        )
        .unwrap();
    let legacy = std::fs::read(&cache_path).unwrap();
    assert_eq!(cached().unwrap()[0].observation, refreshed[0].observation);
    assert_eq!(std::fs::read(&cache_path).unwrap(), legacy);
    sidecar
        .execute_batch("UPDATE pull_request_observations SET observation = '{';")
        .unwrap();
    assert!(matches!(cached(), Err(crate::Error::Serialization(_))));
}

#[test]
fn cache_only_read_hides_observations_when_the_active_credential_changes() {
    assert_credential_change_hides_observation(GithubPullRequestRead::Cached);
}

#[test]
fn recent_if_stale_read_hides_observations_when_the_active_credential_changes() {
    assert_credential_change_hides_observation(GithubPullRequestRead::IfStale);
}

fn assert_credential_change_hides_observation(read: GithubPullRequestRead) {
    use crate::{GithubPullRequestProblem, pull_requests::GithubPullRequestRefresher};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let now = chrono::Utc::now();
    let refresher = GithubPullRequestRefresher::new(move || now);
    let seeded = refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &github("original-token", PrivatePullRequest),
        )
        .unwrap();
    assert!(seeded[0].observation.is_some());

    let watches = refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            read,
            &github_with_switching_active_credential("original-token"),
        )
        .unwrap();

    assert_eq!(watches.len(), 1);
    assert!(watches[0].observation.is_none());
    assert_eq!(
        watches[0].problem,
        Some(GithubPullRequestProblem::LoginChanged)
    );
}

#[test]
fn ticket_attention_hides_cached_flags_when_the_active_credential_changes() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let seeded = github("original-token", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let mut response = pull_request_body(Value::Null);
        response["data"]["repository"]["pullRequest"]["reviewDecision"] =
            json!("CHANGES_REQUESTED");
        Ok(json_response(response))
    });
    workspace
        .read_linked_pull_requests(&ticket.reference, GithubPullRequestRead::Refresh, &seeded)
        .unwrap();

    let now = chrono::Utc::now();
    let scope = [ticket.reference];
    assert_eq!(
        workspace
            .read_ticket_pull_request_attention(&scope, now, &github("original-token", Offline))
            .unwrap()
            .len(),
        1
    );
    assert!(
        workspace
            .read_ticket_pull_request_attention(
                &scope,
                now,
                &github_with_switching_active_credential("original-token"),
            )
            .unwrap()
            .is_empty()
    );
}

#[test]
fn moving_a_ticket_to_a_different_project_login_hides_an_in_flight_observation() {
    use crate::{GithubPullRequestProblem, TicketPatch, source::Engine};

    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir(directory.path().join("pinned")).unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Pinned", directory.path().join("pinned").to_str().unwrap())
        .unwrap();
    let ticket = workspace.create_ticket("Work").unwrap();
    workspace
        .add_evidence(
            &ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Shared link".into(),
                value: "https://github.com/Upstream/Repo/pull/5".into(),
                editing_agent: None,
            },
        )
        .unwrap();

    let reference = ticket.reference.clone();
    let project_id = project.id.clone();
    let api = Api::new(
        |_, login, _| {
            Ok(Secret::new(if login.is_some() {
                "pinned"
            } else {
                "active"
            }))
        },
        move |request: &HttpRequest| {
            if request.url.ends_with("/graphql") {
                Workspace::open(&path)
                    .unwrap()
                    .change_ticket(
                        &reference,
                        TicketPatch {
                            project_id: Some(Some(project_id.clone())),
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }
            if request.url.ends_with("/user")
                && request.headers.iter().any(|(name, value)| {
                    name.eq_ignore_ascii_case("authorization") && value == "Bearer pinned"
                })
            {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({"login": "pinned", "id": 42})
                        .to_string()
                        .into_bytes(),
                    ..Default::default()
                });
            }
            PrivatePullRequest.send(request, Duration::ZERO)
        },
    );
    let mut engine = Engine::new();
    engine
        .register(Box::new(GithubConnector::using_api(
            DEFAULT_API_URL.into(),
            api.clone(),
        )))
        .unwrap();
    workspace
        .set_github_project_login(&engine, &project.id, "github.com", Some("pinned"))
        .unwrap();

    let watches = workspace
        .read_linked_pull_requests(
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &GithubConnector::using_api(DEFAULT_API_URL.into(), api),
        )
        .unwrap();
    assert!(watches[0].observation.is_none());
    assert_eq!(
        watches[0].problem,
        Some(GithubPullRequestProblem::LoginChanged)
    );
}

#[test]
fn a_login_change_refreshes_a_link_before_its_background_deadline() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = Utc::now();
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let original = github("idle-original", PrivatePullRequest);
    assert!(refresher.tick(&workspace, None, &original).unwrap());

    let requests = Arc::new(AtomicUsize::new(0));
    let request_count = Arc::clone(&requests);
    let replacement = github("idle-replacement", move |request: &HttpRequest| {
        request_count.fetch_add(1, Ordering::Relaxed);
        Ok(match request.url.strip_prefix(DEFAULT_API_URL).unwrap() {
            "/user" => json_response(json!({"login": "replacement", "id": 42})),
            "/graphql" => json_response(json!({"data": {"repository": null}})),
            _ => panic!("unexpected request {}", request.url),
        })
    });

    // Keep the Ticket closed and switch accounts before its background deadline.
    elapsed.store(10, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, None, &replacement).unwrap());
    assert_eq!(requests.load(Ordering::Relaxed), 2);

    let cached = refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &replacement,
        )
        .unwrap()
        .remove(0);
    assert!(cached.observation.is_none());
    assert_eq!(
        cached.problem,
        Some(crate::GithubPullRequestProblem::AccessDenied)
    );
}

#[test]
fn scheduled_watches_use_the_foreground_interval_only_while_checks_are_active() {
    use std::sync::Arc;

    use chrono::{DateTime, TimeDelta, Utc};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = DateTime::parse_from_rfc3339("2026-11-29T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let connector = github("cadence", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        Ok(pull_request_response(json!({
            "oid": MERGE_SHA,
            "statusCheckRollup": rollup(&[
                json!({
                    "__typename": "CheckRun", "id": "fail", "name": "Build",
                    "status": "COMPLETED", "conclusion": "FAILURE", "permalink": null
                }),
                json!({
                    "__typename": "CheckRun", "id": "wait", "name": "Smoke",
                    "status": "QUEUED", "conclusion": null, "permalink": null
                })
            ])
        })))
    });
    let foreground = Some(ticket.reference.as_str());
    let cases = [
        (0, None, true),
        (59, foreground, false),
        (60, foreground, true),
        (120, None, false),
        (359, None, false),
        (360, None, true),
    ];
    for (seconds, visible, updated) in cases {
        elapsed.store(seconds, Ordering::Relaxed);
        assert_eq!(
            refresher.tick(&workspace, visible, &connector).unwrap(),
            updated,
            "at {seconds} seconds with foreground {visible:?}"
        );
    }
    let cached = workspace
        .read_linked_pull_requests(&ticket.reference, GithubPullRequestRead::Cached, &connector)
        .unwrap();
    let observation = cached[0].observation.as_ref().unwrap();
    assert_eq!(observation.last_checked_at, started + TimeDelta::minutes(6));
    assert_eq!(
        observation.checks.as_ref().unwrap().status,
        GithubPullRequestCheckStatus::Failed
    );
}

#[test]
fn a_warm_scheduled_watch_resumes_its_interval_after_the_clock_moves_back() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = Utc::now();
    let rolled_back = started - TimeDelta::hours(1);
    let budget_started = Instant::now();
    let clocks = Arc::new(Mutex::new((started, budget_started)));
    let wall_clock = Arc::clone(&clocks);
    let budget_clock = Arc::clone(&clocks);
    let refresher = GithubPullRequestRefresher::new(move || wall_clock.lock().unwrap().0)
        .with_budget_clock(move || budget_clock.lock().unwrap().1);
    let online = github("scheduled-clock-rollback", PrivatePullRequest);

    assert!(refresher.tick(&workspace, None, &online).unwrap());
    *clocks.lock().unwrap() = (rolled_back, budget_started + Duration::from_secs(15));
    assert!(refresher.tick(&workspace, None, &online).unwrap());

    let offline = github("scheduled-clock-rollback", Offline);
    let refreshed = refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &offline,
        )
        .unwrap()
        .remove(0);
    assert_eq!(refreshed.observation.unwrap().last_checked_at, rolled_back);
    *clocks.lock().unwrap() = (rolled_back, budget_started + Duration::from_secs(30));
    assert!(!refresher.tick(&workspace, None, &offline).unwrap());
}

#[test]
fn a_manual_refresh_joins_the_scheduled_read_of_the_same_linked_pull_request() {
    use std::sync::Arc;

    use crate::pull_requests::GithubPullRequestRefresher;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    linked_ticket(&mut workspace);
    let second = linked_ticket(&mut workspace);
    let (captured, cache_read) = mpsc::channel();
    let (reads, started) = mpsc::channel();
    let (release, waiting) = mpsc::channel();
    let waiting = Mutex::new(waiting);
    let calls = AtomicUsize::new(0);
    let api = Api::new(
        |_, _, _| Ok(Secret::new("shared-credential")),
        move |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                return Ok(json_response(json!({"login": "reader", "id": 41})));
            }
            reads.send(()).unwrap();
            if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                waiting.lock().unwrap().recv().unwrap();
            }
            Ok(pull_request_response(Value::Null))
        },
    );
    let refresher = Arc::new(
        GithubPullRequestRefresher::new(chrono::Utc::now)
            .with_ticket_cache_read(move || captured.send(()).unwrap()),
    );
    let scheduled = {
        let api = api.clone();
        let refresher = Arc::clone(&refresher);
        let path = path.clone();
        std::thread::spawn(move || {
            let workspace = Workspace::open(path).unwrap();
            let connector = GithubConnector::using_api(DEFAULT_API_URL.into(), api);
            refresher.tick(&workspace, None, &connector).unwrap()
        })
    };
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let manual = std::thread::spawn(move || {
        let workspace = Workspace::open(path).unwrap();
        let connector = GithubConnector::using_api(DEFAULT_API_URL.into(), api);
        refresher
            .read_ticket(
                &workspace,
                &second.reference,
                GithubPullRequestRead::Refresh,
                &connector,
            )
            .unwrap()
    });
    cache_read.recv_timeout(Duration::from_secs(5)).unwrap();
    release.send(()).unwrap();
    assert!(scheduled.join().unwrap());
    let result = manual.join().unwrap();
    assert!(result[0].observation.is_some());
    assert!(
        started.try_recv().is_err(),
        "the manual refresh read the in-flight PR again"
    );
}

#[test]
fn scheduled_watches_announce_a_shared_rate_limit_once() {
    use std::sync::{Arc, atomic::AtomicBool};

    use chrono::{TimeDelta, Utc};

    for (limited_endpoint, warm) in [("/user", false), ("/graphql", true)] {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
        let ticket = linked_ticket(&mut workspace);
        let started = Utc::now();
        let elapsed = Arc::new(AtomicUsize::new(0));
        let refresher = refresher_with_elapsed_clock(started, &elapsed);
        let limit = Arc::new(AtomicBool::new(false));
        let limited = limit.clone();
        let limited_calls = Arc::new(AtomicUsize::new(0));
        let counted = limited_calls.clone();
        let account_calls = Arc::new(AtomicUsize::new(0));
        let accounts = Arc::clone(&account_calls);
        let connector = github("scheduled-pause", move |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                accounts.fetch_add(1, Ordering::Relaxed);
            }
            if limited.load(Ordering::Relaxed) && request.url.ends_with(limited_endpoint) {
                counted.fetch_add(1, Ordering::Relaxed);
                return Ok(HttpResponse {
                    status: 429,
                    headers: [("retry-after".into(), "30".into())].into(),
                    ..Default::default()
                });
            }
            PrivatePullRequest.send(request, Duration::ZERO)
        });
        let foreground = Some(ticket.reference.as_str());
        if warm {
            assert!(refresher.tick(&workspace, foreground, &connector).unwrap());
        }
        elapsed.store(300, Ordering::Relaxed);
        limit.store(true, Ordering::Relaxed);
        assert!(refresher.tick(&workspace, foreground, &connector).unwrap());
        let cached = refresher
            .read_ticket(
                &workspace,
                &ticket.reference,
                GithubPullRequestRead::Cached,
                &connector,
            )
            .unwrap()
            .remove(0);
        assert_shared_retry(&cached, started + TimeDelta::minutes(5), 30);
        assert_eq!(cached.observation.is_some(), warm);
        elapsed.store(305, Ordering::Relaxed);
        assert!(!refresher.tick(&workspace, foreground, &connector).unwrap());
        let initial_account_calls = if warm { 2 } else { 1 };
        assert_eq!(
            account_calls.load(Ordering::Relaxed),
            initial_account_calls,
            "scheduled verification must wait during a shared pause"
        );

        let manual = refresher
            .read_ticket(
                &workspace,
                &ticket.reference,
                GithubPullRequestRead::Refresh,
                &connector,
            )
            .unwrap()
            .remove(0);
        assert_shared_retry(&manual, started + TimeDelta::seconds(305), 30);
        assert_eq!(limited_calls.load(Ordering::Relaxed), 1);
        assert_eq!(
            account_calls.load(Ordering::Relaxed),
            initial_account_calls + usize::from(warm),
            "manual refresh can still verify access during a GraphQL pause"
        );
    }
}

fn assert_shared_retry(
    watch: &crate::GithubPullRequestWatch,
    now: chrono::DateTime<chrono::Utc>,
    retry_after: i64,
) -> chrono::DateTime<chrono::Utc> {
    let Some(crate::GithubPullRequestProblem::RateLimited {
        retry_at: Some(retry),
    }) = watch.problem
    else {
        panic!("expected a shared retry deadline, got {:?}", watch.problem);
    };
    assert!(
        retry > now && retry <= now + chrono::TimeDelta::seconds(retry_after),
        "expected a deadline within {retry_after}s of {now}, got {retry}"
    );
    retry
}

#[test]
fn scheduled_watches_skip_verification_for_a_selected_graphql_primary_pause() {
    use std::sync::Arc;

    use chrono::{TimeDelta, Utc};

    use super::api::{Operation, RequestError};
    use crate::{TicketPatch, source::Engine};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = Utc::now();
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&calls);
    let api = Api::new(
        |_, pin, _| Ok(Secret::new(pin.unwrap_or("active"))),
        move |request: &HttpRequest| {
            let endpoint = request.url.strip_prefix(DEFAULT_API_URL).unwrap();
            let (_, authorization) = request
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .unwrap();
            recorded
                .lock()
                .unwrap()
                .push((authorization.clone(), endpoint.to_owned()));
            if request.body.is_none() && endpoint == "/graphql" {
                return Ok(HttpResponse {
                    status: 403,
                    headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                    ..Default::default()
                });
            }
            if authorization == "Bearer pinned" && endpoint == "/user" {
                return Ok(json_response(json!({"login": "pinned", "id": 42})));
            }
            PrivatePullRequest.send(request, Duration::ZERO)
        },
    );
    let connector = GithubConnector::using_api(DEFAULT_API_URL.into(), api.clone());
    let foreground = Some(ticket.reference.as_str());
    assert!(refresher.tick(&workspace, foreground, &connector).unwrap());
    // A different workflow spends this credential's GraphQL quota.
    assert!(matches!(
        api.request(
            "github.com",
            &format!("{DEFAULT_API_URL}/graphql"),
            Operation::GraphQl,
            None,
            None
        ),
        Err(RequestError::Source(
            crate::source::SourceError::RateLimited { .. }
        ))
    ));

    elapsed.store(5, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, foreground, &connector).unwrap());
    assert!(!refresher.tick(&workspace, foreground, &connector).unwrap());
    let paused = refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &connector,
        )
        .unwrap()
        .remove(0);
    assert_shared_retry(&paused, started + TimeDelta::seconds(5), 60);
    assert!(paused.observation.is_some());

    // The same selection shows the pause clearing when the transport drops its deadline.
    let cleared = github("active", Offline);
    assert!(refresher.tick(&workspace, foreground, &cleared).unwrap());
    assert!(!refresher.tick(&workspace, foreground, &cleared).unwrap());

    elapsed.store(300, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, foreground, &connector).unwrap());
    assert!(!refresher.tick(&workspace, foreground, &connector).unwrap());
    assert_eq!(
        calls.lock().unwrap().len(),
        3,
        "no scheduled verification during the pause"
    );

    let pinned_path = directory.path().join("pinned");
    std::fs::create_dir(&pinned_path).unwrap();
    let project = workspace
        .create_project("Pinned", pinned_path.to_str().unwrap())
        .unwrap();
    let pinned = linked_ticket(&mut workspace);
    workspace
        .change_ticket(
            &pinned.reference,
            TicketPatch {
                project_id: Some(Some(project.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    let mut engine = Engine::new();
    engine
        .register(Box::new(GithubConnector::using_api(
            DEFAULT_API_URL.into(),
            api,
        )))
        .unwrap();
    workspace
        .set_github_project_login(&engine, &project.id, "github.com", Some("pinned"))
        .unwrap();
    let before_pinned_refresh = calls.lock().unwrap().len();
    assert!(refresher.tick(&workspace, foreground, &connector).unwrap());
    assert!(!refresher.tick(&workspace, foreground, &connector).unwrap());
    assert_eq!(
        calls.lock().unwrap()[before_pinned_refresh..],
        [
            ("Bearer pinned".into(), "/user".into()),
            ("Bearer pinned".into(), "/graphql".into()),
        ]
    );

    refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &connector,
        )
        .unwrap();
    assert_eq!(
        calls.lock().unwrap()[before_pinned_refresh + 2..],
        [("Bearer active".into(), "/user".into())],
        "an explicit refresh still verifies access"
    );
}

#[test]
fn a_local_primary_pause_cannot_replace_an_in_flight_pull_request_read() {
    use super::api::{Operation, RequestError};
    use crate::{GithubPullRequestProblem, source::SourceError};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let (delayed_response, started, release) = pause_response("/graphql", PrivatePullRequest);
    let verifications = Arc::new(AtomicUsize::new(0));
    let verified = Arc::clone(&verifications);
    let graphql_requests = Arc::new(AtomicUsize::new(0));
    let requested = Arc::clone(&graphql_requests);
    let api = Api::new(
        |_, _, _| Ok(Secret::new("local-primary-pause")),
        move |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                verified.fetch_add(1, Ordering::Relaxed);
            } else if request.url.ends_with("/graphql") {
                if request.body.is_none() {
                    return Ok(HttpResponse {
                        status: 403,
                        headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                        ..Default::default()
                    });
                }
                if requested.fetch_add(1, Ordering::Relaxed) == 0 {
                    return delayed_response.send(request, Duration::ZERO);
                }
            }
            PrivatePullRequest.send(request, Duration::ZERO)
        },
    );
    let connector = GithubConnector::using_api(DEFAULT_API_URL.into(), api.clone());
    let original = GithubPullRequestRefresher::new(Utc::now);
    let newer = GithubPullRequestRefresher::new(Utc::now);
    let (blocked, completed) = std::thread::scope(|scope| {
        let delayed = scope.spawn(|| {
            original
                .read_ticket(
                    &Workspace::open(&path).unwrap(),
                    &ticket.reference,
                    GithubPullRequestRead::Refresh,
                    &connector,
                )
                .unwrap()
                .remove(0)
        });
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        // Another workflow hits the quota while the first PR response is in flight.
        let quota = api.request(
            "github.com",
            &format!("{DEFAULT_API_URL}/graphql"),
            Operation::GraphQl,
            None,
            None,
        );
        let blocked = newer.read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &connector,
        );
        release.send(()).unwrap();
        let completed = delayed.join().unwrap();
        assert!(matches!(
            quota,
            Err(RequestError::Source(SourceError::RateLimited { .. }))
        ));
        (blocked.unwrap().remove(0), completed)
    });
    assert_eq!(verifications.load(Ordering::Relaxed), 2);
    assert_eq!(graphql_requests.load(Ordering::Relaxed), 1);
    assert!(matches!(
        blocked.problem,
        Some(GithubPullRequestProblem::RateLimited { .. })
    ));
    assert!(blocked.attempt_order.is_none());
    assert!(blocked.observation.is_none());
    assert!(completed.observation.is_some());
    assert!(completed.attempt_order.is_some());

    let restarted = github("local-primary-pause", Offline);
    let cached = newer
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &restarted,
        )
        .unwrap()
        .remove(0);
    assert_eq!(cached.problem, None);
    assert_eq!(cached.observation, completed.observation);
    assert_eq!(cached.attempt_order, completed.attempt_order);
}

#[test]
fn a_paused_or_failed_verification_returns_a_newer_pull_request_access_denial() {
    use super::api::{Operation, RequestError};
    use crate::{GithubPullRequestProblem, source::SourceError};

    for verification_response in [
        None,
        Some(HttpResponse {
            status: 403,
            headers: [("retry-after".into(), "60".into())].into(),
            ..Default::default()
        }),
        // A successful HTTP response without a user payload fails verification.
        Some(HttpResponse {
            status: 200,
            ..Default::default()
        }),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("work.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let ticket = linked_ticket(&mut workspace);
        let token = "pause-overlapping-access-denial";
        let online = github(token, PrivatePullRequest);
        let denied = github(token, |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                return PrivatePullRequest.send(request, Duration::ZERO);
            }
            assert!(request.url.ends_with("/graphql"));
            Ok(HttpResponse {
                status: 404,
                ..Default::default()
            })
        });
        let limit_graphql = verification_response.is_none();
        let (transport, verifying, release) =
            pause_response("/user", move |request: &HttpRequest| {
                if request.url.ends_with("/user") {
                    if let Some(response) = &verification_response {
                        return Ok(response.clone());
                    }
                    return PrivatePullRequest.send(request, Duration::ZERO);
                }
                assert!(request.url.ends_with("/graphql") && request.body.is_none());
                Ok(HttpResponse {
                    status: 403,
                    headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                    ..Default::default()
                })
            });
        let api = Api::new(move |_, _, _| Ok(Secret::new(token)), transport);
        let paused = GithubConnector::using_api(DEFAULT_API_URL.into(), api.clone());
        let read = |workspace: &Workspace, mode, connector: &GithubConnector| {
            GithubPullRequestRefresher::new(Utc::now)
                .read_ticket(workspace, &ticket.reference, mode, connector)
                .unwrap()
                .remove(0)
        };
        let warm = read(&workspace, GithubPullRequestRead::Refresh, &online);
        assert!(warm.observation.is_some());

        std::thread::scope(|scope| {
            let pending = scope.spawn(|| {
                read(
                    &Workspace::open(&path).unwrap(),
                    GithubPullRequestRead::Refresh,
                    &paused,
                )
            });
            verifying.recv_timeout(Duration::from_secs(10)).unwrap();
            if limit_graphql {
                let quota = api.request(
                    "github.com",
                    &format!("{DEFAULT_API_URL}/graphql"),
                    Operation::GraphQl,
                    None,
                    None,
                );
                assert!(matches!(
                    quota,
                    Err(RequestError::Source(SourceError::RateLimited { .. }))
                ));
            }
            let denial = read(&workspace, GithubPullRequestRead::Refresh, &denied);
            release.send(()).unwrap();
            let returned = pending.join().unwrap();
            let saved = read(&workspace, GithubPullRequestRead::Cached, &online);

            assert!(denial.attempt_order.is_some());
            assert_ne!(denial.attempt_order, warm.attempt_order);
            for watch in [denial, saved] {
                assert_eq!(watch.problem, Some(GithubPullRequestProblem::AccessDenied));
                assert!(watch.observation.is_none());
                assert_eq!(returned.problem, watch.problem);
                assert!(returned.observation.is_none());
                assert_eq!(returned.attempt_order, watch.attempt_order);
            }
        });
    }
}

#[test]
fn a_primary_pause_preserves_access_denials_for_unattempted_pull_requests() {
    use std::sync::Arc;

    use chrono::Utc;

    use crate::GithubPullRequestProblem;

    for limited_endpoint in ["/user", "/graphql"] {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
        let ticket = linked_ticket(&mut workspace);
        let started = Utc::now();
        let elapsed = Arc::new(AtomicUsize::new(0));
        let refresher = refresher_with_elapsed_clock(started, &elapsed);
        let denied = github("rate-limit-access", |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                return PrivatePullRequest.send(request, Duration::ZERO);
            }
            Ok(HttpResponse {
                status: 404,
                ..Default::default()
            })
        });
        let original = refresher
            .read_ticket(
                &workspace,
                &ticket.reference,
                GithubPullRequestRead::Refresh,
                &denied,
            )
            .unwrap()
            .remove(0);
        assert_eq!(
            original.problem,
            Some(GithubPullRequestProblem::AccessDenied)
        );
        assert!(original.attempt_order.is_some());

        for number in [7, 6] {
            workspace
                .add_evidence(
                    &ticket.reference,
                    EvidenceInput {
                        kind: EvidenceKind::PullRequest,
                        name: format!("PR {number}"),
                        value: format!("https://github.com/upstream/repo/pull/{number}"),
                        editing_agent: None,
                    },
                )
                .unwrap();
        }
        let limited = github("rate-limit-access", move |request: &HttpRequest| {
            if request.url.ends_with("/graphql") {
                let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
                assert_eq!(body["variables"]["number"], 6);
            }
            if request.url.ends_with(limited_endpoint) {
                return Ok(HttpResponse {
                    status: 403,
                    headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                    ..Default::default()
                });
            }
            PrivatePullRequest.send(request, Duration::ZERO)
        });
        let read = |mode, github: &GithubConnector| {
            refresher
                .read_ticket(&workspace, &ticket.reference, mode, github)
                .unwrap()
        };
        elapsed.store(15, Ordering::Relaxed);
        let failed = read(GithubPullRequestRead::Refresh, &limited);
        let held = github("rate-limit-access", Offline);
        for watches in [
            failed,
            read(GithubPullRequestRead::Cached, &held),
            read(GithubPullRequestRead::Refresh, &held),
        ] {
            assert_eq!(watches[0].key.number, 6);
            assert_eq!(watches[1].key.number, 7);
            assert!(matches!(
                watches[0].problem,
                Some(GithubPullRequestProblem::RateLimited { .. })
            ));
            assert!(matches!(
                watches[1].problem,
                Some(GithubPullRequestProblem::RateLimited { .. })
            ));
            assert_eq!(watches[1].attempt_order, None);
            assert_eq!(watches[2].key, original.key);
            assert_eq!(watches[2].problem, original.problem);
            assert_eq!(watches[2].attempt_order, original.attempt_order);
            assert!(watches[2].observation.is_none());
        }

        elapsed.store(76, Ordering::Relaxed);
        let expired = read(GithubPullRequestRead::Cached, &held);
        assert!(expired[1].problem.is_none());
        assert_eq!(expired[2].problem, original.problem);
        if limited_endpoint == "/graphql" {
            let directly_limited = github("rate-limit-access", |request: &HttpRequest| {
                if request.url.ends_with("/graphql") {
                    let body: Value =
                        serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
                    if body["variables"]["number"] == 5 {
                        return Ok(HttpResponse {
                            status: 403,
                            headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                            ..Default::default()
                        });
                    }
                }
                PrivatePullRequest.send(request, Duration::ZERO)
            });
            let retried = read(GithubPullRequestRead::Refresh, &directly_limited);
            assert_eq!(retried[2].problem, original.problem);
            assert_ne!(retried[2].attempt_order, original.attempt_order);
            assert!(retried[2].observation.is_none());
            elapsed.store(137, Ordering::Relaxed);
        }
        let online = github("rate-limit-access", PrivatePullRequest);
        let recovered = read(GithubPullRequestRead::Refresh, &online);
        assert!(recovered[2].observation.is_some());
        assert!(recovered[2].problem.is_none());
        assert_ne!(recovered[2].attempt_order, original.attempt_order);
    }
}

#[test]
fn a_finished_ticket_revalidates_the_visible_credential_without_contacting_github() {
    use std::sync::atomic::AtomicBool;

    use crate::{Status, TicketPatch};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = linked_ticket(&mut workspace);
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let switched = Arc::new(AtomicBool::new(false));
    let selected = Arc::clone(&switched);
    let connector = GithubConnector::using_api(
        DEFAULT_API_URL.into(),
        Api::new(
            move |_, _, _| {
                Ok(Secret::new(if selected.load(Ordering::Relaxed) {
                    "finished-other-account"
                } else {
                    "finished-initial-account"
                }))
            },
            Offline,
        ),
    );
    let refresher = GithubPullRequestRefresher::new(Utc::now);
    let tick = || {
        refresher
            .tick(&workspace, Some(&ticket.reference), &connector)
            .unwrap()
    };
    let cached = || {
        refresher
            .read_ticket(
                &workspace,
                &ticket.reference,
                GithubPullRequestRead::Cached,
                &connector,
            )
            .unwrap()
            .remove(0)
    };

    assert!(!tick());
    assert!(!path.with_extension("sqlite3.pull-requests").exists());
    let online = github("finished-initial-account", PrivatePullRequest);
    refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &online,
        )
        .unwrap();
    assert!(cached().observation.is_some());
    assert!(!tick());

    switched.store(true, Ordering::Relaxed);
    assert!(tick(), "the changed credential must notify Evidence");
    assert!(
        !tick(),
        "the same credential must not notify Evidence again"
    );
    let isolated = cached();
    assert!(isolated.observation.is_none());
    assert!(isolated.attempt_order.is_none());
}

#[test]
fn a_scheduled_primary_pause_updates_a_finished_tickets_cached_watch() {
    use std::sync::Arc;

    use chrono::Utc;

    use crate::{GithubPullRequestProblem, Status, TicketPatch};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let finished = linked_ticket(&mut workspace);
    let started = Utc::now();
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let online = github("scheduled-primary-pause", PrivatePullRequest);
    assert!(refresher.tick(&workspace, None, &online).unwrap());
    workspace
        .change_ticket(
            &finished.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let active = workspace.create_ticket("Active PR").unwrap();
    workspace
        .add_evidence(
            &active.reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Active PR".into(),
                value: "https://github.com/upstream/repo/pull/6".into(),
                editing_agent: None,
            },
        )
        .unwrap();

    let requests = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&requests);
    let limited = github("scheduled-primary-pause", move |request: &HttpRequest| {
        assert!(request.url.ends_with("/user"));
        counted.fetch_add(1, Ordering::Relaxed);
        Ok(HttpResponse {
            status: 403,
            headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
            ..Default::default()
        })
    });
    // Inspect the durable hold separately from the running client's monotonic deadline.
    let cache_reader = github("scheduled-primary-pause", |_: &HttpRequest| {
        panic!("a cached read must not send a GitHub request")
    });
    let cached = || {
        refresher
            .read_ticket(
                &workspace,
                &finished.reference,
                GithubPullRequestRead::Cached,
                &cache_reader,
            )
            .unwrap()
            .remove(0)
    };
    let original = cached();
    assert!(original.observation.is_some());
    assert!(original.problem.is_none());

    elapsed.store(5, Ordering::Relaxed);
    let foreground = Some(finished.reference.as_str());
    let changed = refresher.tick(&workspace, foreground, &limited).unwrap();
    let paused = cached();
    assert_eq!(paused.observation, original.observation);
    assert_eq!(paused.attempt_order, original.attempt_order);
    assert!(matches!(
        paused.problem,
        Some(GithubPullRequestProblem::RateLimited { retry_at: Some(_) })
    ));
    assert!(changed, "the new credential pause must notify Evidence");

    elapsed.store(10, Ordering::Relaxed);
    assert!(!refresher.tick(&workspace, foreground, &limited).unwrap());
    assert_eq!(cached().problem, paused.problem);
    assert_eq!(requests.load(Ordering::Relaxed), 1);
}

#[test]
fn a_shared_rate_limit_visible_on_cache_reads_does_not_survive_restart() {
    use std::sync::{Arc, atomic::AtomicBool};

    use chrono::{TimeDelta, Utc};

    for limited_endpoint in ["/user", "/graphql"] {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
        let ticket = linked_ticket(&mut workspace);
        let now = Utc::now();
        let elapsed = Arc::new(AtomicUsize::new(0));
        let refresher = refresher_with_elapsed_clock(now, &elapsed);
        let lookups_until_advance = Arc::new(AtomicUsize::new(0));
        let delay = lookups_until_advance.clone();
        let lookup_clock = elapsed.clone();
        let other = Arc::new(AtomicBool::new(false));
        let active = other.clone();
        let limit = Arc::new(AtomicBool::new(false));
        let limited = limit.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let connector = GithubConnector::using_api(
            DEFAULT_API_URL.into(),
            Api::new(
                move |_, _, _| {
                    if delay.try_update(Ordering::Relaxed, Ordering::Relaxed, |remaining| {
                        remaining.checked_sub(1)
                    }) == Ok(1)
                    {
                        lookup_clock.store(60, Ordering::Relaxed);
                    }
                    Ok(Secret::new(if active.load(Ordering::Relaxed) {
                        "second-fixture-token"
                    } else {
                        "first-fixture-token"
                    }))
                },
                move |request: &HttpRequest| {
                    counted.fetch_add(1, Ordering::Relaxed);
                    if limited.load(Ordering::Relaxed) && request.url.ends_with(limited_endpoint) {
                        return Ok(HttpResponse {
                            status: 429,
                            headers: [("retry-after".into(), "30".into())].into(),
                            ..Default::default()
                        });
                    }
                    if request.url.ends_with("/user") {
                        return Ok(json_response(json!({"login": "reader", "id": 41})));
                    }
                    Ok(pull_request_response(Value::Null))
                },
            ),
        );
        let read = |refresher: &GithubPullRequestRefresher, mode, github: &GithubConnector| {
            refresher
                .read_ticket(&workspace, &ticket.reference, mode, github)
                .unwrap()
                .remove(0)
        };
        let warm = read(&refresher, GithubPullRequestRead::Refresh, &connector);
        assert!(warm.observation.is_some());
        limit.store(true, Ordering::Relaxed);
        let limited = read(&refresher, GithubPullRequestRead::Refresh, &connector);
        assert_shared_retry(&limited, now, 30);
        assert_eq!(limited.observation, warm.observation);
        let before_cache_read = calls.load(Ordering::Relaxed);
        // Advance during the final credential recheck, after the sidecar read.
        lookups_until_advance.store(2, Ordering::Relaxed);
        let reread = read(&refresher, GithubPullRequestRead::Cached, &connector);
        let presented_at = now + TimeDelta::minutes(1);
        assert_shared_retry(&reread, presented_at, 30);
        assert_eq!(reread.observation, warm.observation);
        assert_eq!(reread.attempt_order, warm.attempt_order);
        assert!(refresher.tick(&workspace, None, &connector).unwrap());
        assert!(!refresher.tick(&workspace, None, &connector).unwrap());
        other.store(true, Ordering::Relaxed);
        let other_cached = read(&refresher, GithubPullRequestRead::Cached, &connector);
        assert_shared_retry(&other_cached, presented_at, 30);
        assert!(other_cached.observation.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), before_cache_read);

        let unpaused = github("first-fixture-token", Offline);
        assert!(refresher.tick(&workspace, None, &unpaused).unwrap());
        assert!(!refresher.tick(&workspace, None, &unpaused).unwrap());

        let restarted = GithubPullRequestRefresher::new(move || now);
        for token in ["first-fixture-token", "second-fixture-token"] {
            let online = github(token, |request: &HttpRequest| {
                if request.url.ends_with("/user") {
                    return Ok(json_response(json!({"login": "reader", "id": 41})));
                }
                Ok(pull_request_response(Value::Null))
            });
            let cached = read(&restarted, GithubPullRequestRead::Cached, &online);
            assert!(cached.problem.is_none());
            let recovered = read(&restarted, GithubPullRequestRead::Refresh, &online);
            assert!(recovered.problem.is_none());
            assert!(recovered.observation.is_some());
        }
    }
}

#[test]
fn cached_watches_use_the_selected_credentials_primary_rate_limit() {
    use std::sync::{Arc, atomic::AtomicBool};

    use chrono::{TimeDelta, Utc};

    use super::api::{Operation, RequestError};
    use crate::{GithubPullRequestProblem, pull_requests::GithubPullRequestRefresher};

    for (endpoint, operation) in [("/user", Operation::Read), ("/graphql", Operation::GraphQl)] {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
        let ticket = linked_ticket(&mut workspace);
        let now = DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).unwrap();
        let refresher = GithubPullRequestRefresher::new(move || now);
        let read = |mode, github: &GithubConnector| {
            refresher
                .read_ticket(&workspace, &ticket.reference, mode, github)
                .unwrap()
                .remove(0)
        };
        // Establish a shorter, durable retry for the selected token.
        let initial = github("first-fixture-token", |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                return Ok(json_response(json!({"login": "reader", "id": 41})));
            }
            Ok(pull_request_response(Value::Null))
        });
        let warm = read(GithubPullRequestRead::Refresh, &initial);
        assert!(warm.observation.is_some());
        let durable = github("first-fixture-token", |_: &HttpRequest| {
            Ok(HttpResponse {
                status: 403,
                headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                ..Default::default()
            })
        });
        let stored = read(GithubPullRequestRead::Refresh, &durable);
        assert_eq!(
            stored.problem,
            Some(GithubPullRequestProblem::RateLimited {
                retry_at: Some(now + TimeDelta::minutes(1)),
            })
        );
        let switched = Arc::new(AtomicBool::new(false));
        let active = switched.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let api = Api::new(
            move |_, _, _| {
                Ok(Secret::new(if active.load(Ordering::Relaxed) {
                    "second-fixture-token"
                } else {
                    "first-fixture-token"
                }))
            },
            move |_: &HttpRequest| {
                counted.fetch_add(1, Ordering::Relaxed);
                Ok(HttpResponse {
                    status: 429,
                    headers: [
                        ("x-ratelimit-remaining".into(), "0".into()),
                        (
                            "x-ratelimit-reset".into(),
                            (Utc::now().timestamp() + 120).to_string(),
                        ),
                        ("retry-after".into(), "30".into()),
                    ]
                    .into(),
                    ..Default::default()
                })
            },
        );
        // A different workflow recorded both limits in the shared transport.
        assert!(matches!(
            api.request(
                "github.com",
                &format!("{DEFAULT_API_URL}{endpoint}"),
                operation,
                None,
                None
            ),
            Err(RequestError::CombinedRateLimit { .. })
        ));
        let connector = GithubConnector::using_api(DEFAULT_API_URL.into(), api);
        let selected = read(GithubPullRequestRead::Cached, &connector);
        let Some(GithubPullRequestProblem::RateLimited {
            retry_at: Some(retry),
        }) = selected.problem
        else {
            panic!("expected a credential retry deadline");
        };
        assert!(retry > now + TimeDelta::seconds(90));
        assert!(retry <= now + TimeDelta::minutes(2));
        assert_eq!(selected.observation, stored.observation);
        assert_eq!(selected.attempt_order, stored.attempt_order);

        switched.store(true, Ordering::Relaxed);
        let other = read(GithubPullRequestRead::Cached, &connector);
        assert_shared_retry(&other, now, 30);
        assert!(other.observation.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        let offline = github("first-fixture-token", Offline);
        let saved = read(GithubPullRequestRead::Cached, &offline);
        assert_eq!(saved.problem, stored.problem);
        assert_eq!(saved.attempt_order, stored.attempt_order);
    }
}

#[test]
fn a_new_revision_is_pending_before_later_pages_and_stays_pending_during_backoff() {
    use std::sync::Arc;

    use chrono::{DateTime, TimeDelta, Utc};

    use crate::{
        EvidenceInput, EvidenceKind, GithubPullRequestProblem,
        pull_requests::GithubPullRequestRefresher,
    };

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = DateTime::parse_from_rfc3339("2026-11-29T10:00:00.123456Z")
        .unwrap()
        .with_timezone(&Utc);
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let online = || {
        github("rate-fixture", |request: &HttpRequest| {
            if request.url.ends_with("/user") {
                return Ok(json_response(json!({"login": "reader", "id": 41})));
            }
            Ok(pull_request_response(Value::Null))
        })
    };
    let read = |workspace: &Workspace, mode, connector: &GithubConnector| {
        refresher
            .read_ticket(workspace, &ticket.reference, mode, connector)
            .unwrap()
            .remove(0)
    };

    assert!(refresher.tick(&workspace, None, &online()).unwrap());
    let previous = read(&workspace, GithubPullRequestRead::Cached, &online())
        .observation
        .unwrap();
    elapsed.store(60, Ordering::Relaxed);
    let (page_started, waiting_for_page) = mpsc::channel();
    let (release_page, may_reply) = mpsc::channel();
    let may_reply = Mutex::new(may_reply);
    let limited = github("rate-fixture", move |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        if body["variables"].get("cursor").is_none() {
            let mut first = rollup(&[json!({
                "__typename": "StatusContext", "id": "new-test", "context": "Next build",
                "state": "PENDING", "targetUrl": null
            })]);
            first["contexts"]["totalCount"] = json!(2);
            first["contexts"]["pageInfo"] = json!({"hasNextPage": true, "endCursor": "first-page"});
            return Ok(pull_request_response(json!({
                "oid": NEXT_SHA, "statusCheckRollup": first
            })));
        }
        page_started.send(()).unwrap();
        may_reply
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        Ok(HttpResponse {
            status: 429,
            headers: [
                ("x-ratelimit-remaining".into(), "0".into()),
                ("retry-after".into(), "90".into()),
            ]
            .into(),
            ..Default::default()
        })
    });
    let (pending, failure, response_elapsed) = std::thread::scope(|threads| {
        let refresh = threads.spawn(|| {
            let workspace = Workspace::open(&path).unwrap();
            refresher
                .read_ticket(
                    &workspace,
                    &ticket.reference,
                    GithubPullRequestRead::Refresh,
                    &limited,
                )
                .unwrap()
                .remove(0)
        });
        waiting_for_page
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let pending = read(&workspace, GithubPullRequestRead::Cached, &online());
        let response_started = std::time::Instant::now();
        release_page.send(()).unwrap();
        (pending, refresh.join().unwrap(), response_started.elapsed())
    });
    let pending = pending.observation.unwrap();
    assert_ne!(pending.checks, previous.checks);
    let checks = pending.checks.as_ref().unwrap();
    assert_eq!(checks.status, GithubPullRequestCheckStatus::Pending);
    assert_eq!(checks.revision.as_ref().unwrap().sha, NEXT_SHA);
    assert!(checks.items.is_empty());
    assert_eq!(failure.observation, Some(pending.clone()));
    let limited_at = started + TimeDelta::minutes(1);
    let shared_retry = assert_shared_retry(&failure, limited_at, 90);
    let earliest_retry =
        limited_at + TimeDelta::seconds(90) - TimeDelta::from_std(response_elapsed).unwrap();
    assert!(shared_retry >= earliest_retry);

    elapsed.store(119, Ordering::Relaxed);
    let paused = github("rate-fixture", |request: &HttpRequest| {
        panic!("requested {} during the provider hold", request.url);
    });
    let blocked = read(&workspace, GithubPullRequestRead::Refresh, &paused);
    assert_eq!(blocked.observation, Some(pending));
    let other = workspace.create_ticket("another PR").unwrap();
    workspace
        .add_evidence(
            &other.reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Another PR".into(),
                value: "https://github.com/upstream/repo/pull/6".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    let restarted = GithubPullRequestRefresher::new(move || started + TimeDelta::seconds(119));
    let other_watch = restarted
        .read_ticket(
            &workspace,
            &other.reference,
            GithubPullRequestRead::Refresh,
            &paused,
        )
        .unwrap()
        .remove(0);
    let primary_retry_at = started + TimeDelta::seconds(120);
    let primary_problem = Some(GithubPullRequestProblem::RateLimited {
        retry_at: Some(primary_retry_at),
    });
    assert_eq!(other_watch.problem, primary_problem);
    assert!(other_watch.observation.is_none());
    assert_eq!(blocked.problem, primary_problem);
    assert!(!refresher.tick(&workspace, None, &paused).unwrap());

    elapsed.store(120, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, None, &online()).unwrap());
    let recovered = read(&workspace, GithubPullRequestRead::Cached, &online());
    assert_eq!(
        recovered.observation.unwrap().last_checked_at,
        primary_retry_at
    );
    assert!(recovered.problem.is_none());
}

#[test]
fn a_closed_pull_request_on_a_finished_ticket_can_be_rediscovered_without_workspace_changes() {
    use std::sync::Arc;

    use chrono::Utc;

    use crate::{Status, TicketPatch};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = Utc::now();
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let calls = AtomicUsize::new(0);
    let connector = github("terminal-fixture", move |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let mut response = pull_request_body(Value::Null);
        let pull_request = response
            .pointer_mut("/data/repository/pullRequest")
            .unwrap();
        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
            pull_request["state"] = json!("CLOSED");
            pull_request["closedAt"] = json!("2026-11-29T09:59:00Z");
        }
        Ok(json_response(response))
    });
    let read = |mode, workspace: &Workspace| {
        refresher
            .read_ticket(workspace, &ticket.reference, mode, &connector)
            .unwrap()
            .remove(0)
            .observation
            .unwrap()
            .state
    };

    assert!(refresher.tick(&workspace, None, &connector).unwrap());
    assert_eq!(
        read(GithubPullRequestRead::Cached, &workspace),
        GithubPullRequestState::Closed
    );
    elapsed.store(300, Ordering::Relaxed);
    assert!(
        !refresher
            .tick(&workspace, Some(&ticket.reference), &connector)
            .unwrap()
    );

    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let change_token = workspace.change_token().unwrap();
    assert_eq!(
        read(GithubPullRequestRead::IfStale, &workspace),
        GithubPullRequestState::Draft
    );
    elapsed.store(600, Ordering::Relaxed);
    assert!(
        !refresher
            .tick(&workspace, Some(&ticket.reference), &connector)
            .unwrap()
    );
    assert_eq!(workspace.change_token().unwrap(), change_token);
}

#[test]
fn cold_watches_back_off_when_github_cannot_verify_the_shared_credential() {
    use std::sync::Arc;

    use chrono::Utc;

    use crate::GithubPullRequestProblem;

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    linked_ticket(&mut workspace);
    let started = Utc::now();
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let account_requests = Arc::new(AtomicUsize::new(0));
    let requests = Arc::clone(&account_requests);
    let unavailable = github("cold-verification", move |request: &HttpRequest| {
        assert!(request.url.ends_with("/user"));
        requests.fetch_add(1, Ordering::Relaxed);
        Ok(HttpResponse {
            status: 503,
            ..Default::default()
        })
    });
    assert!(refresher.tick(&workspace, None, &unavailable).unwrap());
    let after_first_attempt = account_requests.load(Ordering::Relaxed);
    assert!(after_first_attempt > 0);

    elapsed.store(5, Ordering::Relaxed);
    assert!(!refresher.tick(&workspace, None, &unavailable).unwrap());
    let manual = refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &unavailable,
        )
        .unwrap();
    assert_eq!(
        manual[0].problem,
        Some(GithubPullRequestProblem::GithubUnavailable)
    );
    elapsed.store(59, Ordering::Relaxed);
    assert!(!refresher.tick(&workspace, None, &unavailable).unwrap());
    assert_eq!(
        account_requests.load(Ordering::Relaxed),
        after_first_attempt
    );

    elapsed.store(60, Ordering::Relaxed);
    let online = github("cold-verification", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        Ok(pull_request_response(Value::Null))
    });
    assert!(refresher.tick(&workspace, None, &online).unwrap());
}

#[test]
fn a_warm_watch_retries_when_credential_verification_can_resume() {
    use std::sync::Arc;

    use chrono::{TimeDelta, Utc};

    use crate::GithubPullRequestProblem;

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = Utc::now();
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let online = github("warm-verification", PrivatePullRequest);
    let unavailable = github("warm-verification", |request: &HttpRequest| {
        assert!(request.url.ends_with("/user"));
        Ok(HttpResponse {
            status: 503,
            ..Default::default()
        })
    });
    let read = |mode, connector| {
        refresher
            .read_ticket(&workspace, &ticket.reference, mode, connector)
            .unwrap()
            .remove(0)
    };

    assert!(refresher.tick(&workspace, None, &online).unwrap());
    let original = read(GithubPullRequestRead::Cached, &online).observation;
    assert!(original.is_some());

    elapsed.store(300, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, None, &unavailable).unwrap());
    let failed = read(GithubPullRequestRead::Cached, &online);
    assert_eq!(failed.observation, original);
    assert_eq!(
        failed.problem,
        Some(GithubPullRequestProblem::GithubUnavailable)
    );

    elapsed.store(359, Ordering::Relaxed);
    let paused = github("warm-verification", Offline);
    assert!(!refresher.tick(&workspace, None, &paused).unwrap());
    let held = read(GithubPullRequestRead::Refresh, &paused);
    assert_eq!(held.observation, original);
    assert_eq!(held.problem, failed.problem);

    elapsed.store(360, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, None, &online).unwrap());
    let recovered = read(GithubPullRequestRead::Cached, &online);
    assert_eq!(
        recovered.observation.unwrap().last_checked_at,
        started + TimeDelta::minutes(6)
    );
    assert!(recovered.problem.is_none());
}

#[test]
fn a_successful_refresh_replaces_a_failed_read_after_the_clock_moves_back() {
    use chrono::{TimeDelta, Utc};

    use crate::{GithubPullRequestProblem, pull_requests::GithubPullRequestRefresher};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let failed_at = Utc::now();
    let failed = GithubPullRequestRefresher::new(move || failed_at);
    let unavailable = github("pr-read-clock-rollback", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return PrivatePullRequest.send(request, Duration::ZERO);
        }
        Ok(HttpResponse {
            status: 503,
            ..Default::default()
        })
    });
    let failed_watch = failed
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Refresh,
            &unavailable,
        )
        .unwrap()
        .remove(0);
    assert_eq!(
        failed_watch.problem,
        Some(GithubPullRequestProblem::ReadUnavailable)
    );

    let recovered_at = failed_at - TimeDelta::minutes(1);
    let recovered = GithubPullRequestRefresher::new(move || recovered_at);
    let online = github("pr-read-clock-rollback", PrivatePullRequest);
    for mode in [
        GithubPullRequestRead::Refresh,
        GithubPullRequestRead::Cached,
    ] {
        let watch = recovered
            .read_ticket(&workspace, &ticket.reference, mode, &online)
            .unwrap()
            .remove(0);
        assert_eq!(watch.problem, None);
        assert_eq!(watch.observation.unwrap().last_checked_at, recovered_at);
    }
}

#[test]
fn a_later_revocation_hides_cached_observations_after_the_clock_moves_back() {
    use chrono::{TimeDelta, Utc};

    use crate::{GithubPullRequestProblem, pull_requests::GithubPullRequestRefresher};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let observed_at = Utc::now();
    let online = github("revoked-after-clock-rollback", PrivatePullRequest);
    let revoked = github("revoked-after-clock-rollback", |request: &HttpRequest| {
        assert!(request.url.ends_with("/user"));
        Ok(HttpResponse {
            status: 401,
            ..Default::default()
        })
    });
    let read = |time, mode, connector| {
        GithubPullRequestRefresher::new(move || time)
            .read_ticket(&workspace, &ticket.reference, mode, connector)
            .unwrap()
            .remove(0)
    };

    let original = read(observed_at, GithubPullRequestRead::Refresh, &online);
    assert!(original.observation.is_some());
    let revoked_at = observed_at - TimeDelta::minutes(1);
    read(revoked_at, GithubPullRequestRead::Refresh, &revoked);
    let hidden = read(revoked_at, GithubPullRequestRead::Cached, &online);
    assert!(hidden.observation.is_none());
    assert_eq!(hidden.problem, Some(GithubPullRequestProblem::GithubSignIn));

    let during_cooldown = revoked_at + TimeDelta::seconds(10);
    let paused = GithubPullRequestRefresher::new(move || during_cooldown);
    assert!(
        !paused
            .tick(
                &workspace,
                None,
                &github("revoked-after-clock-rollback", Offline),
            )
            .unwrap()
    );

    let recovered_at = revoked_at - TimeDelta::minutes(1);
    let refresher = GithubPullRequestRefresher::new(move || recovered_at);
    assert!(refresher.tick(&workspace, None, &online).unwrap());
    let recovered = read(recovered_at, GithubPullRequestRead::Cached, &online);
    assert_eq!(recovered.problem, None);
    assert_eq!(recovered.observation.unwrap().last_checked_at, recovered_at);
}

fn pause_response(
    endpoint: &'static str,
    transport: impl HttpTransport,
) -> (impl HttpTransport, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (in_flight, started) = mpsc::channel();
    let (release, may_reply) = mpsc::channel();
    let may_reply = Mutex::new(may_reply);
    let blocked = move |request: &HttpRequest| {
        if request.url.ends_with(endpoint) {
            in_flight.send(()).unwrap();
            may_reply
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }
        transport.send(request, Duration::ZERO)
    };
    (blocked, started, release)
}

#[test]
fn a_delayed_401_returns_the_newer_verified_observation() {
    use chrono::{TimeDelta, Utc};

    use crate::pull_requests::GithubPullRequestRefresher;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let (transport, started, respond) = pause_response("/graphql", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return PrivatePullRequest.send(request, Duration::ZERO);
        }
        assert!(request.url.ends_with("/graphql"));
        Ok(HttpResponse {
            status: 401,
            ..Default::default()
        })
    });
    let old = github("delayed-pr-401", transport);
    let new = github("delayed-pr-401", PrivatePullRequest);
    let start = Utc::now();
    let read = |time, workspace: &Workspace, mode, connector| {
        GithubPullRequestRefresher::new(move || time)
            .read_ticket(workspace, &ticket.reference, mode, connector)
            .unwrap()
            .remove(0)
    };
    std::thread::scope(|scope| {
        let delayed = scope.spawn(|| {
            read(
                start,
                &Workspace::open(&path).unwrap(),
                GithubPullRequestRead::Refresh,
                &old,
            )
        });
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let newer = start - TimeDelta::minutes(1);
        let observed = read(newer, &workspace, GithubPullRequestRead::Refresh, &new);
        assert_eq!(
            observed.observation.as_ref().unwrap().last_checked_at,
            newer
        );
        respond.send(()).unwrap();
        let delayed = delayed.join().unwrap();
        let cached = read(newer, &workspace, GithubPullRequestRead::Cached, &new);
        for watch in [delayed, cached] {
            assert_eq!(watch.problem, None);
            assert_eq!(watch.observation, observed.observation);
            assert_eq!(watch.attempt_order, observed.attempt_order);
        }
    });
}

#[test]
fn newer_verification_supersedes_an_older_401_even_when_the_pr_read_is_paused() {
    use chrono::Utc;

    use crate::{GithubPullRequestProblem, pull_requests::GithubPullRequestRefresher};

    for revoke_before_verification in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("work.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let ticket = linked_ticket(&mut workspace);
        let (old_transport, old_started, respond_old) =
            pause_response("/user", |request: &HttpRequest| {
                assert!(request.url.ends_with("/user"));
                Ok(HttpResponse {
                    status: 401,
                    ..Default::default()
                })
            });
        let old = github("verification-order", old_transport);

        let (new_transport, new_started, respond_new) =
            pause_response("/user", |request: &HttpRequest| {
                if request.url.ends_with("/user") {
                    return PrivatePullRequest.send(request, Duration::ZERO);
                }
                assert!(request.url.ends_with("/graphql"));
                assert!(request.headers.iter().any(|(name, value)| {
                    name.eq_ignore_ascii_case("authorization") && value == "Bearer other"
                }));
                Ok(HttpResponse {
                    status: 429,
                    headers: [("retry-after".into(), "30".into())].into(),
                    ..Default::default()
                })
            });
        let new = GithubConnector::using_api(
            DEFAULT_API_URL.into(),
            Api::new(
                |_, login, _| Ok(Secret::new(login.unwrap_or("verification-order"))),
                new_transport,
            ),
        );
        let (other, _) = new.pull_request_credential(Some("other")).unwrap();
        assert!(
            other
                .read_pull_request(&crate::GithubPullRequest {
                    repository: "upstream/repo".into(),
                    number: 5,
                })
                .is_err()
        );

        let time = Utc::now();
        let read = |workspace: &Workspace, mode, connector| {
            GithubPullRequestRefresher::new(move || time)
                .read_ticket(workspace, &ticket.reference, mode, connector)
                .unwrap()
                .remove(0)
        };
        let warm = github("verification-order", PrivatePullRequest);
        let original = read(&workspace, GithubPullRequestRead::Refresh, &warm);
        assert!(original.observation.is_some());
        std::thread::scope(|scope| {
            let oldest = scope.spawn(|| {
                read(
                    &Workspace::open(&path).unwrap(),
                    GithubPullRequestRead::Refresh,
                    &old,
                )
            });
            old_started.recv_timeout(Duration::from_secs(10)).unwrap();
            let newest = scope.spawn(|| {
                read(
                    &Workspace::open(&path).unwrap(),
                    GithubPullRequestRead::Refresh,
                    &new,
                )
            });
            new_started.recv_timeout(Duration::from_secs(10)).unwrap();
            if revoke_before_verification {
                respond_old.send(()).unwrap();
                let revoked = oldest.join().unwrap();
                assert_eq!(
                    revoked.problem,
                    Some(GithubPullRequestProblem::GithubSignIn)
                );
                assert!(revoked.observation.is_none());
                respond_new.send(()).unwrap();
                let verified = newest.join().unwrap();
                assert!(matches!(
                    verified.problem,
                    Some(GithubPullRequestProblem::RateLimited { .. })
                ));
                assert_eq!(
                    read(&workspace, GithubPullRequestRead::Cached, &warm).problem,
                    None
                );
                assert!(
                    verified.observation.is_none(),
                    "the revocation invalidated the original read"
                );
            } else {
                respond_new.send(()).unwrap();
                let verified = newest.join().unwrap();
                assert!(matches!(
                    verified.problem,
                    Some(GithubPullRequestProblem::RateLimited { .. })
                ));
                assert_eq!(verified.observation, original.observation);
                respond_old.send(()).unwrap();
                let superseded = oldest.join().unwrap();
                assert_eq!(superseded.problem, None);
                assert_eq!(superseded.observation, original.observation);
            }
        });
        let cached = read(&workspace, GithubPullRequestRead::Cached, &warm);
        assert_eq!(cached.problem, None);
        assert_eq!(
            cached.observation,
            if revoke_before_verification {
                None
            } else {
                original.observation
            }
        );
    }
}

#[test]
fn an_in_flight_read_cannot_restore_a_revoked_observation() {
    use chrono::Utc;

    use crate::{GithubPullRequestProblem, pull_requests::GithubPullRequestRefresher};

    for recover_before_read_finishes in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("work.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let ticket = linked_ticket(&mut workspace);
        let other = workspace.create_ticket("Other pull request").unwrap();
        workspace
            .add_evidence(
                &other.reference,
                EvidenceInput {
                    kind: EvidenceKind::PullRequest,
                    name: "Other link".into(),
                    value: "https://github.com/upstream/repo/pull/6".into(),
                    editing_agent: None,
                },
            )
            .unwrap();

        let (transport, started, respond) = pause_response("/graphql", PrivatePullRequest);
        let old = github("revoking-pr-read", transport);
        let revoked = github("revoking-pr-read", |request: &HttpRequest| {
            assert!(request.url.ends_with("/user"));
            Ok(HttpResponse {
                status: 401,
                ..Default::default()
            })
        });
        let online = github("revoking-pr-read", PrivatePullRequest);
        let time = Utc::now();
        let read = |workspace: &Workspace, reference: &str, mode, connector| {
            GithubPullRequestRefresher::new(move || time)
                .read_ticket(workspace, reference, mode, connector)
                .unwrap()
                .remove(0)
        };
        std::thread::scope(|scope| {
            let old_read = scope.spawn(|| {
                read(
                    &Workspace::open(&path).unwrap(),
                    &ticket.reference,
                    GithubPullRequestRead::Refresh,
                    &old,
                )
            });
            started.recv_timeout(Duration::from_secs(10)).unwrap();
            let revocation = read(
                &workspace,
                &ticket.reference,
                GithubPullRequestRead::Refresh,
                &revoked,
            );
            assert_eq!(
                revocation.problem,
                Some(GithubPullRequestProblem::GithubSignIn)
            );
            if recover_before_read_finishes {
                let recovered = read(
                    &workspace,
                    &other.reference,
                    GithubPullRequestRead::Refresh,
                    &online,
                );
                assert!(recovered.observation.is_some());
            }
            respond.send(()).unwrap();
            let old_result = old_read.join().unwrap();
            let cached = read(
                &workspace,
                &ticket.reference,
                GithubPullRequestRead::Cached,
                &online,
            );
            let problem =
                (!recover_before_read_finishes).then_some(GithubPullRequestProblem::GithubSignIn);
            for watch in [old_result, cached] {
                assert!(watch.observation.is_none());
                assert_eq!(watch.problem, problem);
            }
        });
    }
}

#[test]
fn a_failed_pull_request_read_waits_for_the_normal_background_interval() {
    use std::sync::Arc;

    use chrono::Utc;

    use crate::GithubPullRequestProblem;

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let ticket = linked_ticket(&mut workspace);
    let started = Utc::now();
    let elapsed = Arc::new(AtomicUsize::new(0));
    let refresher = refresher_with_elapsed_clock(started, &elapsed);
    let online = github("pr-read-failure", PrivatePullRequest);
    let unavailable = github("pr-read-failure", |request: &HttpRequest| {
        if request.url.ends_with("/user") {
            return PrivatePullRequest.send(request, Duration::ZERO);
        }
        assert!(request.url.ends_with("/graphql"));
        Ok(HttpResponse {
            status: 503,
            ..Default::default()
        })
    });

    assert!(refresher.tick(&workspace, None, &online).unwrap());
    elapsed.store(300, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, None, &unavailable).unwrap());
    let failed = refresher
        .read_ticket(
            &workspace,
            &ticket.reference,
            GithubPullRequestRead::Cached,
            &online,
        )
        .unwrap()
        .remove(0);
    assert!(failed.observation.is_some());
    assert_eq!(
        failed.problem,
        Some(GithubPullRequestProblem::ReadUnavailable)
    );

    let paused = github("pr-read-failure", Offline);
    for seconds in [360, 599] {
        elapsed.store(seconds, Ordering::Relaxed);
        assert!(!refresher.tick(&workspace, None, &paused).unwrap());
    }
    elapsed.store(600, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, None, &online).unwrap());
}

#[test]
fn scheduled_account_verification_and_check_pages_share_a_monotonic_budget() {
    use std::sync::atomic::AtomicBool;

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
    let first = linked_ticket(&mut workspace);
    let second = workspace.create_ticket("Second pull request").unwrap();
    workspace
        .add_evidence(
            &second.reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Second pull request".into(),
                value: "https://github.com/upstream/repo/pull/6".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    let started = Utc::now();
    let rolled_back = started - TimeDelta::hours(1);
    let moved_back = Arc::new(AtomicBool::new(false));
    let wall_clock = Arc::clone(&moved_back);
    let elapsed = Arc::new(AtomicUsize::new(0));
    let budget_elapsed = Arc::clone(&elapsed);
    let budget_started = Instant::now();
    let refresher = GithubPullRequestRefresher::new(move || {
        if wall_clock.load(Ordering::Relaxed) {
            rolled_back
        } else {
            started
        }
    })
    .with_budget_clock(move || {
        budget_started + Duration::from_secs(budget_elapsed.load(Ordering::Relaxed) as u64)
    });
    let requests = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&requests);
    let provider = github("all-watch-requests-count", move |request: &HttpRequest| {
        calls.fetch_add(1, Ordering::Relaxed);
        if request.url.ends_with("/user") {
            return Ok(json_response(json!({"login": "reader", "id": 41})));
        }
        let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        let (id, before_another_page) = match body["variables"]["cursor"].as_str() {
            Some("page-2") => ("page-2", Some("page-3")),
            Some("page-3") => ("page-3", None),
            _ if body["variables"]["number"] == 5 => ("page-1", Some("page-2")),
            _ => return Ok(pull_request_response(Value::Null)),
        };
        let mut page = rollup(&[json!({
            "__typename": "StatusContext", "id": id, "context": id, "state": "SUCCESS"
        })]);
        page["contexts"]["totalCount"] = json!(3);
        if let Some(cursor) = before_another_page {
            page["contexts"]["pageInfo"] = json!({"hasNextPage": true, "endCursor": cursor});
        }
        if id == "page-1" {
            Ok(pull_request_response(
                json!({"oid": MERGE_SHA, "statusCheckRollup": page}),
            ))
        } else {
            Ok(json_response(json!({"data": {"node": page}})))
        }
    });

    assert!(
        refresher
            .tick(&workspace, Some(&first.reference), &provider)
            .unwrap()
    );
    assert_eq!(
        requests.load(Ordering::Relaxed),
        4,
        "verification and three pages"
    );
    moved_back.store(true, Ordering::Relaxed);
    elapsed.store(3, Ordering::Relaxed);
    assert!(!refresher.tick(&workspace, None, &provider).unwrap());
    assert_eq!(
        requests.load(Ordering::Relaxed),
        4,
        "avoid spending the only slot on verification"
    );
    elapsed.store(6, Ordering::Relaxed);
    assert!(refresher.tick(&workspace, None, &provider).unwrap());
    assert_eq!(
        requests.load(Ordering::Relaxed),
        6,
        "verify and fetch the second PR"
    );
    let second_watch = refresher
        .read_ticket(
            &workspace,
            &second.reference,
            GithubPullRequestRead::Cached,
            &provider,
        )
        .unwrap()
        .remove(0);
    assert_eq!(
        second_watch.observation.unwrap().last_checked_at,
        rolled_back
    );
}
