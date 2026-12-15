#![allow(
    clippy::unwrap_used,
    reason = "fixture setup must succeed before assertions"
)]

use std::{
    fs,
    io::ErrorKind,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Value, json};
use ticketd_core::{EvidenceInput, EvidenceKind, Workspace};

const PR_URL: &str = "https://github.com/Upstream/Repo/pull/5";
const FIXTURE_CREDENTIAL: &str = "pr-context-fixture";

fn add_pull_request(workspace: &mut Workspace, reference: &str, url: &str) {
    workspace
        .record_evidence(
            reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Review".into(),
                value: url.into(),
                editing_agent: None,
            },
            true,
        )
        .unwrap();
}

fn credential_fixture(workspace: &Path) -> PathBuf {
    // Context only needs gh's local token lookup. Keep the cross-process
    // command under test without depending on the installed gh starting on time.
    let dir = workspace.with_extension("gh-fixture");
    let executable = dir.join(format!("gh{}", std::env::consts::EXE_SUFFIX));
    if !executable.is_file() {
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("gh.rs");
        fs::write(
            &source,
            r#"
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    assert_eq!(args, ["auth", "token", "--hostname", "github.com"]);
    let request = std::env::var_os("TICKETD_GH_FIXTURE_REQUEST").unwrap();
    std::fs::write(request, args.join("\n")).unwrap();
    println!("{}", std::env::var("GH_TOKEN").unwrap());
}
"#,
        )
        .unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let output = Command::new(rustc)
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "could not build the GitHub credential fixture: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    dir
}

fn context(path: &Path, credential: &str, args: &[&str]) -> Value {
    let fixture = credential_fixture(path);
    let request = fixture.join("request");
    if request.is_file() {
        fs::remove_file(&request).unwrap();
    }
    let proxy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    proxy.set_nonblocking(true).unwrap();
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .arg("context")
        .args(args)
        .current_dir(&fixture)
        .env("PATH", &fixture)
        .env("TICKETD_GH_FIXTURE_REQUEST", &request)
        .env("TICKETD_TEST_WORKSPACE", path)
        .env("GH_CONFIG_DIR", path.with_extension("gh"))
        .env("GH_TOKEN", credential)
        .env_remove("GH_HOST")
        .env("HTTPS_PROXY", &proxy_url)
        .env("https_proxy", &proxy_url)
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .output()
        .unwrap();
    assert!(
        matches!(proxy.accept(), Err(error) if error.kind() == ErrorKind::WouldBlock),
        "cached context contacted GitHub"
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if args.contains(&"--pull-requests") {
        assert_eq!(
            fs::read_to_string(&request).unwrap(),
            "auth\ntoken\n--hostname\ngithub.com"
        );
    } else {
        assert!(!request.exists(), "unselected context invoked GitHub CLI");
    }
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn pull_request_context_is_opt_in_and_keeps_authored_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Ship").unwrap();
    add_pull_request(&mut workspace, &ticket.reference, PR_URL);

    let baseline = context(
        &path,
        FIXTURE_CREDENTIAL,
        &[&ticket.reference, "--evidence"],
    );
    assert!(baseline.get("pull_requests").is_none());
    assert_eq!(baseline["evidence"]["items"][0]["value"]["text"], PR_URL);
    let mut selected = context(
        &path,
        FIXTURE_CREDENTIAL,
        &[&ticket.reference, "--evidence", "--pull-requests"],
    );
    let scope = selected
        .as_object_mut()
        .unwrap()
        .remove("pull_requests")
        .unwrap();
    assert_eq!(selected, baseline);
    assert_eq!(
        scope,
        json!({"items": [{
            "key": {"repository": {"text": "upstream/repo", "truncated": false}, "number": 5},
            "freshness": "missing",
            "observation": null,
            "problem": null,
            "login": null
        }], "next_offset": null})
    );
    assert!(
        !path
            .with_file_name("workspace.sqlite3.pull-requests")
            .exists(),
        "reading cached context created a device cache"
    );
}

#[test]
fn pull_request_context_matches_the_device_cache_for_the_selected_account() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Ship").unwrap();
    for number in [5, 6, 7] {
        add_pull_request(
            &mut workspace,
            &ticket.reference,
            &format!("https://github.com/upstream/repo/pull/{number}"),
        );
    }
    let before = workspace
        .refresh_pull_requests_with_fixture(&ticket.reference, FIXTURE_CREDENTIAL, |url, body| {
            provider_reply(url, body, false)
        })
        .unwrap();
    let refreshed = workspace
        .refresh_pull_requests_with_fixture(&ticket.reference, FIXTURE_CREDENTIAL, |url, body| {
            provider_reply(url, body, true)
        })
        .unwrap();

    let scope = [&ticket.reference, "--pull-requests"];
    let result = context(&path, FIXTURE_CREDENTIAL, &scope);
    let items = result["pull_requests"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    for (number, freshness, watch) in [(5, "stale", &before), (7, "current", &refreshed)] {
        let observed = watch
            .iter()
            .find(|watch| watch.key.number == number)
            .unwrap();
        let cli = items
            .iter()
            .find(|item| item["key"]["number"] == number)
            .unwrap();
        assert_eq!(cli["freshness"], freshness);
        let cached = serde_json::to_value(observed.observation.as_ref().unwrap()).unwrap();
        assert_eq!(
            cli["observation"]["last_checked_at"],
            cached["last_checked_at"]
        );
        assert_eq!(cli["observation"]["title"]["text"], cached["title"]);
        assert_eq!(cli["login"], json!({"text": "reader", "truncated": false}));
        assert!(cli["observation"]["checks"].get("items").is_none());
        assert_eq!(cli["observation"]["state"], "open");
        assert_eq!(
            cli["observation"]["review"]["decision"],
            "changes_requested"
        );
        assert_eq!(cli["observation"]["checks"]["status"], "passed");
        assert_eq!(
            cli["observation"]["checks"]["revision"],
            json!({"sha": TEST_MERGE_SHA, "source": "test_merge"})
        );
    }
    let stale = items
        .iter()
        .find(|item| item["key"]["number"] == 5)
        .unwrap();
    assert_eq!(stale["problem"]["kind"], "read_unavailable");
    let inaccessible = items
        .iter()
        .find(|item| item["key"]["number"] == 6)
        .unwrap();
    assert_eq!(inaccessible["freshness"], "unavailable");
    assert_eq!(inaccessible["problem"]["kind"], "access_denied");
    assert!(inaccessible["observation"].is_null());

    let changed = context(&path, "different-fixture-credential", &scope);
    let items = changed["pull_requests"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    for item in items {
        assert_eq!(item["freshness"], "missing");
        assert!(item["observation"].is_null());
        assert!(item["problem"].is_null());
        assert!(item["login"].is_null());
    }
}

#[test]
fn cached_context_reports_a_revoked_credential_after_the_refresh_process_exits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Ship").unwrap();
    add_pull_request(&mut workspace, &ticket.reference, PR_URL);
    workspace
        .refresh_pull_requests_with_fixture(&ticket.reference, FIXTURE_CREDENTIAL, |url, body| {
            provider_reply(url, body, false)
        })
        .unwrap();
    workspace
        .refresh_pull_requests_with_fixture(&ticket.reference, FIXTURE_CREDENTIAL, |url, _| {
            assert_eq!(url, "https://api.github.com/user");
            (401, json!({"message": "Bad credentials"}))
        })
        .unwrap();

    let result = context(
        &path,
        FIXTURE_CREDENTIAL,
        &[&ticket.reference, "--pull-requests"],
    );
    let item = &result["pull_requests"]["items"][0];
    assert_eq!(item["freshness"], "unavailable");
    assert_eq!(item["problem"]["kind"], "github_sign_in");
    assert!(item["observation"].is_null());
}

const HEAD_SHA: &str = "a111111111111111111111111111111111111111";
const TEST_MERGE_SHA: &str = "b222222222222222222222222222222222222222";

fn provider_reply(url: &str, body: Option<&[u8]>, refreshed: bool) -> (u16, Value) {
    if url == "https://api.github.com/user" {
        return (200, json!({"login": "reader", "id": 41}));
    }
    assert_eq!(url, "https://api.github.com/graphql");
    let body: Value = serde_json::from_slice(body.unwrap()).unwrap();
    let number = body["variables"]["number"].as_u64().unwrap();
    assert!(
        (5..=7).contains(&number),
        "unexpected pull request query {body}"
    );
    match (refreshed, number) {
        (true, 5) => return (422, json!({"message": "Failed to read pull request"})),
        (true, 6) => return (404, json!({"message": "Not Found"})),
        _ => {}
    }
    (
        200,
        json!({"data": {"repository": {"pullRequest": {
            "title": "Private review",
            "state": "OPEN",
            "isDraft": false,
            "reviewDecision": "CHANGES_REQUESTED",
            "headRefOid": HEAD_SHA,
            "mergeable": "MERGEABLE",
            "potentialMergeCommit": {
                "oid": TEST_MERGE_SHA,
                "statusCheckRollup": {"id": "rollup", "contexts": {
                    "totalCount": 1,
                    "nodes": [{
                        "__typename": "CheckRun", "id": "done", "name": "Build",
                        "status": "COMPLETED", "conclusion": "SUCCESS"
                    }],
                    "pageInfo": {"hasNextPage": false, "endCursor": null}
                }}
            }
        }}}}),
    )
}
