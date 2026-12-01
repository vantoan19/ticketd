//! Authored PR evidence follows the ticket through Workspace sync.
#![allow(
    clippy::unwrap_used,
    reason = "fixture setup must succeed before assertions"
)]

use serde_json::{Value, json};
use ticketd_core::{
    EvidenceInput, EvidenceKind, GithubPullRequestCheckStatus, GithubPullRequestProblem,
    GithubPullRequestState, Status, TicketPatch, WorkspaceEventType,
    sync::remote::{RemoteKey, RemoteKind},
};

#[path = "support/sync_desks.rs"]
mod sync_desks;
use sync_desks::Devices;

#[test]
fn linked_pull_request_syncs_as_evidence_and_each_desktop_observes_it_independently() {
    const URL: &str = "https://github.com/upstream/repo/pull/5";
    const FIRST_TITLE: &str = "Provider-only PR title on the first desktop";
    const FIRST_LOGIN: &str = "first-reader";
    const FIRST_CREDENTIAL: &str = "first-fixture-credential";
    const SECOND_TITLE: &str = "Provider-only PR title on the second desktop";

    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let first = &mut devices.workspaces[0];
    let ticket = first.create_ticket("Ship feature").unwrap();
    let reference = &ticket.reference;
    for (kind, name, value) in [
        (EvidenceKind::PullRequest, "Authored review link", URL),
        (EvidenceKind::Verification, "Local smoke", "Passed"),
    ] {
        first
            .add_evidence(
                reference,
                EvidenceInput {
                    kind,
                    name: name.into(),
                    value: value.into(),
                    editing_agent: Some("qa".into()),
                },
            )
            .unwrap();
    }
    first.set_following(reference, true).unwrap();
    assert!(first.github_repositories().unwrap().is_empty());
    // One ticket with two authored evidence records, each with its own origin file.
    assert_eq!(devices.sync(0).uploaded, 3);

    let first = &devices.workspaces[0];
    let before = first.show_ticket(reference).unwrap();
    let history = first.ticket_history(reference).unwrap();
    let event_head = first.workspace_event_head().unwrap();
    let inbox = first.inbox_attention().unwrap();
    let mut evidence = first.evidence(reference, 100, 0).unwrap();
    let watch = first
        .refresh_pull_requests_with_fixture(reference, FIRST_CREDENTIAL, |url, body| {
            provider_reply(url, body, FIRST_LOGIN, 41, FIRST_TITLE, "OPEN")
        })
        .unwrap();
    let observed = watch[0].observation.as_ref().unwrap();
    assert_eq!(observed.title, FIRST_TITLE);
    assert_eq!(observed.state, GithubPullRequestState::Open);
    assert_eq!(
        observed.checks.as_ref().unwrap().status,
        GithubPullRequestCheckStatus::Failed
    );
    assert_eq!(first.show_ticket(reference).unwrap(), before);
    assert_eq!(first.ticket_history(reference).unwrap(), history);
    assert_eq!(first.workspace_events_after(event_head, 100).unwrap(), []);
    assert_eq!(first.inbox_attention().unwrap(), inbox);

    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let (version, bytes) = devices.desks.file(&key);
    let payload = String::from_utf8(bytes).unwrap();
    assert!(payload.contains(URL));
    for local in [FIRST_TITLE, FIRST_LOGIN, FIRST_CREDENTIAL, HEAD_SHA] {
        assert!(
            !payload.contains(local),
            "device-local data in sync file: {local}"
        );
    }
    assert_eq!(devices.sync(0).uploaded, 0);
    assert_eq!(devices.sync(1).uploaded, 0);
    let second = &devices.workspaces[1];
    let mut synced_evidence = second.evidence(reference, 100, 0).unwrap();
    evidence.sort_by(|first, second| first.id.cmp(&second.id));
    synced_evidence.sort_by(|first, second| first.id.cmp(&second.id));
    assert_eq!(synced_evidence, evidence);
    assert!(second.is_following(reference).unwrap());

    let missing = second
        .refresh_pull_requests_with_fixture(reference, FIRST_CREDENTIAL, |url, _| {
            if url == "https://api.github.com/user" {
                return (200, json!({"login": FIRST_LOGIN, "id": 41}));
            }
            assert_eq!(url, "https://api.github.com/graphql");
            (422, json!({"message": "PR temporarily unavailable"}))
        })
        .unwrap();
    assert!(missing[0].observation.is_none());
    assert_eq!(
        missing[0].problem,
        Some(GithubPullRequestProblem::ReadUnavailable)
    );
    let second_watch = second
        .refresh_pull_requests_with_fixture(reference, "second-fixture-credential", |url, body| {
            provider_reply(url, body, "second-reader", 42, SECOND_TITLE, "MERGED")
        })
        .unwrap();
    let second_observed = second_watch[0].observation.as_ref().unwrap();
    assert_eq!(second_observed.title, SECOND_TITLE);
    assert_eq!(second_observed.state, GithubPullRequestState::Merged);
    assert!(second_observed.ended_at.is_some());
    assert_eq!(second.show_ticket(reference).unwrap().status, Status::Todo);
    assert_eq!(devices.sync(1).uploaded, 0);
    assert_eq!(devices.desks.file(&key).0, version);

    let first = &mut devices.workspaces[0];
    first
        .change_ticket(
            reference,
            TicketPatch {
                status: Some(Status::InProgress),
                editing_agent: Some("qa".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        first
            .ticket_history(reference)
            .unwrap()
            .last()
            .unwrap()
            .to_value,
        "In progress"
    );
    assert!(
        first
            .workspace_events_after(event_head, 100)
            .unwrap()
            .iter()
            .any(|event| { event.kind == WorkspaceEventType::TicketStatusChanged })
    );
    let inbox = first.inbox_attention().unwrap();
    assert_eq!(inbox.entries.len(), 1);
    assert_eq!(inbox.entries[0].entry.to_value, "In progress");
}

const HEAD_SHA: &str = "a111111111111111111111111111111111111111";

fn provider_reply(
    url: &str,
    body: Option<&[u8]>,
    login: &str,
    id: u64,
    title: &str,
    state: &str,
) -> (u16, Value) {
    if url == "https://api.github.com/user" {
        return (200, json!({"login": login, "id": id}));
    }
    assert_eq!(url, "https://api.github.com/graphql");
    let body: Value = serde_json::from_slice(body.unwrap()).unwrap();
    assert_eq!(
        body["variables"],
        json!({"owner": "upstream", "name": "repo", "number": 5})
    );
    (
        200,
        json!({"data": {"repository": {"pullRequest": {
            "title": title,
            "state": state,
            "isDraft": false,
            "mergedAt": "2026-11-29T10:00:00Z",
            "headRefOid": HEAD_SHA,
            "potentialMergeCommit": null,
            "commits": {"nodes": [{"commit": {
                "oid": HEAD_SHA,
                "statusCheckRollup": {"id": "rollup", "contexts": {
                    "totalCount": 1,
                    "nodes": [{"__typename": "StatusContext", "id": "ci", "context": "Build", "state": "FAILURE"}],
                    "pageInfo": {"hasNextPage": false, "endCursor": null}
                }}
            }}]}
        }}}}),
    )
}
