use std::time::Duration;

use serde_json::json;

use super::{
    DEFAULT_API_URL, GithubConnector, HttpRequest, HttpResponse,
    api::Api,
    credentials::Secret,
    transport::{HttpTransport, TransportError},
};
use crate::{
    EvidenceInput, EvidenceKind, GithubPullRequestRead, GithubPullRequestState, SyncKind, Workspace,
};

struct PrivatePullRequest;

impl HttpTransport for PrivatePullRequest {
    fn send(&self, request: &HttpRequest, _: Duration) -> Result<HttpResponse, TransportError> {
        let body = match request.url.strip_prefix(DEFAULT_API_URL).unwrap() {
            "/user" => json!({"login": "reader", "id": 41}),
            "/repos/upstream/repo/pulls/5" => json!({
                "title": "Provider-only private title",
                "state": "open",
                "draft": true,
                "merged": false,
                "merged_at": null,
                "closed_at": null,
                "head": {"repo": {"full_name": "contributor/fork"}}
            }),
            _ => panic!("unexpected request {}", request.url),
        };
        Ok(HttpResponse {
            status: 200,
            body: serde_json::to_vec(&body).unwrap(),
            ..Default::default()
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
            if request.url.ends_with("/pulls/5") {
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
