#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::Value;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const KEY: &str = "lin_api_planted_do_not_record";
const INITIALIZE: &str = "initialize";
const NOTIFY: &str = "notifications/initialized";
const LIST: &str = "tools/list";
const ACCOUNT: &str = "account";

#[tokio::test]
async fn checks_the_mcp_tool_inventory_and_projects_the_linear_account() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::Tools,
        Response::Viewer,
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, ACCOUNT]);
    let sign_in = result.unwrap();
    assert_eq!(sign_in.account.name, "Riley Hart");
    assert_eq!(sign_in.account.workspace, "Sunset Studio");
    assert_eq!(sign_in.tools[0].name, "list_issues");
    assert_eq!(sign_in.tools[0].kind, ToolKind::Read);
    assert_eq!(sign_in.tools[0].input, json!({"type": "object"}));
    assert_eq!(sign_in.tools[1].name, "new_tool");
    assert_eq!(sign_in.tools[1].kind, ToolKind::Change);
}

#[tokio::test]
async fn recognizes_only_the_reviewed_linear_list_names() {
    let view_schema = json!({
        "type": "object",
        "properties": {"view": {"oneOf": [{
            "type": "object",
            "properties": {"type": {"type": "string", "const": "All"}},
            "required": ["type"]
        }]}},
        "required": ["view"]
    });
    let (result, _) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::LinearLists(json!([
            {"name": "ListIssues", "inputSchema": view_schema},
            {"name": "ListProjects", "inputSchema": view_schema},
            {"name": "ListTeams", "inputSchema": {"type": "object"}},
            {"name": "list_teams", "inputSchema": {"type": "object"}},
            {"name": "ListUsers", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}},
            {"name": "CreateIssue", "inputSchema": {"type": "object"}}
        ])),
        Response::Viewer,
    ])
    .await;
    let tools = result.unwrap().tools;
    let reviewed: Vec<_> = tools
        .iter()
        .filter(|tool| tool.kind == ToolKind::Read)
        .map(|tool| tool.name.as_str())
        .collect();
    assert_eq!(
        reviewed,
        ["ListIssues", "ListProjects", "ListTeams", "list_teams"]
    );
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.name == "ListIssues")
            .unwrap()
            .input,
        view_schema
    );
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.name == "ListProjects")
            .unwrap()
            .input,
        view_schema
    );
}

#[tokio::test]
async fn a_refused_key_is_not_replayed_and_the_refusal_omits_the_echoed_key() {
    let (result, requests) = fixture(&[Response::Status("401 Unauthorized", KEY)]).await;
    assert_eq!(requests, [INITIALIZE]);
    assert_eq!(result, Err(SignInError::Refused));
    assert!(!result.unwrap_err().to_string().contains(KEY));
}

#[tokio::test]
async fn a_rate_limit_or_malformed_reply_does_not_complete_sign_in() {
    for (response, expected) in [
        (
            Response::Status("429 Too Many Requests", KEY),
            SignInError::RateLimited,
        ),
        (
            Response::Status("200 OK", "<html>unavailable</html>"),
            SignInError::UnexpectedReply,
        ),
    ] {
        let (result, requests) =
            fixture(&[Response::Initialize, Response::Initialized, response]).await;
        assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
        assert_eq!(result, Err(expected));
    }
}

#[tokio::test]
async fn an_account_response_can_refuse_a_key_after_mcp_discovery() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::Tools,
        Response::ViewerRefused,
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, ACCOUNT]);
    assert_eq!(result, Err(SignInError::Refused));
}

#[tokio::test]
async fn a_redirect_does_not_forward_the_key() {
    let (result, requests) = fixture(&[Response::Redirect]).await;
    assert_eq!(result, Err(SignInError::UnexpectedReply));
    assert_eq!(requests, [INITIALIZE]);
}

#[tokio::test]
async fn an_interrupted_tool_response_does_not_reconnect_its_sse_stream() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::InterruptedStream,
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
    assert_eq!(result, Err(SignInError::UnexpectedReply));
}

#[tokio::test]
async fn tool_discovery_continues_past_sixteen_pages() {
    let mut responses = vec![Response::Initialize, Response::Initialized];
    responses.extend((0..17).map(|index| Response::ToolPage {
        first: index,
        count: 1,
        has_more: index < 16,
    }));
    responses.push(Response::Viewer);
    let (result, requests) = fixture(&responses).await;
    assert_eq!(requests.iter().filter(|method| *method == LIST).count(), 17);
    assert_eq!(result.unwrap().tools.len(), 17);
}

#[tokio::test]
async fn a_tool_inventory_over_the_limit_fails_before_account_verification() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::ToolPage {
            first: 0,
            count: 2049,
            has_more: true,
        },
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
    assert_eq!(result, Err(SignInError::UnexpectedReply));
}

#[tokio::test]
async fn a_cursor_after_the_hundredth_page_stops_discovery() {
    let mut responses = vec![Response::Initialize, Response::Initialized];
    responses.extend((0..100).map(|index| Response::ToolPage {
        first: index,
        count: 1,
        has_more: true,
    }));
    let (result, requests) = fixture(&responses).await;
    assert_eq!(requests.len(), 102);
    assert_eq!(
        requests.iter().filter(|method| *method == LIST).count(),
        100
    );
    assert_eq!(result, Err(SignInError::UnexpectedReply));
}

#[tokio::test]
async fn notion_projects_its_verified_workspace_and_only_offers_reviewed_tools() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::NotionTools(
                json!({"type":"object", "properties":{"skill":{"type":"string"}}}),
            ),
            Response::NotionAccount,
        ],
        async |mcp, _, key| crate::notion::verify(mcp, key).await,
    )
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
    let sign_in = result.unwrap();
    assert_eq!(sign_in.account.name, "Sample Person");
    assert_eq!(sign_in.account.workspace, "Sample Notion Workspace");
    assert_eq!(
        sign_in
            .tools
            .iter()
            .filter(|tool| ticketd_core::connector_setup::notion_tool(&tool.name).is_some())
            .map(|tool| (tool.name.as_str(), tool.kind))
            .collect::<Vec<_>>(),
        [
            ("notion-create-comment", ToolKind::Send),
            ("notion-search", ToolKind::Read)
        ]
    );
    assert_eq!(
        sign_in
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        [
            "notion-create-comment",
            "notion-get-async-task",
            "notion-search"
        ]
    );
    assert!(
        !serde_json::to_string(&sign_in)
            .unwrap()
            .contains("sample@example.test")
    );
}

#[tokio::test]
async fn notion_does_not_call_an_identity_tool_that_rejects_empty_input() {
    for schema in [
        json!({"type":"object","required":["workspace"]}),
        json!({"type":"object","minProperties":1}),
        json!({"type":"object","properties":{"skill":"malformed"}}),
    ] {
        let (result, requests) = fixture_with(
            &[
                Response::Initialize,
                Response::Initialized,
                Response::NotionTools(schema),
            ],
            async |mcp, _, key| crate::notion::verify(mcp, key).await,
        )
        .await;
        assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
        assert_eq!(result, Err(SignInError::UnexpectedReply));
    }
}

#[tokio::test]
async fn notion_does_not_repeat_an_identity_call_that_requests_input() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::NotionTools(json!({"type":"object"})),
            Response::NotionIdentityInput,
        ],
        async |mcp, _, key| crate::notion::verify(mcp, key).await,
    )
    .await;
    assert_eq!(result, Err(SignInError::UnexpectedReply));
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
}

#[tokio::test]
async fn atlassian_checks_sites_before_identity_and_excludes_unreviewed_tools() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::AtlassianTools,
            Response::AtlassianRead("getAccessibleAtlassianResources", r#"[{"id":"2a962466-22df-4b8d-a96e-cc6b91d74cde","url":"https://mori.atlassian.net"}]"#),
            Response::AtlassianRead("atlassianUserInfo", r#"{"account_id":"sample-id","name":"Sample Person","email":"sample@example.test"}"#),
        ],
        async |mcp, _, key| crate::atlassian::verify(mcp, key).await,
    )
    .await;
    assert_eq!(
        requests,
        [INITIALIZE, NOTIFY, LIST, "tools/call", "tools/call"]
    );
    let checked = result.unwrap();
    assert_eq!(checked.account.name, "Sample Person");
    assert_eq!(checked.account.workspace, "mori.atlassian.net");
    assert_eq!(
        checked
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        [
            "getAccessibleAtlassianResources",
            "getConfluenceContent",
            "getJiraIssue"
        ]
    );
    assert!(
        !serde_json::to_string(&checked)
            .unwrap()
            .contains("sample@example.test")
    );
}

#[tokio::test]
async fn atlassian_accepts_the_current_site_and_account_responses_without_a_display_name() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::AtlassianTools,
            Response::AtlassianRead("getAccessibleAtlassianResources", r#"{"data":{"resources":[{"cloudId":"2a962466-22df-4b8d-a96e-cc6b91d74cde","url":"https://mori.atlassian.net","products":[{"id":"jira","access":["read","search"]},{"id":"confluence","access":["read"]}]}]}}"#),
            Response::AtlassianRead("atlassianUserInfo", r#"{"data":{"accountId":"sample-id"}}"#),
        ],
        async |mcp, _, key| crate::atlassian::verify(mcp, key).await,
    ).await;
    assert_eq!(
        requests,
        [INITIALIZE, NOTIFY, LIST, "tools/call", "tools/call"]
    );
    let account = result.unwrap().account;
    assert_eq!(account.id, "sample-id");
    assert_eq!(account.name, "Atlassian account");
    assert_eq!(account.workspace, "mori.atlassian.net");
}

#[tokio::test]
async fn atlassian_organization_denial_fails_sign_in_before_requesting_identity() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::AtlassianTools,
            Response::AtlassianRead("getAccessibleAtlassianResources", r#"{"error":{"code":"organization_policy_denied","message":"Private explanation"}}"#),
        ],
        async |mcp, _, key| crate::atlassian::verify(mcp, key).await,
    )
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
    assert_eq!(result, Err(SignInError::AdministratorApproval));
}

#[derive(Clone)]
enum Response {
    Initialize,
    Initialized,
    Tools,
    LinearLists(Value),
    ToolPage {
        first: usize,
        count: usize,
        has_more: bool,
    },
    InterruptedStream,
    Viewer,
    ViewerRefused,
    NotionTools(Value),
    NotionAccount,
    NotionIdentityInput,
    AtlassianTools,
    AtlassianRead(&'static str, &'static str),
    Status(&'static str, &'static str),
    Redirect,
}

async fn fixture(responses: &[Response]) -> (Result<SignIn, SignInError>, Vec<String>) {
    fixture_with(responses, check).await
}

async fn fixture_with(
    responses: &[Response],
    verify: impl AsyncFnOnce(&str, &str, &str) -> Result<SignIn, SignInError>,
) -> (Result<SignIn, SignInError>, Vec<String>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let responses = responses.to_vec();
    let (finished, completion) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let mut methods = vec![];
        let mut completion = completion;
        for response in responses {
            let (mut socket, _) = tokio::select! {
                biased;
                request = listener.accept() => request.unwrap(),
                _ = &mut completion => return methods,
            };
            let (headers, request) = read_http(&mut socket).await;
            let is_mcp = headers.starts_with("POST /mcp ");
            let expected = if is_mcp {
                format!("Bearer {KEY}")
            } else {
                KEY.into()
            };
            assert!(
                headers
                    .lines()
                    .any(|line| line.split_once(": ").is_some_and(|(name, value)| {
                        name.eq_ignore_ascii_case("authorization") && value == expected
                    })),
                "expected the fixture's authorization header",
            );
            let method = request["method"].as_str().unwrap_or(ACCOUNT);
            methods.push(method.to_owned());
            let id = &request["id"];
            let rpc = |result| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
            let (status, content, extra, body) = match response {
                Response::Initialize => {
                    assert_eq!(request["params"]["protocolVersion"], "2025-11-25");
                    assert_eq!(request["params"]["capabilities"], json!({}));
                    (
                        "200 OK",
                        "application/json",
                        String::new(),
                        rpc(json!({
                            "protocolVersion": "2025-11-25",
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": "linear-fixture", "version": "1"}
                        })),
                    )
                }
                Response::Initialized => (
                    "202 Accepted",
                    "application/json",
                    String::new(),
                    String::new(),
                ),
                Response::NotionTools(identity_schema) => {
                    let names = ["notion-search", "notion-create-comment", "notion-get-self",
                        "notion-delete-pages", "notion-get-async-task", "notion-connector-search"];
                    (
                        "200 OK",
                        "application/json",
                        String::new(),
                        rpc(json!({
                            "tools": names.into_iter().map(|name| json!({
                                "name": name, "inputSchema": if name == "notion-get-self" {
                                    identity_schema.clone()
                                } else {
                                    json!({"type": "object"})
                                }
                            })).collect::<Vec<_>>()
                        })),
                    )
                }
                Response::NotionAccount => {
                    assert_eq!(request["params"]["name"], "notion-get-self");
                    assert_eq!(request["params"]["arguments"], json!({}));
                    (
                        "200 OK",
                        "application/json",
                        String::new(),
                        rpc(json!({"content": [{"type": "text", "text": json!({
                            "workspace": {"id": "workspace-id", "name": "Sample Notion Workspace"},
                            "user": {"id": "user-id", "type": "person", "name": "Sample Person", "email": "sample@example.test"}
                        }).to_string()}]})),
                    )
                }
                Response::NotionIdentityInput => {
                    assert_eq!(request["params"]["name"], "notion-get-self");
                    (
                        "200 OK",
                        "application/json",
                        String::new(),
                        rpc(json!({"resultType":"input_required","requestState":"fixture-state"})),
                    )
                }
                Response::AtlassianTools => {
                    let site = json!({"type":"string"});
                    let schema = |target: &str| json!({"type":"object","properties":{"cloudId":site,(target):{"type":"string"}}});
                    ("200 OK", "application/json", String::new(), rpc(json!({"tools":[
                        {"name":"getAccessibleAtlassianResources","inputSchema":{"type":"object"}},
                        {"name":"atlassianUserInfo","inputSchema":{"type":"object"}},
                        {"name":"getJiraIssue","inputSchema":schema("issueIdOrKey")},
                        {"name":"getConfluenceContent","inputSchema":schema("pageId")},
                        {"name":"updateConfluenceContent","inputSchema":{"type":"object","properties":{"cloudId":site,"pageId":site,"body":site}}},
                        {"name":"executeWrite","inputSchema":{"type":"object"}},
                        {"name":"enrichedSearch","inputSchema":{"type":"object"}},
                        {"name":"deleteJiraIssue","inputSchema":{"type":"object"}}
                    ]})))
                }
                Response::AtlassianRead(tool, text) => {
                    assert_eq!(request["params"]["name"], tool);
                    assert_eq!(request["params"]["arguments"], json!({}));
                    (
                        "200 OK",
                        "application/json",
                        String::new(),
                        rpc(json!({
                            "isError":text.contains("organization_policy_denied"),
                            "content":[{"type":"text","text":text}]
                        })),
                    )
                }
                Response::Tools => (
                    "200 OK",
                    "application/json",
                    String::new(),
                    rpc(json!({
                        "tools": [
                            {"name": "new_tool", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}},
                            {"name": "list_issues", "inputSchema": {"type": "object"}}
                        ]
                    })),
                ),
                Response::LinearLists(tools) => (
                    "200 OK",
                    "application/json",
                    String::new(),
                    rpc(json!({"tools": tools})),
                ),
                Response::ToolPage { first, count, has_more } => {
                    if first == 0 {
                        assert!(request["params"]["cursor"].is_null());
                    } else {
                        assert_eq!(request["params"]["cursor"], first.to_string());
                    }
                    let tools = (first..first + count)
                        .map(|index| json!({"name": format!("tool_{index}"), "inputSchema": {"type": "object"}}))
                        .collect::<Vec<_>>();
                    let mut result = json!({ "tools": tools });
                    if has_more {
                        result["nextCursor"] = json!((first + count).to_string());
                    }
                    ("200 OK", "application/json", String::new(), rpc(result))
                }
                Response::InterruptedStream => (
                    "200 OK",
                    "text/event-stream",
                    String::new(),
                    concat!(
                        "id: interrupted\n",
                        "retry: 1\n",
                        "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/message\",\"params\":{\"level\":\"info\",\"data\":\"working\"}}\n\n",
                    ).to_owned(),
                ),
                Response::Viewer => (
                    "200 OK",
                    "application/json",
                    String::new(),
                    json!({
                        "data": {
                            "viewer": {"id": "viewer-id", "displayName": "Riley Hart"},
                            "organization": {"id": "workspace-id", "name": "Sunset Studio"}
                        }
                    })
                    .to_string(),
                ),
                Response::ViewerRefused => (
                    "400 Bad Request", "application/json", String::new(), json!({
                        "errors": [{"message": KEY, "extensions": {"type": "authentication error"}}],
                        "data": null
                    }).to_string()
                ),
                Response::Status(status, body) => {
                    (status, "text/plain", String::new(), body.to_owned())
                }
                Response::Redirect => (
                    "307 Temporary Redirect",
                    "text/plain",
                    format!("Location: http://{address}/elsewhere\r\n"),
                    String::new(),
                ),
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {content}\r\n{extra}Content-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
        // Wait for the client's real completion and record any extra request first.
        tokio::select! {
            biased;
            request = listener.accept() => {
                let (mut socket, _) = request.unwrap();
                let (headers, _) = read_http(&mut socket).await;
                methods.push(headers.lines().next().unwrap().to_owned());
                socket.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").await.unwrap();
            },
            _ = &mut completion => {},
        }
        methods
    });
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        verify(
            &format!("http://{address}/mcp"),
            &format!("http://{address}/graphql"),
            KEY,
        ),
    )
    .await
    .unwrap();
    let _ = finished.send(());
    let requests = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    (result, requests)
}

async fn read_http(socket: &mut TcpStream) -> (String, Value) {
    let mut buffer = Vec::new();
    let end = loop {
        let mut chunk = [0; 1024];
        let read = socket.read(&mut chunk).await.unwrap();
        assert!(read > 0, "request ended before headers");
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(end) = buffer.windows(4).position(|part| part == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let headers = String::from_utf8(buffer[..end].to_vec()).unwrap();
    let size: usize = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.parse().unwrap())
        })
        .unwrap_or(0);
    if size == 0 {
        return (headers, Value::Null);
    }
    while buffer.len() < end + size {
        let mut chunk = [0; 1024];
        let read = socket.read(&mut chunk).await.unwrap();
        assert!(read > 0, "request ended before body");
        buffer.extend_from_slice(&chunk[..read]);
    }
    (
        headers,
        serde_json::from_slice(&buffer[end..end + size]).unwrap(),
    )
}
