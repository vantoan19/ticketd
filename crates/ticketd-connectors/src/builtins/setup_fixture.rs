#![allow(clippy::unwrap_used)]

use crate::{SignIn, SignInError};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

pub(super) const KEY: &str = "lin_api_planted_do_not_record";
pub(super) const INITIALIZE: &str = "initialize";
pub(super) const NOTIFY: &str = "notifications/initialized";
pub(super) const LIST: &str = "tools/list";
pub(super) const ACCOUNT: &str = "account";

#[derive(Clone)]
pub(super) enum Response {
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

pub(super) async fn fixture_with(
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
