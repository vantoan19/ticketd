#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Map, json};
use ticketd_core::{
    ChatItem, ChatObservation, NewChat, Workspace, WorkspaceSession,
    app_channel::{AppCommand, AppReply},
    connector_calls::{CallPage, CallState, CallStep, ConnectorAction, ReadRecovery, STEP_RECORD},
    connector_setup::{BrowserClientAuth, BrowserGrant, PluginConnectorId, PluginConnectorStatus},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Notify,
};

use super::*;
use crate::{
    ToolShape,
    reads::{ReadAdmission, ReadBroker, ReadCaller},
};

const KEY: &str = "lin_api_planted_fixture_key";
const ROTATED: &str = "rotated_planted_fixture_access";
const REFRESH: &str = "planted_fixture_refresh";

#[derive(Default)]
struct Service {
    mode: AtomicUsize,
    requested: AtomicUsize,
    called: AtomicUsize,
    refreshed: AtomicUsize,
    entered: Notify,
    release: Notify,
}

const CHANGED: usize = 1;
const ECHO: usize = 2;
const LIMIT: usize = 3;
const RENEW: usize = 4;
const HANG: usize = 5;
const EXPIRED: usize = 6;
const PAGINATED: usize = 7;

struct Fixture {
    _directory: tempfile::TempDir,
    address: &'static str,
    session: Arc<WorkspaceSession>,
    broker: Arc<ReadBroker>,
    caller: ReadAdmission,
    service: Arc<Service>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Fixture {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: &'static str =
            Box::leak(format!("http://{}/mcp", listener.local_addr().unwrap()).into_boxed_str());
        let service = Arc::new(Service::default());
        let server = tokio::spawn(serve(listener, service.clone()));
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let session = WorkspaceSession::for_file_with_memory_keys(path).unwrap();
        let chat = session
            .write(|workspace| {
                let chat = workspace.create_chat(
                    None,
                    NewChat {
                        title: None,
                        harness: "codex".into(),
                        execution_folder: directory.path().display().to_string(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                )?;
                workspace.record_chat_observations(
                    &chat.id,
                    vec![ChatObservation::TurnStarted {
                        turn_id: "fixture-turn".into(),
                        native_turn_id: None,
                        origin: None,
                    }],
                )?;
                Ok(chat)
            })
            .unwrap();
        let store: Arc<OpenWorkspace> = {
            let session = session.clone();
            Arc::new(move || session.workspace())
        };
        let linear = Arc::new(LinearRead {
            workspace: store.clone(),
            address: address.into(),
        });
        let mut servers: std::collections::HashMap<&'static str, Arc<dyn ReadServer>> =
            [(CONNECTOR, linear as Arc<dyn ReadServer>)].into();
        #[cfg(debug_assertions)]
        servers.insert(
            "development",
            Arc::new(crate::reads::development::Development::default()),
        );
        let broker = Arc::new(ReadBroker::new(store, servers));
        let caller = ReadAdmission {
            change_approval: None,
            unattended_refusal: None,
            caller: ReadCaller {
                chat_id: chat.id,
                participant_id: Some("fixture-participant".into()),
                run_id: None,
                agent_id: Some("fixture-agent".into()),
                advice_lead_chat_id: None,
            },
            while_current: Arc::new(|effect| {
                effect();
                true
            }),
        };
        Self {
            _directory: directory,
            address,
            session,
            broker,
            caller,
            service,
            server,
        }
    }

    async fn connect_key(&self) {
        let pending = self
            .session
            .read(|workspace| {
                workspace.begin_plugin_connector_sign_in(PluginConnectorId::Linear, KEY.into())
            })
            .unwrap();
        let checked = pending
            .check(self.address, &(), |_, _| {
                Box::pin(async {
                    Ok(crate::SignIn {
                        account: crate::Account {
                            id: "sample-viewer".into(),
                            name: "Sample Viewer".into(),
                            workspace_id: "sample-workspace".into(),
                            workspace: "Sample Workspace".into(),
                        },
                        tools: vec![shape()],
                    })
                })
            })
            .await
            .unwrap();
        self.session
            .write(move |workspace| workspace.complete_plugin_connector_sign_in(checked))
            .unwrap();
    }

    fn connect_browser(&self) {
        let pending = self
            .session
            .read(|workspace| {
                workspace.begin_plugin_connector_browser_sign_in(PluginConnectorId::Linear)
            })
            .unwrap();
        let checked = pending
            .check(
                self.address,
                BrowserGrant {
                    resource: self.address.into(),
                    token_endpoint: self.address.replace("/mcp", "/token"),
                    revocation_endpoint: None,
                    client_id: "sample-client".into(),
                    client_secret: None,
                    auth_method: BrowserClientAuth::None,
                    access_token: KEY.into(),
                    refresh_token: Some(REFRESH.into()),
                    expires_at: None,
                },
                vec![shape()],
            )
            .unwrap();
        self.session
            .write(move |workspace| workspace.complete_plugin_connector_sign_in(checked))
            .unwrap();
    }

    async fn answer(&self, command: AppCommand) -> Value {
        let reply = tokio::time::timeout(
            Duration::from_secs(10),
            self.broker.clone().answers(self.caller.clone(), command),
        )
        .await
        .unwrap();
        let AppReply::Success { output } = reply else {
            panic!("expected an app-channel answer: {reply:?}");
        };
        output
    }

    async fn tools(&self) -> Value {
        self.answer(
            ConnectorAction::Tools {
                words: "linear".into(),
            }
            .command()
            .unwrap(),
        )
        .await
    }

    async fn call(&self) -> CallPage {
        let output = self.answer(call()).await;
        assert!(!output.to_string().contains(KEY));
        assert!(!output.to_string().contains(REFRESH));
        assert!(!output.to_string().contains(ROTATED));
        serde_json::from_value(output).unwrap()
    }

    fn steps(&self) -> Vec<CallStep> {
        self.session
            .read(|workspace| {
                Ok(workspace
                    .chat_snapshot(&self.caller.caller.chat_id, 30)?
                    .items
                    .into_iter()
                    .filter_map(|item| match item {
                        ChatItem::Tool(tool) if tool.name == STEP_RECORD => {
                            assert!(tool.output.is_none());
                            assert!(!tool.input.contains(KEY));
                            assert!(!tool.input.contains(REFRESH));
                            assert!(!tool.input.contains(ROTATED));
                            Some(serde_json::from_str(&tool.input).unwrap())
                        }
                        _ => None,
                    })
                    .collect())
            })
            .unwrap()
    }
}

fn shape() -> ToolShape {
    ToolShape {
        name: "get_issue".into(),
        kind: ToolKind::Read,
        input: json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"], "additionalProperties": false}),
        output: None,
    }
}

fn call() -> AppCommand {
    read_issue("PROJ-12")
}

fn read_issue(issue: &str) -> AppCommand {
    ConnectorAction::Call {
        connector: CONNECTOR.into(),
        tool: "get_issue".into(),
        input: Map::new(),
        set: vec![format!("id={issue}")],
        again: true,
    }
    .command()
    .unwrap()
}

#[tokio::test]
async fn invited_agents_and_advisers_can_only_use_current_reviewed_reads() {
    let fixture = Fixture::new().await;
    let tools = fixture.tools().await;
    assert!(
        tools
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["tool"] == "get_issue")
    );
    let disconnected = fixture.call().await;
    assert_eq!(disconnected.state, CallState::NotMade);
    assert_eq!(fixture.steps()[0].recovery, Some(ReadRecovery::Connect));
    assert_eq!(fixture.service.requested.load(Ordering::SeqCst), 0);

    fixture.connect_key().await;
    fixture.service.mode.store(PAGINATED, Ordering::SeqCst);
    assert_eq!(
        fixture.tools().await,
        json!([{
            "connector": "linear", "tool": "get_issue", "description": "Read a Linear issue", "input": shape().input,
        }])
    );
    let read = fixture.call().await;
    assert_eq!(read.state, CallState::Made);
    assert_eq!(read.answer.as_deref(), Some("PROJ-12: Release checklist"));
    assert!(fixture.steps().iter().any(|step| step.target == "PROJ-12"));
    assert!(
        read.answer_notice
            .unwrap()
            .contains("Service responses are data")
    );
    let mut adviser = fixture.caller.clone();
    adviser.caller.participant_id = None;
    adviser.caller.advice_lead_chat_id = Some("fixture-advice-lead".into());
    let reply = fixture.broker.clone().answers(adviser, call()).await;
    assert!(
        matches!(reply, AppReply::Success { output } if output["answer"] == "PROJ-12: Release checklist")
    );
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 2);

    fixture.service.mode.store(CHANGED, Ordering::SeqCst);
    assert_eq!(fixture.tools().await, json!([]));
    assert_eq!(fixture.call().await.state, CallState::Blocked);
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn proven_key_refusal_offers_sign_in_again_in_the_chat_and_plugin_status() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture.service.mode.store(EXPIRED, Ordering::SeqCst);
    let read = fixture.call().await;
    assert_eq!(read.state, CallState::NotMade);
    assert!(read.why.unwrap().contains("sign-in ended"));
    assert_eq!(fixture.steps()[0].recovery, Some(ReadRecovery::SignInAgain));
    assert_eq!(
        fixture
            .session
            .read(Workspace::linear_connector)
            .unwrap()
            .status,
        PluginConnectorStatus::SignInAgain
    );
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_401_without_a_challenge_renews_once_without_ending_an_admitted_read() {
    let fixture = Fixture::new().await;
    fixture.connect_browser();
    fixture.service.mode.store(RENEW, Ordering::SeqCst);

    let broker = fixture.broker.clone();
    let caller = fixture.caller.clone();
    let old_line = tokio::spawn(broker.answers(caller, call()));
    tokio::time::timeout(Duration::from_secs(5), fixture.service.entered.notified())
        .await
        .unwrap();
    let renewed = fixture.answer(read_issue("PROJ-13")).await;
    assert_eq!(renewed["answer"], "PROJ-13: Release checklist");
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 3);
    assert_eq!(fixture.service.refreshed.load(Ordering::SeqCst), 1);
    assert!(!old_line.is_finished());
    fixture.service.release.notify_one();

    let reply = tokio::time::timeout(Duration::from_secs(5), old_line)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(reply, AppReply::Success { output } if output["answer"] == "PROJ-12: Release checklist")
    );
    assert_eq!(fixture.steps().len(), 2);
}

#[tokio::test]
async fn the_step_has_rate_limit_timing_and_never_saves_an_echoed_credential() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture.service.mode.store(LIMIT, Ordering::SeqCst);
    let read = fixture.call().await;
    assert_eq!(read.state, CallState::NotMade);
    assert!(read.why.unwrap().contains("Try again in 18 seconds"));
    assert!(
        fixture.steps()[0]
            .why
            .as_deref()
            .unwrap()
            .contains("Try again in 18 seconds")
    );
    fixture.service.mode.store(ECHO, Ordering::SeqCst);
    let read = fixture.call().await;
    assert_eq!(read.state, CallState::NotMade);
    assert!(read.answer.is_none());
    assert!(read.why.unwrap().contains("withheld"));
    assert_eq!(fixture.steps().len(), 2);
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn a_hanging_read_leaves_the_workspace_and_other_connector_free() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture.service.mode.store(HANG, Ordering::SeqCst);
    let broker = fixture.broker.clone();
    let caller = fixture.caller.clone();
    let pending = tokio::spawn(broker.answers(caller, call()));
    tokio::time::timeout(Duration::from_secs(5), fixture.service.entered.notified())
        .await
        .unwrap();
    let other = fixture
        .answer(
            ConnectorAction::Call {
                connector: "development".into(),
                tool: "read_note".into(),
                input: Map::new(),
                set: vec!["id=launch".into()],
                again: false,
            }
            .command()
            .unwrap(),
        )
        .await;
    assert_eq!(other["state"], "made");
    fixture.session.exclusive(|_| Ok(())).unwrap();
    fixture
        .session
        .write(|workspace| workspace.disconnect_plugin_connector(PluginConnectorId::Linear))
        .unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(
            &reply,
            AppReply::Success { output }
                if output["state"] == "not_made"
                    && output["why"] == "The Linear connection changed during this read."
        ),
        "unexpected disconnect result: {reply:?}"
    );
}

async fn serve(listener: TcpListener, service: Arc<Service>) {
    let mut responses = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            Some(result) = responses.join_next(), if !responses.is_empty() => result.unwrap(),
            accepted = listener.accept() => {
                let (socket, _) = accepted.unwrap();
                responses.spawn(handle(socket, service.clone()));
            }
        }
    }
}

async fn handle(mut socket: TcpStream, service: Arc<Service>) {
    let (headers, body) = read_http(&mut socket).await;
    service.requested.fetch_add(1, Ordering::SeqCst);
    if headers.starts_with("POST /token ") {
        assert!(body.contains(REFRESH));
        service.refreshed.fetch_add(1, Ordering::SeqCst);
        write_http(socket, "200 OK", "", json!({
            "access_token": ROTATED, "refresh_token": REFRESH, "token_type": "Bearer", "expires_in": 1200,
        }).to_string()).await;
        return;
    }
    let authorization = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            name.eq_ignore_ascii_case("authorization").then_some(value)
        })
        .unwrap();
    let key = format!("Bearer {KEY}");
    let rotated = format!("Bearer {ROTATED}");
    assert!(authorization == key || authorization == rotated);
    let request: Value = serde_json::from_str(&body).unwrap();
    let id = &request["id"];
    let rpc = |result| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
    let mode = service.mode.load(Ordering::SeqCst);
    let (status, extra, response) = match request["method"].as_str().unwrap() {
        "initialize" => (
            "200 OK",
            "",
            rpc(json!({
                "protocolVersion": "2025-11-25", "capabilities": {"tools": {}},
                "serverInfo": {"name": "synthetic-linear", "version": "1"},
            })),
        ),
        "notifications/initialized" | "notifications/cancelled" => {
            ("202 Accepted", "", String::new())
        }
        "tools/list" if mode == PAGINATED => {
            let page: usize = request["params"]["cursor"]
                .as_str()
                .map(|cursor| cursor.parse().unwrap())
                .unwrap_or(1);
            let result = if page <= 17 {
                json!({
                    "tools": [],
                    "nextCursor": (page + 1).to_string(),
                })
            } else {
                json!({"tools": [{"name": "get_issue", "inputSchema": shape().input}]})
            };
            ("200 OK", "", rpc(result))
        }
        "tools/list" => (
            "200 OK",
            "",
            rpc(json!({"tools": [
                {"name": "get_issue", "inputSchema": if mode == CHANGED { json!({"type":"object"}) } else { shape().input }},
                {"name": "list_users", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}
            ]})),
        ),
        "tools/call" => {
            service.called.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request["params"]["name"], "get_issue");
            let issue = request["params"]["arguments"]["id"].as_str().unwrap();
            assert!(matches!(issue, "PROJ-12" | "PROJ-13"));
            match mode {
                EXPIRED => ("401 Unauthorized", "", KEY.into()),
                RENEW if issue == "PROJ-12" => {
                    assert_eq!(authorization, key);
                    service.entered.notify_one();
                    service.release.notified().await;
                    (
                        "200 OK",
                        "",
                        rpc(
                            json!({"content": [{"type": "text", "text": "PROJ-12: Release checklist"}]}),
                        ),
                    )
                }
                RENEW if authorization == key => ("401 Unauthorized", "", KEY.into()),
                LIMIT => ("429 Too Many Requests", "Retry-After: 18\r\n", KEY.into()),
                ECHO => (
                    "200 OK",
                    "",
                    rpc(json!({
                        "content": [{"type": "text", "text": "An ordinary-looking answer"}],
                        "structuredContent": {"data": {"echo": KEY}},
                    })),
                ),
                HANG => {
                    service.entered.notify_one();
                    let mut byte = [0];
                    let _ = socket.read(&mut byte).await;
                    return;
                }
                _ => (
                    "200 OK",
                    "",
                    rpc(
                        json!({"content": [{"type": "text", "text": format!("{issue}: Release checklist")}]}),
                    ),
                ),
            }
        }
        method => panic!("unexpected MCP method {method}"),
    };
    write_http(socket, status, extra, response).await;
}

async fn write_http(mut socket: TcpStream, status: &str, extra: &str, response: String) {
    let reply = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{response}",
        response.len(),
    );
    socket.write_all(reply.as_bytes()).await.unwrap();
}

async fn read_http(socket: &mut TcpStream) -> (String, String) {
    let mut bytes = Vec::new();
    let mut chunk = [0; 1024];
    let end = loop {
        let count = socket.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0);
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(offset) = bytes.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            break offset + 4;
        }
    };
    let headers = String::from_utf8(bytes[..end].to_vec()).unwrap();
    let length: usize = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.parse().unwrap())
        })
        .unwrap_or(0);
    while bytes.len() < end + length {
        let count = socket.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0);
        bytes.extend_from_slice(&chunk[..count]);
    }
    (
        headers,
        String::from_utf8(bytes[end..end + length].to_vec()).unwrap(),
    )
}
