#![allow(clippy::unwrap_used)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde_json::{Map, Value, json};
use ticketd_core::{
    ChatInteractionKind, ChatInteractionState, ChatItem, ChatObservation, ChatOwner, NewChat,
    Workspace, WorkspaceSession,
    app_channel::{AppCommand, AppReply},
    connector_calls::{
        CHANGE_STEP_RECORD, CallPage, CallState, CallStep, ConnectorAction, ConnectorApproval,
        ConnectorApprovalPreview, ConnectorChangePassage, ReadRecovery, STEP_RECORD, ToolChoice,
    },
    connector_setup::{
        BrowserClientAuth, BrowserGrant, ConnectorId, LINEAR_CREATE_ISSUE, PluginConnectorId,
        PluginConnectorStatus,
    },
    plugins::CheckState,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Notify,
};

use super::linear::calls::{CONNECTOR, LinearTools, tests::current_tools};
use crate::{
    ToolKind, ToolShape,
    reads::{
        ChangeApproval, Input, PreparedChange, PreparedRead, ReadAdmission, ReadAnswer, ReadBroker,
        ReadCaller, ReadError, ReadServer, ReadTool,
        remote::{ChangePoll, RemoteConnector},
    },
};

const KEY: &str = "lin_api_planted_fixture_key";
const ROTATED: &str = "rotated_planted_fixture_access";
const REFRESH: &str = "planted_fixture_refresh";

#[derive(Default)]
struct Service {
    mode: AtomicUsize,
    requested: AtomicUsize,
    discovered: AtomicUsize,
    initialized: AtomicUsize,
    closed: Notify,
    called: AtomicUsize,
    refreshed: AtomicUsize,
    writes: AtomicUsize,
    rotated_writes: AtomicUsize,
    status_calls: AtomicUsize,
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
const WRITE_AUTH: usize = 8;
const WRITE_SESSION: usize = 9;
const WRITE_LIMIT: usize = 10;
const WRITE_ERROR: usize = 11;
const WRITE_REDIRECT: usize = 12;
const WRITE_ECHO: usize = 13;
const WRITE_PENDING: usize = 14;
const WRITE_INVENTORY_CHANGED: usize = 15;
const WRITE_DONE: usize = 16;
const WRITE_PAUSE_BEFORE_SEND: usize = 17;
const LINEAR_SAVES: usize = 18;
const WRITE_SWITCHED_TASK: usize = 19;
const INITIALIZE_AUTH: usize = 20;
const INITIALIZE_UNSUPPORTED: usize = 21;
const INITIALIZE_WRONG_ID: usize = 22;
const STATEFUL: usize = 23;
const INITIALIZE_TIMEOUT: usize = 24;
const TOOL_UNSUPPORTED: usize = 25;
const STATEFUL_OPEN_PAUSED: usize = 26;
const STATEFUL_READ_PAUSED: usize = 27;
const LINEAR_CONFLICTING_REREAD: usize = 28;
const PAGE_CHANGES: usize = 29;
const LINEAR_LISTS: usize = 30;
const NOTION_LEGACY_INVENTORY: usize = 31;
const NOTION_MIXED_INVENTORY: usize = 32;
const NOTION_COMPARISON_WRITES: usize = 33;
const LINEAR_COMPARISON_REQUIRES_ISSUE_ID: usize = 34;
const LINEAR_CURRENT: usize = 35;
const LINEAR_CURRENT_EDITED: usize = 36;
const WRITE_REWORDED: usize = 37;
const UPDATE: &str = "update_issue";
const ISSUE_ID: &str = "550e8400-e29b-41d4-a716-446655440000";
const PAGE_ID: &str = "c3667537-ef48-490f-9e0a-2765ccd6f796";
const SITE: &str = "https://mori.atlassian.net";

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
                        harness: None,
                        native_session_id: None,
                    }],
                )?;
                Ok(chat)
            })
            .unwrap();
        let store = {
            let session = session.clone();
            Arc::new(move || session.workspace())
        };
        let servers: std::collections::HashMap<&'static str, Arc<dyn ReadServer>> =
            std::collections::HashMap::new();
        #[cfg(debug_assertions)]
        let mut servers = servers;
        #[cfg(debug_assertions)]
        servers.insert(
            "development",
            Arc::new(crate::reads::development::Development::default()),
        );
        let broker = Arc::new(
            ReadBroker::new(store, servers)
                .with_remote_connector(Arc::new(LinearTools::for_test(address)), true),
        );
        let caller = ReadAdmission {
            change_approval: None,
            unattended_refusal: None,
            caller: ReadCaller {
                chat_id: chat.id,
                participant_id: Some("fixture-participant".into()),
                run_id: None,
                agent_id: Some("fixture-agent".into()),
                turn_id: Some("fixture-turn".into()),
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

    fn save_notion_sign_in(&self, address: &str, sign_in: crate::SignIn) {
        let pending = self
            .session
            .read(|workspace| {
                workspace.begin_plugin_connector_browser_sign_in(PluginConnectorId::Notion)
            })
            .unwrap();
        let checked = pending
            .check_with_account(
                address,
                BrowserGrant {
                    resource: address.into(),
                    token_endpoint: self.address.replace("/mcp", "/token"),
                    revocation_endpoint: None,
                    client_id: "sample-client".into(),
                    client_secret: None,
                    auth_method: BrowserClientAuth::None,
                    access_token: KEY.into(),
                    refresh_token: Some(REFRESH.into()),
                    expires_at: None,
                },
                sign_in.account,
                sign_in.tools,
            )
            .unwrap();
        self.session
            .write(move |workspace| workspace.complete_plugin_connector_sign_in(checked))
            .unwrap();
    }

    fn register_remote_fixture(&mut self) {
        self.register_remote(true);
    }

    /// `writes_whole_request` is false for a plugin a person added.
    fn register_remote(&mut self, writes_whole_request: bool) {
        self.save_notion_sign_in(
            self.address,
            notion_sign_in(vec![write_shape(), status_shape()]),
        );
        let session = self.session.clone();
        let broker = ReadBroker::new(Arc::new(move || session.workspace()), Default::default())
            .with_remote_connector(
                Arc::new(RemoteFixture {
                    address: self.address,
                    writes_whole_request,
                }),
                true,
            );
        broker
            .choose_tools("notion", ToolKind::Send, None, ToolChoice::Allow)
            .unwrap();
        self.broker = Arc::new(broker);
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
                        tools: vec![shape(), linear_save_shape()],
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
        self.connect_browser_with_tools(vec![shape()]);
    }

    fn connect_browser_with_tools(&self, tools: Vec<ToolShape>) {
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
                tools,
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
        self.steps_named(STEP_RECORD)
    }

    fn steps_named(&self, name: &str) -> Vec<CallStep> {
        self.session
            .read(|workspace| {
                Ok(workspace
                    .chat_snapshot(&self.caller.caller.chat_id, 30)?
                    .items
                    .into_iter()
                    .filter_map(|item| match item {
                        ChatItem::Tool(tool) if tool.name == name => {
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

fn linear_list_shapes() -> Vec<ToolShape> {
    let view = json!({
        "type": "object",
        "properties": {"view": {"oneOf": [{
            "type": "object",
            "properties": {"type": {"type": "string", "const": "All"}},
            "required": ["type"]
        }]}},
        "required": ["view"]
    });
    [
        ("ListIssues", view.clone()),
        ("ListProjects", view),
        (
            "ListTeams",
            json!({"type": "object", "properties": {
                "query": {"type": "string"}, "limit": {"type": "integer"}
            }}),
        ),
    ]
    .into_iter()
    .map(|(name, input)| ToolShape {
        name: name.into(),
        kind: ToolKind::Read,
        input,
        output: None,
    })
    .collect()
}

#[tokio::test]
async fn renamed_linear_lists_require_separate_reviews_and_use_provider_arguments() {
    let fixture = Fixture::new().await;
    let shapes = linear_list_shapes();
    fixture.connect_browser_with_tools(vec![ToolShape {
        name: "list_issues".into(),
        ..shapes[0].clone()
    }]);
    let previous = fixture.broker.tool_settings(CONNECTOR).unwrap().remove(0);
    assert_eq!(previous.choice, ToolChoice::Allow);

    fixture.connect_browser_with_tools(shapes.clone());
    fixture.service.mode.store(LINEAR_LISTS, Ordering::SeqCst);
    let listing = fixture.tools().await;
    let listing = listing.as_array().unwrap();
    assert_eq!(listing.len(), 3);
    let settings = fixture.broker.tool_settings(CONNECTOR).unwrap();
    assert_eq!(settings.len(), 3);
    let call = |tool: &str, input: Input| {
        ConnectorAction::Call {
            connector: CONNECTOR.into(),
            tool: tool.into(),
            input,
            set: Vec::new(),
            again: true,
        }
        .command()
        .unwrap()
    };
    for shape in shapes {
        let name = &shape.name;
        let discovered = listing.iter().find(|tool| tool["tool"] == *name).unwrap();
        assert_eq!(discovered["input"], shape.input);
        let setting = settings
            .iter()
            .find(|setting| setting.key.tool == *name)
            .unwrap();
        assert_eq!(setting.choice, ToolChoice::Block);
        assert_eq!(setting.review.as_deref(), Some("new"));
        let arguments = if name == "ListTeams" {
            json!({"query": "Engineering", "limit": 1})
        } else {
            json!({"view": {"type": "All"}})
        };
        let arguments = arguments.as_object().unwrap().clone();
        let blocked = fixture.answer(call(name, arguments.clone())).await;
        assert_eq!(blocked["state"], "blocked");
        fixture
            .broker
            .choose_tools(
                CONNECTOR,
                ToolKind::Read,
                Some(setting.key.clone()),
                ToolChoice::Allow,
            )
            .unwrap();
        if name != "ListTeams" {
            let missing_view = fixture.answer(call(name, Input::new())).await;
            assert_eq!(missing_view["state"], "not_made");
            assert_eq!(
                missing_view["why"],
                "The input does not match the reviewed tool schema."
            );
        }
        let result = fixture.answer(call(name, arguments)).await;
        assert_eq!(result["state"], "made");
        assert_eq!(result["answer"], format!("Synthetic result for {name}"));
    }
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 3);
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
            "connector": "linear", "tool": "get_issue", "description": "Read an issue", "input": shape().input,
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
async fn hosted_session_reuses_the_line_with_each_callers_current_stop_mark() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    let stopped = Arc::new(AtomicBool::new(false));
    let mut first_caller = fixture.caller.clone();
    first_caller.while_current = Arc::new({
        let stopped = stopped.clone();
        move |effect| {
            if stopped.load(Ordering::Acquire) {
                return false;
            }
            effect();
            true
        }
    });
    let first = fixture
        .broker
        .clone()
        .answers(first_caller.clone(), call())
        .await;
    assert!(matches!(first, AppReply::Success { output } if output["state"] == "made"));
    stopped.store(true, Ordering::Release);
    let stopped_call = fixture
        .broker
        .clone()
        .answers(first_caller, read_issue("PROJ-13"))
        .await;
    assert!(matches!(stopped_call, AppReply::Error { code, .. } if code == "inactive_session"));
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 1);

    let mut second_caller = fixture.caller.clone();
    second_caller.caller.chat_id = fixture
        .session
        .write(|workspace| {
            let chat = workspace.create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: fixture._directory.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )?;
            workspace.record_chat_observations(
                &chat.id,
                vec![ChatObservation::TurnStarted {
                    turn_id: "second-fixture-turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                }],
            )?;
            Ok(chat.id)
        })
        .unwrap();
    second_caller.caller.turn_id = Some("second-fixture-turn".into());
    let second = fixture
        .broker
        .clone()
        .answers(second_caller, read_issue("PROJ-13"))
        .await;
    assert!(matches!(second, AppReply::Success { output } if output["state"] == "made"));
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.service.initialized.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_idle_hosted_session_closes_and_the_next_call_opens_another() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture.service.mode.store(STATEFUL, Ordering::SeqCst);

    assert_eq!(fixture.call().await.state, CallState::Made);
    assert_eq!(fixture.service.initialized.load(Ordering::SeqCst), 1);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(5 * 60)).await;
    tokio::time::resume();

    tokio::time::timeout(Duration::from_secs(5), fixture.service.closed.notified())
        .await
        .unwrap();
    assert_eq!(fixture.call().await.state, CallState::Made);
    assert_eq!(fixture.service.initialized.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn retiring_a_hosted_line_waits_for_its_admitted_read() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture
        .service
        .mode
        .store(STATEFUL_READ_PAUSED, Ordering::SeqCst);

    let read = fixture.call();
    let retire = async {
        fixture.service.entered.notified().await;
        let _retiring = fixture.broker.retire_hosted_session("linear");
        let reply = fixture.answer(read_issue("PROJ-13")).await;
        assert_eq!(reply["state"], "not_made");
        assert_eq!(fixture.service.called.load(Ordering::SeqCst), 1);
        fixture.service.release.notify_one();
        // Keep the binding unchanged so the fixture can observe DELETE from the
        // retiring transport after the read, without advancing the idle clock.
        fixture.service.closed.notified().await;
    };
    let (read, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(read, retire)
    })
    .await
    .unwrap();
    assert_eq!(read.state, CallState::Made);
    assert_eq!(fixture.service.initialized.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_opener_started_before_retirement_cannot_cache_its_line() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture
        .service
        .mode
        .store(STATEFUL_OPEN_PAUSED, Ordering::SeqCst);

    let opening = fixture.call();
    let retire = async {
        fixture.service.entered.notified().await;
        drop(fixture.broker.retire_hosted_session("linear"));
        fixture.service.release.notify_one();
    };
    let (read, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(opening, retire)
    })
    .await
    .unwrap();
    assert_eq!(read.state, CallState::NotMade);
    assert_eq!(read.why.as_deref(), Some("The sign-in ended."));
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 0);
    tokio::time::timeout(Duration::from_secs(5), fixture.service.closed.notified())
        .await
        .unwrap();
    fixture.service.mode.store(STATEFUL, Ordering::SeqCst);
    assert_eq!(fixture.call().await.state, CallState::Made);
    assert_eq!(fixture.service.initialized.load(Ordering::SeqCst), 2);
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
async fn a_second_401_marks_the_renewed_read_credential_refused() {
    let fixture = Fixture::new().await;
    fixture.connect_browser();
    fixture.service.mode.store(EXPIRED, Ordering::SeqCst);

    let read = fixture.call().await;
    assert_eq!(read.state, CallState::NotMade);
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.steps()[0].recovery, Some(ReadRecovery::SignInAgain));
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
    assert_eq!(fixture.service.initialized.load(Ordering::SeqCst), 2);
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
    // The Step keeps a time, so a saved Chat stays true when it is read later.
    let step = fixture.steps().remove(0);
    assert_eq!(
        step.why.as_deref(),
        Some("The service’s rate limit was reached.")
    );
    let retry_at = chrono::DateTime::parse_from_rfc3339(
        step.limit.as_ref().unwrap().retry_at.as_deref().unwrap(),
    )
    .unwrap();
    let window = chrono::TimeDelta::seconds(20);
    assert!(retry_at > chrono::Utc::now() && retry_at < chrono::Utc::now() + window);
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
                    && output["why"] == "The connection changed during this read."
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
    let Some((headers, body)) = read_http(&mut socket).await else {
        return;
    };
    service.requested.fetch_add(1, Ordering::SeqCst);
    if headers.starts_with("POST /token ") {
        assert!(body.contains(REFRESH));
        let renewals = service.refreshed.fetch_add(1, Ordering::SeqCst);
        if renewals > 0 && service.mode.load(Ordering::SeqCst) == EXPIRED {
            write_http(
                socket,
                "400 Bad Request",
                "",
                json!({"error": "invalid_grant"}).to_string(),
            )
            .await;
            return;
        }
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
    if headers.starts_with("DELETE ")
        && matches!(
            service.mode.load(Ordering::SeqCst),
            STATEFUL | STATEFUL_OPEN_PAUSED | STATEFUL_READ_PAUSED
        )
    {
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("mcp-session-id: loopback")
        );
        write_http(socket, "200 OK", "", String::new()).await;
        service.closed.notify_one();
        return;
    }
    if headers.starts_with("GET ") || headers.starts_with("DELETE ") {
        write_http(socket, "405 Method Not Allowed", "", String::new()).await;
        return;
    }
    let request: Value = serde_json::from_str(&body).unwrap();
    let id = &request["id"];
    let rpc = |result| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
    let mode = service.mode.load(Ordering::SeqCst);
    let (status, extra, response) = match request["method"].as_str().unwrap() {
        "initialize" if mode == INITIALIZE_AUTH => ("401 Unauthorized", "", KEY.into()),
        "initialize" if mode == INITIALIZE_TIMEOUT => {
            service.entered.notify_one();
            std::future::pending().await
        }
        "initialize" if matches!(mode, INITIALIZE_UNSUPPORTED | INITIALIZE_WRONG_ID) => (
            "200 OK",
            "",
            json!({
                "jsonrpc": "2.0",
                "id": if mode == INITIALIZE_WRONG_ID { json!("unknown") } else { id.clone() },
                "error": {"code": -32601, "message": "Method not found"}
            })
            .to_string(),
        ),
        "server/discover" => {
            service.discovered.fetch_add(1, Ordering::SeqCst);
            assert_eq!(
                request["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
                "2026-07-28"
            );
            let mut capabilities = rmcp::model::ServerCapabilities::default();
            capabilities.tools = Some(rmcp::model::ToolsCapability::default());
            (
                "200 OK",
                "",
                rpc(serde_json::to_value(rmcp::model::DiscoverResult::new(
                    vec![rmcp::model::ProtocolVersion::V_2026_07_28],
                    capabilities,
                ))
                .unwrap()),
            )
        }
        "initialize" => {
            service.initialized.fetch_add(1, Ordering::SeqCst);
            if mode == STATEFUL_OPEN_PAUSED {
                service.entered.notify_one();
                service.release.notified().await;
            }
            (
                "200 OK",
                if matches!(
                    mode,
                    WRITE_SESSION | STATEFUL | STATEFUL_OPEN_PAUSED | STATEFUL_READ_PAUSED
                ) {
                    "Mcp-Session-Id: loopback\r\n"
                } else {
                    ""
                },
                rpc(json!({
                    "protocolVersion": "2025-11-25", "capabilities": {"tools": {}},
                    "serverInfo": {"name": "synthetic-linear", "version": "1"},
                })),
            )
        }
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
        "tools/list" if mode == LINEAR_LISTS => {
            let tools: Vec<_> = linear_list_shapes()
                .into_iter()
                .map(|shape| json!({"name": shape.name, "inputSchema": shape.input}))
                .collect();
            ("200 OK", "", rpc(json!({"tools": tools})))
        }
        "tools/call" if mode == LINEAR_LISTS => {
            let name = request["params"]["name"].as_str().unwrap();
            let expected = match name {
                "ListIssues" | "ListProjects" => json!({"view": {"type": "All"}}),
                "ListTeams" => json!({"query": "Engineering", "limit": 1}),
                _ => panic!("unreviewed Linear list: {name}"),
            };
            assert_eq!(request["params"]["arguments"], expected);
            service.called.fetch_add(1, Ordering::SeqCst);
            (
                "200 OK",
                "",
                rpc(json!({
                    "content": [{"type": "text", "text": format!("Synthetic result for {name}")}]
                })),
            )
        }
        "tools/list" if matches!(mode, LINEAR_CURRENT | LINEAR_CURRENT_EDITED) => {
            let tools: Vec<_> = current_tools()
                .into_iter()
                .map(|shape| json!({"name": shape.name, "inputSchema": shape.input}))
                .collect();
            ("200 OK", "", rpc(json!({"tools": tools})))
        }
        "tools/call" if matches!(mode, LINEAR_CURRENT | LINEAR_CURRENT_EDITED) => (
            "200 OK",
            "",
            rpc(current_linear_reply(&service, mode, &request["params"])),
        ),
        "tools/list" if matches!(mode, NOTION_LEGACY_INVENTORY | NOTION_MIXED_INVENTORY) => {
            let tools: Vec<_> = notion_inventory(mode)
                .into_iter()
                .map(|tool| json!({"name": tool.name, "inputSchema": tool.input}))
                .collect();
            ("200 OK", "", rpc(json!({"tools": tools})))
        }
        "tools/call" if mode == NOTION_MIXED_INVENTORY => {
            service.called.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request["params"]["name"], "notion-get-self");
            assert_eq!(request["params"]["arguments"], json!({}));
            (
                "200 OK",
                "",
                rpc(page_reply(json!({
                    "user":{"id":"notion-viewer","name":"Notion Viewer"},
                    "workspace":{"id":"notion-workspace","name":"Notion Workspace"}
                }))),
            )
        }
        "tools/call" if mode == NOTION_LEGACY_INVENTORY => {
            service.called.fetch_add(1, Ordering::SeqCst);
            panic!("the check should list tools without calling the provider");
        }
        "tools/list" if matches!(mode, PAGE_CHANGES | NOTION_COMPARISON_WRITES) => {
            let tools: Vec<_> = [PluginConnectorId::Notion, PluginConnectorId::Atlassian]
                .into_iter()
                .flat_map(page_tools)
                .map(|tool| {
                    let mut declaration = json!({"name":tool.name, "inputSchema":tool.input});
                    if mode == NOTION_COMPARISON_WRITES && tool.name == "notion-fetch" {
                        declaration["annotations"] = json!({"readOnlyHint":false});
                    }
                    declaration
                })
                .collect();
            ("200 OK", "", rpc(json!({"tools": tools})))
        }
        "tools/call" if mode == PAGE_CHANGES => {
            let tool = request["params"]["name"].as_str().unwrap();
            let args = &request["params"]["arguments"];
            let url = format!("https://www.notion.so/{}", PAGE_ID.replace('-', ""));
            let result = match tool {
                "notion-fetch" => json!({
                    "url":url, "title":"Plan", "text":"Keep this paragraph.\n\nExisting passage",
                    "metadata":{"type":"page"}
                }),
                "getAccessibleAtlassianResources" => page_sites(),
                "getConfluenceContent" => {
                    assert_eq!(
                        args,
                        &json!({
                            "cloudId":SITE, "contentId":"718", "content_format":"html", "detail":"full"
                        })
                    );
                    json!({"data":{
                        "id":"718", "title":"Plan", "spaceId":"65", "snapshotToken":"v:4",
                        "body":{"format":"html", "value":"<p data-local-id=\"a5e1\">Existing passage</p>"}
                    }})
                }
                "notion-create-pages" => {
                    service.writes.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(
                        args,
                        &json!({"creation_mode":"draft", "pages":[
                            {"properties":{"title":"Plan"}, "content":"Review text"}
                        ]})
                    );
                    json!({"pages":[{"id":PAGE_ID,"url":url}]})
                }
                "notion-update-page" => {
                    service.writes.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(
                        args,
                        &json!({
                            "page_id":PAGE_ID, "command":"update_content",
                            "allow_deleting_content":false, "content_updates":[
                                {"old_str":"Existing passage", "new_str":"New passage"}
                            ]
                        })
                    );
                    json!({"page_id":PAGE_ID})
                }
                "updateConfluenceContent" => {
                    service.writes.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(
                        args,
                        &json!({
                            "cloudId":SITE, "contentId":"718", "snapshotToken":"v:4", "edits":[
                                {"name":"replaceNode", "localId":"a5e1", "value":"<p>New passage</p>"}
                            ]
                        })
                    );
                    json!({"data":{
                        "ok":true, "content":{"id":"718"}, "snapshot":{"token":"v:5"}
                    }})
                }
                _ => panic!("unexpected tool {tool}"),
            };
            ("200 OK", "", rpc(page_reply(result)))
        }
        "tools/list"
            if matches!(
                mode,
                LINEAR_SAVES | LINEAR_CONFLICTING_REREAD | LINEAR_COMPARISON_REQUIRES_ISSUE_ID
            ) =>
        {
            let issue = if mode == LINEAR_COMPARISON_REQUIRES_ISSUE_ID {
                linear_comparison_requires_issue_id()
            } else {
                shape()
            };
            (
                "200 OK",
                "",
                rpc(json!({"tools": [
                    {"name":issue.name, "inputSchema":issue.input},
                    {"name":"save_issue", "inputSchema":linear_save_shape().input},
                ]})),
            )
        }
        "tools/list" if (WRITE_AUTH..INITIALIZE_AUTH).contains(&mode) || mode == WRITE_REWORDED => {
            if mode == WRITE_PAUSE_BEFORE_SEND {
                service.entered.notify_one();
                service.release.notified().await;
            }
            let mut write = write_shape();
            if mode == WRITE_INVENTORY_CHANGED {
                write.input["properties"]["page_id"]["maxLength"] = json!(12);
            }
            if mode == WRITE_REWORDED {
                write.input["properties"]["page_id"]["description"] = json!("A page.");
                write.input["properties"]["discussion_id"] = json!({"type": "string"});
            }
            (
                "200 OK",
                "",
                rpc(json!({"tools": [
                    {"name": write.name, "inputSchema": write.input},
                    {"name": status_shape().name, "inputSchema": status_shape().input},
                ]})),
            )
        }
        "tools/call" if request["params"]["name"] == "save_issue" => {
            service.writes.fetch_add(1, Ordering::SeqCst);
            if mode != LINEAR_CONFLICTING_REREAD {
                assert_eq!(
                    request["params"]["arguments"],
                    json!({
                        "title": "Approved issue", "team": "Engineering"
                    })
                );
            }
            (
                "200 OK",
                "",
                rpc(json!({"content": [], "structuredContent": {
                    "id": "550e8400-e29b-41d4-a716-446655440000",
                    "identifier": "PROJ-12",
                    "url": "https://linear.app/sample/issue/PROJ-12"
                }})),
            )
        }
        "tools/call" if request["params"]["name"] == WRITE_TOOL => {
            service.writes.fetch_add(1, Ordering::SeqCst);
            if authorization == rotated {
                service.rotated_writes.fetch_add(1, Ordering::SeqCst);
            }
            assert_eq!(
                request["params"]["arguments"]["markdown"],
                "Approved comment"
            );
            match mode {
                WRITE_AUTH => ("401 Unauthorized", "", String::new()),
                WRITE_SESSION => ("404 Not Found", "", String::new()),
                WRITE_LIMIT => ("429 Too Many Requests", "Retry-After: 2\r\n", String::new()),
                WRITE_ERROR => ("200 OK", "", rpc(json!({"isError": true, "content": []}))),
                WRITE_REDIRECT => (
                    "307 Temporary Redirect",
                    "Location: /redirected\r\n",
                    String::new(),
                ),
                WRITE_ECHO => (
                    "200 OK",
                    "",
                    rpc(json!({"content": [], "structuredContent": {"echo": REFRESH}})),
                ),
                WRITE_PENDING | WRITE_SWITCHED_TASK => (
                    "200 OK",
                    "",
                    rpc(json!({"content": [], "structuredContent": {"task_id": "synthetic-job"}})),
                ),
                WRITE_DONE | WRITE_REWORDED => (
                    "200 OK",
                    "",
                    rpc(json!({"content": [], "structuredContent": {"state": "done"}})),
                ),
                _ => panic!("the change was sent without live tool approval"),
            }
        }
        "tools/call" if request["params"]["name"] == STATUS_TOOL => {
            service.status_calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(
                request["params"]["arguments"],
                json!({"task_id": "synthetic-job"})
            );
            (
                "200 OK",
                "",
                rpc(json!({"content": [], "structuredContent": {
                    "state": "done",
                    "task_id": if mode == WRITE_SWITCHED_TASK { "different-job" } else { "synthetic-job" },
                }})),
            )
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
            let reads = service.called.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request["params"]["name"], "get_issue");
            let issue = request["params"]["arguments"]["id"].as_str().unwrap();
            assert!(matches!(issue, "PROJ-12" | "PROJ-13"));
            match mode {
                TOOL_UNSUPPORTED => (
                    "200 OK",
                    "",
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {"code": -32601, "message": "Method not found"}
                    })
                    .to_string(),
                ),
                LINEAR_CONFLICTING_REREAD => {
                    let mut structured = json!({
                        "id": "550e8400-e29b-41d4-a716-446655440000",
                        "identifier": "PROJ-12", "title": "Initial title",
                    });
                    let text = structured.to_string();
                    if reads > 0 {
                        structured["title"] = json!("Concurrent edit");
                    }
                    (
                        "200 OK",
                        "",
                        rpc(json!({
                            "content": [{"type": "text", "text": text}],
                            "structuredContent": structured
                        })),
                    )
                }
                LINEAR_SAVES => (
                    "200 OK",
                    "",
                    rpc(json!({"content": [], "structuredContent": {
                        "id": "550e8400-e29b-41d4-a716-446655440000",
                        "identifier": "PROJ-12", "title": "Saved issue"
                    }})),
                ),
                EXPIRED => ("401 Unauthorized", "", KEY.into()),
                RENEW | STATEFUL_READ_PAUSED if issue == "PROJ-12" => {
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

async fn read_http(socket: &mut TcpStream) -> Option<(String, String)> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 1024];
    let end = loop {
        let count = socket.read(&mut chunk).await.unwrap();
        if count == 0 {
            // A retiring transport can cancel a lifecycle request while connecting.
            assert!(bytes.is_empty(), "connection closed during HTTP headers");
            return None;
        }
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
    Some((
        headers,
        String::from_utf8(bytes[end..end + length].to_vec()).unwrap(),
    ))
}

const WRITE_TOOL: &str = "notion-create-comment";
const STATUS_TOOL: &str = "notion-get-async-task";

fn write_shape() -> ToolShape {
    ToolShape {
        name: WRITE_TOOL.into(),
        kind: ToolKind::Send,
        input: json!({"type":"object", "properties":{"page_id":{"type":"string"},"markdown":{"type":"string"}}, "required":["page_id","markdown"],"additionalProperties":false}),
        output: None,
    }
}

fn status_shape() -> ToolShape {
    ToolShape {
        name: STATUS_TOOL.into(),
        kind: ToolKind::Read,
        input: json!({"type":"object", "properties":{"task_id":{"type":"string"}}, "required":["task_id"],"additionalProperties":false}),
        output: None,
    }
}

struct RemoteFixture {
    address: &'static str,
    writes_whole_request: bool,
}

impl RemoteConnector for RemoteFixture {
    fn id(&self) -> ConnectorId {
        PluginConnectorId::Notion.into()
    }

    fn address(&self) -> &str {
        self.address
    }

    fn service(&self) -> &'static str {
        "Synthetic remote connector"
    }

    fn read_tools(&self) -> Vec<ReadTool> {
        Vec::new()
    }

    fn change_tools(&self) -> Vec<ReadTool> {
        vec![ReadTool {
            connector: "notion".into(),
            tool: WRITE_TOOL.into(),
            description: "Add a comment".into(),
            input: write_shape().input,
        }]
    }

    fn kind(&self, _: &str) -> ToolKind {
        ToolKind::Send
    }

    /// Like the built-in services, this one writes its whole request.
    fn sent_requests(&self, wire_tool: &str, _: &Value) -> Option<Vec<Input>> {
        (self.writes_whole_request && wire_tool == WRITE_TOOL).then(|| {
            vec![Map::from_iter([
                ("page_id".into(), json!("page")),
                ("markdown".into(), json!("text")),
            ])]
        })
    }

    fn prepare_read(&self, _: &str, _: Input) -> Result<PreparedRead, ReadError> {
        panic!("the fixture does not expose reads")
    }

    fn prepare_change(&self, _: &str, input: Input) -> Result<PreparedChange, ReadError> {
        Ok(PreparedChange {
            action: "post a comment".into(),
            comparison: None,
            preview: None,
            place: input["page_id"].as_str().unwrap().into(),
            link: None,
            target: "a page".into(),
            input,
        })
    }

    fn compare(
        &self,
        _: &PreparedChange,
        _: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        panic!("the fixture does not compare passages")
    }

    fn project_read(&self, _: &PreparedRead, _: Value) -> Result<ReadAnswer, ReadError> {
        panic!("the fixture does not expose reads")
    }

    fn project_change(
        &self,
        _: &PreparedChange,
        _: &[ConnectorChangePassage],
        _: Value,
    ) -> Result<ReadAnswer, ReadError> {
        Ok(ReadAnswer {
            text: "The comment was posted".into(),
            link: Some("https://www.notion.so/comment".into()),
            target: None,
        })
    }

    fn change_status_matches(
        &self,
        _: &PreparedChange,
        original: &Input,
        response: &Value,
    ) -> bool {
        original.get("task_id") == response.pointer("/structuredContent/task_id")
    }

    fn poll_change(&self, _: &PreparedChange, result: &Value) -> Option<ChangePoll> {
        let body = result.get("structuredContent")?;
        if body.get("state").is_some() {
            return None;
        }
        let task = body.get("task_id")?.as_str()?;
        Some(ChangePoll {
            tool: STATUS_TOOL,
            input: Map::from_iter([("task_id".into(), json!(task))]),
            delay: Duration::ZERO,
        })
    }
}

fn write_comment(page: &str, connector: &str) -> AppCommand {
    ConnectorAction::Call {
        connector: connector.into(),
        tool: WRITE_TOOL.into(),
        input: Map::from_iter([
            ("page_id".into(), json!(page)),
            ("markdown".into(), json!("Approved comment")),
        ]),
        set: Vec::new(),
        again: false,
    }
    .command()
    .unwrap()
}

#[tokio::test]
async fn change_approval_uses_the_reviewed_tool_name_for_its_grant() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    fixture.service.mode.store(WRITE_DONE, Ordering::SeqCst);
    fixture
        .broker
        .choose_tools("notion", ToolKind::Send, None, ToolChoice::Ask)
        .unwrap();
    let observed = Arc::new(std::sync::Mutex::new(None));
    fixture.caller.change_approval = Some(ChangeApproval {
        while_current: fixture.caller.while_current.clone(),
        ask: Arc::new({
            let observed = observed.clone();
            move |approval| {
                *observed.lock().unwrap() = Some(approval);
                Box::pin(async { Ok(Some(false)) })
            }
        }),
    });
    fixture.answer(write_comment("sample-page", "notion")).await;
    let approval = observed.lock().unwrap().take().unwrap();
    assert_eq!(approval.tool_label.as_deref(), Some("Add a comment"));
    assert_eq!(approval.action, "post a comment");
    assert_eq!(approval.tool_review.unwrap().tool, WRITE_TOOL);
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_change_uses_the_rotated_credential_after_the_person_approves() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    fixture.service.mode.store(WRITE_DONE, Ordering::SeqCst);
    fixture
        .broker
        .choose_tools("notion", ToolKind::Send, None, ToolChoice::Ask)
        .unwrap();

    let (asked, mut approvals) = tokio::sync::mpsc::unbounded_channel();
    fixture.caller.change_approval = Some(ChangeApproval {
        while_current: fixture.caller.while_current.clone(),
        ask: Arc::new(move |approval| {
            let (answer, answered) = tokio::sync::oneshot::channel();
            asked.send((approval, answer)).unwrap();
            Box::pin(async move { Ok(answered.await.ok()) })
        }),
    });
    let command = write_comment("rotated", "notion");
    let pending = fixture.answer(command);
    let authorize = async {
        let (approval, answer) = approvals.recv().await.unwrap();
        assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
        let binding = fixture
            .session
            .read(|workspace| {
                Ok(workspace
                    .connector_credentials(PluginConnectorId::Notion, fixture.address)
                    .unwrap())
            })
            .unwrap();
        tokio::task::spawn_blocking(move || {
            let previous = binding.read().unwrap();
            assert!(binding.refused(&previous).is_ok());
        })
        .await
        .unwrap();
        fixture
            .session
            .write(|workspace| {
                let interaction_id = approval.interaction_id();
                workspace.record_chat_observations(
                    &fixture.caller.caller.chat_id,
                    vec![
                        ChatObservation::InteractionRequested {
                            interaction_id: interaction_id.clone(),
                            turn_id: None,
                            owner: ChatOwner::Main,
                            kind: ChatInteractionKind::ConnectorApproval,
                            native_request_id: None,
                            prompt: "Send the fixture change".into(),
                            reason: Some(serde_json::to_string(&approval).unwrap()),
                            tool_id: None,
                        },
                        ChatObservation::InteractionResolved {
                            interaction_id,
                            state: ChatInteractionState::Answered,
                            response: Some("allow".into()),
                        },
                    ],
                )
            })
            .unwrap();
        answer.send(true).unwrap();
    };
    let (outcome, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(pending, authorize)
    })
    .await
    .unwrap();
    assert_eq!(outcome["state"], "made");
    assert_eq!(fixture.service.rotated_writes.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_change_without_a_connection_has_a_durable_connect_step() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    fixture
        .session
        .write(|workspace| workspace.disconnect_plugin_connector(PluginConnectorId::Notion))
        .unwrap();

    let command = write_comment("disconnected", "notion");
    let id = command.id;
    let result = fixture.answer(command).await;
    assert_eq!(result["state"], "not_made", "{result}");
    assert_eq!(
        fixture.steps_named(CHANGE_STEP_RECORD)[0].recovery,
        Some(ReadRecovery::Connect)
    );
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
    let reopened = fixture
        .answer(ConnectorAction::Result { id, from: 0 }.command().unwrap())
        .await;
    assert_eq!(reopened["why"], result["why"]);
}

#[tokio::test]
async fn hosted_mcp_discovers_only_after_a_verified_initialize_refusal() {
    let fixture = Fixture::new().await;
    let client = crate::setup_mcp::setup_client().unwrap();
    fixture
        .service
        .mode
        .store(INITIALIZE_WRONG_ID, Ordering::SeqCst);
    let inspect = async |_: &rmcp::Peer<rmcp::RoleClient>, tools: Vec<rmcp::model::Tool>| Ok(tools);
    assert!(
        crate::setup_mcp::inspect(&client, fixture.address, KEY, inspect)
            .await
            .is_err()
    );
    assert_eq!(fixture.service.discovered.load(Ordering::SeqCst), 0);

    fixture
        .service
        .mode
        .store(INITIALIZE_UNSUPPORTED, Ordering::SeqCst);
    let tools = crate::setup_mcp::inspect(&client, fixture.address, KEY, inspect)
        .await
        .unwrap();
    assert!(tools.iter().any(|tool| tool.name == "get_issue"));
    assert_eq!(fixture.service.discovered.load(Ordering::SeqCst), 1);

    fixture.connect_key().await;
    let result = fixture.tools().await;
    assert!(result.to_string().contains("get_issue"), "{result}");
    assert_eq!(fixture.service.discovered.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_hosted_startup_timeout_or_tool_refusal_does_not_try_discover() {
    let fixture = Fixture::new().await;
    fixture
        .service
        .mode
        .store(INITIALIZE_TIMEOUT, Ordering::SeqCst);
    let address = fixture.address;
    let setup = tokio::spawn(async move {
        let client = crate::setup_mcp::setup_client().unwrap();
        tokio::time::timeout(
            Duration::from_secs(30),
            crate::setup_mcp::inspect(&client, address, KEY, async |_, tools| Ok(tools)),
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(5), fixture.service.entered.notified())
        .await
        .unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(30)).await;
    assert!(setup.await.unwrap().is_err());
    tokio::time::resume();
    assert_eq!(fixture.service.discovered.load(Ordering::SeqCst), 0);

    fixture.connect_key().await;
    fixture
        .service
        .mode
        .store(TOOL_UNSUPPORTED, Ordering::SeqCst);
    assert_ne!(fixture.call().await.state, CallState::Made);
    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.service.discovered.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_401_at_change_start_updates_the_keeper_without_sending_the_change() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    fixture
        .service
        .mode
        .store(INITIALIZE_AUTH, Ordering::SeqCst);
    let result = fixture.answer(write_comment("pre-send", "notion")).await;
    assert_eq!(result["state"], "not_made", "{result}");
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.service.refreshed.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.service.discovered.load(Ordering::SeqCst), 0);
    assert!(
        result["why"]
            .as_str()
            .unwrap()
            .contains("refused the sign-in")
    );
}

#[tokio::test]
async fn ambiguous_remote_change_responses_never_resend_the_approved_post() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    for mode in [
        WRITE_AUTH,
        WRITE_SESSION,
        WRITE_LIMIT,
        WRITE_ERROR,
        WRITE_REDIRECT,
    ] {
        fixture.service.mode.store(mode, Ordering::SeqCst);
        let page = format!("synthetic-page-{mode}");
        let call = write_comment(&page, "notion");
        let before = fixture.service.writes.load(Ordering::SeqCst);
        let result = fixture.answer(call.clone()).await;
        assert_eq!(result["state"], "not_confirmed", "{mode}: {result}");
        if mode == WRITE_LIMIT {
            assert!(
                result["why"]
                    .as_str()
                    .unwrap()
                    .contains("Try again in 2 seconds")
            );
        }
        if mode == WRITE_AUTH {
            assert!(
                result["why"]
                    .as_str()
                    .unwrap()
                    .contains("refused the sign-in")
            );
            assert_eq!(fixture.service.refreshed.load(Ordering::SeqCst), 1);
        }
        assert_eq!(fixture.service.writes.load(Ordering::SeqCst), before + 1);
        let reused = fixture.answer(write_comment(&page, " NoTiOn ")).await;
        assert_eq!(reused["id"], result["id"]);
        assert_eq!(fixture.service.writes.load(Ordering::SeqCst), before + 1);
    }
}

#[tokio::test]
async fn checked_remote_changes_keep_confirmed_results_and_withhold_echoed_credentials() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    for (mode, state) in [
        (WRITE_INVENTORY_CHANGED, "blocked"),
        (WRITE_DONE, "made"),
        (WRITE_ECHO, "made"),
        (WRITE_PENDING, "made"),
        (WRITE_SWITCHED_TASK, "not_confirmed"),
    ] {
        fixture.service.mode.store(mode, Ordering::SeqCst);
        let page = format!("checked-page-{mode}");
        let result = fixture.answer(write_comment(&page, "notion")).await;
        assert_eq!(result["state"], state, "{mode}: {result}");
        if mode == WRITE_ECHO {
            assert!(result["answer"].is_null());
            assert!(result["link"].is_null());
            assert!(result["why"].as_str().unwrap().contains("withheld"));
            assert!(!result.to_string().contains(REFRESH));
        } else if state == "made" {
            assert_eq!(result["answer"], "The comment was posted");
        }
    }
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 4);
    assert_eq!(fixture.service.status_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_change_the_service_makes_to_a_tool_sends_only_when_it_cannot_affect_the_request() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    let changed = |fixture: &Fixture| {
        fixture
            .broker
            .tool_settings("notion")
            .unwrap()
            .into_iter()
            .find(|setting| setting.key.tool == WRITE_TOOL)
            .unwrap()
            .service_changed
    };
    assert!(!changed(&fixture));

    // New wording and an option ticketd never fills in: the comment is sent.
    fixture.service.mode.store(WRITE_REWORDED, Ordering::SeqCst);
    let result = fixture
        .answer(write_comment("reworded-page", "notion"))
        .await;
    assert_eq!(result["state"], "made", "{result}");
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 1);
    assert!(!changed(&fixture));

    // A narrower input ticketd sends: nothing is sent, and Settings can tell.
    fixture
        .service
        .mode
        .store(WRITE_INVENTORY_CHANGED, Ordering::SeqCst);
    let result = fixture
        .answer(write_comment("changed-page", "notion"))
        .await;
    assert_eq!(result["state"], "blocked", "{result}");
    assert!(
        result["why"]
            .as_str()
            .unwrap()
            .contains("changed this tool")
    );
    assert!(result["next"].as_str().unwrap().contains("connect again"));
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 1);
    assert!(changed(&fixture));

    // The next listing replaces what the last one found.
    fixture.service.mode.store(WRITE_DONE, Ordering::SeqCst);
    let result = fixture
        .answer(write_comment("restored-page", "notion"))
        .await;
    assert_eq!(result["state"], "made", "{result}");
    assert!(!changed(&fixture));

    // Connecting again starts from nothing, even before any new listing.
    fixture
        .service
        .mode
        .store(WRITE_INVENTORY_CHANGED, Ordering::SeqCst);
    fixture
        .answer(write_comment("changed-again", "notion"))
        .await;
    assert!(changed(&fixture));
    fixture.save_notion_sign_in(
        fixture.address,
        notion_sign_in(vec![write_shape(), status_shape()]),
    );
    assert!(!changed(&fixture));
}

#[tokio::test]
async fn a_plugin_a_person_added_keeps_the_exact_match() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote(false);
    fixture.service.mode.store(WRITE_REWORDED, Ordering::SeqCst);
    let result = fixture
        .answer(write_comment("reworded-page", "notion"))
        .await;
    assert_eq!(result["state"], "blocked", "{result}");
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
    let tool = fixture
        .broker
        .tool_settings("notion")
        .unwrap()
        .into_iter()
        .find(|setting| setting.key.tool == WRITE_TOOL)
        .unwrap();
    assert!(tool.service_changed);
}

#[tokio::test]
async fn a_remote_change_rechecks_current_permission_after_opening_the_line() {
    let mut fixture = Fixture::new().await;
    fixture.register_remote_fixture();
    fixture
        .service
        .mode
        .store(WRITE_PAUSE_BEFORE_SEND, Ordering::SeqCst);
    let result = fixture.answer(write_comment("permission-changed", "notion"));
    let revoke = async {
        fixture.service.entered.notified().await;
        fixture
            .broker
            .choose_tools("notion", ToolKind::Send, None, ToolChoice::Block)
            .unwrap();
        fixture.service.release.notify_one();
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(result, revoke)
    })
    .await
    .unwrap();
    assert!(matches!(
        result["state"].as_str(),
        Some("blocked" | "not_made")
    ));
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
}

fn linear_save_shape() -> ToolShape {
    ToolShape {
        name: "save_issue".into(),
        kind: ToolKind::Change,
        input: json!({"type":"object", "properties":{
            "id":{"type":"string"}, "team":{"type":"string"}, "title":{"type":"string"},
            "description":{"type":"string"}, "state":{"type":"string"}
        }}),
        output: None,
    }
}

/// Replies as Linear's current service gives them: JSON beside a text form that
/// is not JSON. An edited issue has a new title from its second read.
fn current_linear_reply(service: &Service, mode: usize, params: &Value) -> Value {
    let args = &params["arguments"];
    let body = match params["name"].as_str().unwrap() {
        "RetrieveEntities" => {
            let reads = service.called.fetch_add(1, Ordering::SeqCst);
            assert_eq!(args["entities"], json!([{"type": "Issue", "id": ISSUE_ID}]));
            let title = if mode == LINEAR_CURRENT_EDITED && reads > 0 {
                "Edited by someone else"
            } else {
                "Old title"
            };
            json!({"entities": [{
                "type": "Issue", "id": ISSUE_ID, "identifier": "PROJ-12", "title": title,
                "description": null, "status": "Backlog",
                "url": "https://linear.app/sample/issue/PROJ-12/old-title",
            }]})
        }
        "UpdateIssue" => {
            service.writes.fetch_add(1, Ordering::SeqCst);
            assert_eq!(
                args,
                &json!({"issue": {"id": ISSUE_ID}, "title": "New title"})
            );
            json!({"issue": {"id": ISSUE_ID, "identifier": "PROJ-12", "title": "New title"}})
        }
        "PostComment" => {
            service.writes.fetch_add(1, Ordering::SeqCst);
            assert_eq!(
                args,
                &json!({"target": {"type": "Issue", "id": ISSUE_ID}, "body": "Looks **good**."})
            );
            json!({"comment": {"id": PAGE_ID, "type": "Comment",
                "parent": {"type": "Issue", "id": ISSUE_ID}}})
        }
        name => panic!("unexpected Linear tool: {name}"),
    };
    json!({
        "content": [{"type": "text", "text": "entities:\n -\n  type: Issue"}],
        "structuredContent": body,
    })
}

/// Answer one approval as the Chat does: the card's text is saved before the
/// answer arrives. Returns the approval the person saw.
async fn answer_change(
    fixture: &mut Fixture,
    command: AppCommand,
    allow: bool,
) -> (Value, ConnectorApproval) {
    let (asked, mut approvals) = tokio::sync::mpsc::unbounded_channel();
    fixture.caller.change_approval = Some(ChangeApproval {
        while_current: fixture.caller.while_current.clone(),
        ask: Arc::new(move |approval| {
            let (answer, answered) = tokio::sync::oneshot::channel();
            asked.send((approval, answer)).unwrap();
            Box::pin(async move { Ok(answered.await.ok()) })
        }),
    });
    let fixture = &*fixture;
    let decide = async {
        let (approval, answer) = approvals.recv().await.unwrap();
        fixture
            .session
            .write(|workspace| {
                let interaction_id = approval.interaction_id();
                workspace.record_chat_observations(
                    &fixture.caller.caller.chat_id,
                    vec![
                        ChatObservation::InteractionRequested {
                            interaction_id: interaction_id.clone(),
                            turn_id: None,
                            owner: ChatOwner::Main,
                            kind: ChatInteractionKind::ConnectorApproval,
                            native_request_id: None,
                            prompt: "Change the fixture issue".into(),
                            reason: Some(serde_json::to_string(&approval).unwrap()),
                            tool_id: None,
                        },
                        ChatObservation::InteractionResolved {
                            interaction_id,
                            state: ChatInteractionState::Answered,
                            response: Some(if allow { "allow" } else { "deny" }.into()),
                        },
                    ],
                )
            })
            .unwrap();
        answer.send(allow).unwrap();
        approval
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(fixture.answer(command), decide)
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn renamed_linear_changes_send_only_what_a_person_approved() {
    let call = |tool: &str, set: &[&str]| {
        ConnectorAction::Call {
            connector: CONNECTOR.into(),
            tool: tool.into(),
            input: Input::new(),
            set: set.iter().map(|value| (*value).to_owned()).collect(),
            again: true,
        }
        .command()
        .unwrap()
    };
    let edit = || {
        call(
            "UpdateIssue",
            &[&format!("id={ISSUE_ID}"), "title=New title"],
        )
    };
    let comment = || {
        call(
            "PostComment",
            &[&format!("issueId={ISSUE_ID}"), "body=Looks **good**."],
        )
    };

    let mut fixture = Fixture::new().await;
    fixture.connect_browser_with_tools(current_tools());
    fixture.service.mode.store(LINEAR_CURRENT, Ordering::SeqCst);
    let mut names: Vec<_> = fixture
        .broker
        .tool_settings(CONNECTOR)
        .unwrap()
        .into_iter()
        .map(|setting| setting.key.tool)
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "CreateIssue",
            "PostComment",
            "ReadIssue",
            "ReadIssueComments",
            "UpdateIssue"
        ]
    );
    // The general read stays unknown to agents, with the inputs it would take.
    let listing = fixture.tools().await.to_string();
    assert!(listing.contains("ReadIssueComments"));
    assert!(!listing.contains("RetrieveEntities") && !listing.contains("selectByType"));

    let read = fixture
        .answer(call("ReadIssue", &[&format!("id={ISSUE_ID}")]))
        .await;
    assert_eq!(read["state"], "made");
    assert!(read["answer"].as_str().unwrap().contains("Old title"));

    let (declined, _) = answer_change(&mut fixture, edit(), false).await;
    assert_ne!(declined["state"], "made");
    let (declined, _) = answer_change(&mut fixture, comment(), false).await;
    assert_ne!(declined["state"], "made");
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);

    // Linear confirms a change without a link, so the check's link opens the issue.
    let link = "https://linear.app/sample/issue/PROJ-12/old-title";
    let (made, approval) = answer_change(&mut fixture, edit(), true).await;
    assert_eq!(made["state"], "made");
    assert_eq!(made["link"], link);
    assert_eq!(approval.place, "PROJ-12");
    assert_eq!(approval.place_title.as_deref(), Some("Old title"));
    let Some(ConnectorApprovalPreview::Comparison { passages }) = approval.preview else {
        panic!("expected the current title beside the new one");
    };
    assert_eq!(passages[0].before, "Old title");
    assert_eq!(passages[0].after, "New title");
    assert!(approval.exact.contains(ISSUE_ID));

    let (made, approval) = answer_change(&mut fixture, comment(), true).await;
    assert_eq!(made["state"], "made");
    assert_eq!(made["link"], link);
    assert_eq!(approval.place, "PROJ-12");
    assert_eq!(approval.place_title.as_deref(), Some("Old title"));
    assert!(matches!(
        approval.preview,
        Some(ConnectorApprovalPreview::Comment { markdown }) if markdown == "Looks **good**."
    ));
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 2);
    // Someone changes the title after the card appeared.
    fixture.service.called.store(0, Ordering::SeqCst);
    fixture
        .service
        .mode
        .store(LINEAR_CURRENT_EDITED, Ordering::SeqCst);
    let (stale, _) = answer_change(&mut fixture, edit(), true).await;
    assert_eq!(stale["state"], "not_made");
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 2);
}

fn linear_comparison_requires_issue_id() -> ToolShape {
    ToolShape {
        input: json!({"type":"object","properties":{"issueId":{"type":"string"}},
            "required":["issueId"],"additionalProperties":false}),
        ..shape()
    }
}

#[tokio::test]
async fn linear_diagnostics_identify_the_action_with_an_unusable_comparison_schema() {
    let fixture = Fixture::new().await;
    fixture.connect_browser_with_tools(vec![
        linear_comparison_requires_issue_id(),
        linear_save_shape(),
    ]);
    fixture
        .service
        .mode
        .store(LINEAR_COMPARISON_REQUIRES_ISSUE_ID, Ordering::SeqCst);
    let settings = fixture.broker.tool_settings(CONNECTOR).unwrap();
    assert!(
        settings
            .iter()
            .any(|tool| tool.key.tool == LINEAR_CREATE_ISSUE)
    );
    assert!(settings.iter().any(|tool| tool.key.tool == "get_issue"));
    assert!(settings.iter().all(|tool| tool.key.tool != UPDATE));

    let tools = fixture.tools().await;
    let offered = |name| {
        tools
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["tool"] == name)
    };
    assert!(offered(LINEAR_CREATE_ISSUE), "{tools}");
    assert!(offered("get_issue"), "{tools}");
    assert!(!offered(UPDATE), "{tools}");

    let findings = fixture.broker.check_connection(CONNECTOR, None, None).await;
    assert!(
        findings.iter().any(|finding| {
            finding.state == CheckState::Fix
                && finding.tool.as_deref() == Some(UPDATE)
                && finding.message.contains("comparison read")
        }),
        "{findings:?}"
    );
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn linear_create_approval_cannot_authorize_an_edit_on_the_shared_wire_tool() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture.service.mode.store(LINEAR_SAVES, Ordering::SeqCst);
    let choices = fixture.broker.tool_settings(CONNECTOR).unwrap();
    let create = choices
        .iter()
        .find(|choice| choice.key.tool == LINEAR_CREATE_ISSUE)
        .unwrap();
    let update = choices
        .iter()
        .find(|choice| choice.key.tool == UPDATE)
        .unwrap();
    assert_eq!(create.choice, ToolChoice::Ask);
    assert_eq!(update.choice, ToolChoice::Ask);
    fixture
        .broker
        .choose_tools(
            CONNECTOR,
            ToolKind::Change,
            Some(create.key.clone()),
            ToolChoice::Allow,
        )
        .unwrap();
    let call = |tool: &str, set: Vec<String>| {
        ConnectorAction::Call {
            connector: CONNECTOR.into(),
            tool: tool.into(),
            input: Input::new(),
            set,
            again: false,
        }
        .command()
        .unwrap()
    };
    let created = fixture
        .answer(call(
            LINEAR_CREATE_ISSUE,
            vec!["title=Approved issue".into(), "team=Engineering".into()],
        ))
        .await;
    assert_eq!(created["state"], "made");
    let update = fixture
        .answer(call(
            UPDATE,
            vec!["id=PROJ-12".into(), "title=Unapproved edit".into()],
        ))
        .await;
    assert_ne!(update["state"], "made");
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn fresh_chat_discovers_public_built_ins_before_sign_in() {
    let fixture = Fixture::new().await;
    fixture
        .broker
        .register_remote_connector(Arc::new(crate::Notion), true);
    fixture
        .broker
        .register_remote_connector(Arc::new(crate::Atlassian), true);

    let output = fixture
        .answer(
            ConnectorAction::Tools {
                words: String::new(),
            }
            .command()
            .unwrap(),
        )
        .await;
    let listing = output.as_array().unwrap();
    assert!(listing.contains(&json!({"connector":"notion","tool":"notion-fetch"})));
    assert!(listing.contains(&json!({"connector":"atlassian","tool":"getJiraIssue"})));
    assert!(
        !listing
            .iter()
            .any(|row| row["tool"] == "notion-get-async-task"
                || row["tool"] == "getAccessibleAtlassianResources")
    );

    let search = fixture
        .answer(
            ConnectorAction::Tools {
                words: "notion-fetch".into(),
            }
            .command()
            .unwrap(),
        )
        .await;
    assert_eq!(search[0]["tool"], "notion-fetch");
    assert!(search[0].get("input").is_none());

    let mut unattended = fixture.caller.clone();
    unattended.caller.run_id = Some("fixture-run".into());
    let reply = fixture
        .broker
        .clone()
        .answers(
            unattended,
            ConnectorAction::Tools {
                words: String::new(),
            }
            .command()
            .unwrap(),
        )
        .await;
    assert_eq!(reply, AppReply::Success { output: json!([]) });
}

#[tokio::test]
async fn linear_conflicting_comparison_replies_stop_an_edit_before_sending() {
    let fixture = Fixture::new().await;
    fixture.connect_key().await;
    fixture
        .service
        .mode
        .store(LINEAR_CONFLICTING_REREAD, Ordering::SeqCst);
    fixture
        .broker
        .choose_tools(CONNECTOR, ToolKind::Read, None, ToolChoice::Allow)
        .unwrap();
    fixture
        .broker
        .choose_tools(CONNECTOR, ToolKind::Change, None, ToolChoice::Allow)
        .unwrap();

    let outcome = fixture
        .answer(
            ConnectorAction::Call {
                connector: CONNECTOR.into(),
                tool: UPDATE.into(),
                input: Input::new(),
                set: vec!["id=PROJ-12".into(), "title=Approved title".into()],
                again: false,
            }
            .command()
            .unwrap(),
        )
        .await;

    assert_eq!(fixture.service.called.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
    assert_eq!(outcome["state"], "not_made");
}

// Run the real page adapters with a local HTTP endpoint. Tool shapes and
// replies below come from the provider-facing contracts, not the adapters.
struct PageFixture {
    address: &'static str,
    adapter: Arc<dyn RemoteConnector>,
}

impl RemoteConnector for PageFixture {
    fn id(&self) -> ConnectorId {
        self.adapter.id()
    }
    fn address(&self) -> &str {
        self.address
    }
    fn service(&self) -> &str {
        self.adapter.service()
    }
    fn binding_address(&self) -> &str {
        self.adapter.binding_address()
    }
    fn can_read_back(&self, tool: &str) -> bool {
        self.adapter.can_read_back(tool)
    }
    fn required_comparison_read(&self, tool: &str) -> Option<&str> {
        self.adapter.required_comparison_read(tool)
    }
    fn read_tools(&self) -> Vec<crate::reads::ReadTool> {
        self.adapter.read_tools()
    }
    fn change_tools(&self) -> Vec<crate::reads::ReadTool> {
        self.adapter.change_tools()
    }
    fn kind(&self, tool: &str) -> ToolKind {
        self.adapter.kind(tool)
    }
    fn supports(&self, tool: &str, schema: &Value) -> bool {
        self.adapter.supports(tool, schema)
    }
    fn no_public_tools_message(&self) -> Option<&'static str> {
        self.adapter.no_public_tools_message()
    }
    fn session_probe(&self) -> Option<&'static str> {
        self.adapter.session_probe()
    }
    fn check_session_probe(
        &self,
        result: &Value,
        input: Option<&Input>,
        scope: Option<&str>,
    ) -> Result<(), crate::reads::remote::SessionProbeError> {
        self.adapter.check_session_probe(result, input, scope)
    }
    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        self.adapter.prepare_read(tool, input)
    }
    fn read_arguments(&self, tool: &str, schema: &Value, input: Input) -> Result<Input, ReadError> {
        self.adapter.read_arguments(tool, schema, input)
    }
    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError> {
        self.adapter.prepare_change(tool, input)
    }
    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        self.adapter.compare(change, current)
    }
    fn project_read(&self, read: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
        self.adapter.project_read(read, result)
    }
    fn project_change(
        &self,
        change: &PreparedChange,
        approved: &[ConnectorChangePassage],
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        self.adapter.project_change(change, approved, result)
    }
}

fn page_reply(value: Value) -> Value {
    json!({"content":[{"type":"text", "text":value.to_string()}]})
}

fn page_sites() -> Value {
    json!([{"url": SITE, "id":"2a962466-22df-4b8d-a96e-cc6b91d74cde"}])
}

fn page_tools(provider: PluginConnectorId) -> Vec<ToolShape> {
    let tool = |name: &str, kind, properties, required: &[&str]| ToolShape {
        name: name.into(),
        kind,
        input: json!({
            "type":"object", "properties":properties, "required":required, "additionalProperties":false
        }),
        output: None,
    };
    let string = json!({"type":"string"});
    match provider {
        PluginConnectorId::Notion => vec![
            tool(
                "notion-fetch",
                ToolKind::Read,
                json!({"id":string}),
                &["id"],
            ),
            tool(
                "notion-create-pages",
                ToolKind::Change,
                json!({
                    "pages":{"type":"array"}, "parent":{"type":"object"}, "creation_mode":string
                }),
                &["pages"],
            ),
            tool(
                "notion-update-page",
                ToolKind::Change,
                json!({
                    "page_id":string, "command":string, "content_updates":{"type":"array"},
                    "allow_deleting_content":{"type":"boolean"}
                }),
                &[
                    "page_id",
                    "command",
                    "content_updates",
                    "allow_deleting_content",
                ],
            ),
        ],
        PluginConnectorId::Atlassian => super::setup_fixture::atlassian_tools(&[
            "getAccessibleAtlassianResources",
            "getConfluenceContent",
            "updateConfluenceContent",
        ])
        .into_iter()
        .map(|mut tool| ToolShape {
            name: tool["name"].as_str().unwrap().into(),
            kind: if tool["annotations"]["readOnlyHint"] == true {
                ToolKind::Read
            } else {
                ToolKind::Change
            },
            input: tool["inputSchema"].take(),
            output: None,
        })
        .collect(),
        _ => unreachable!(),
    }
}

fn notion_inventory(mode: usize) -> Vec<ToolShape> {
    let mut tools = vec![
        ToolShape {
            name: "notion-search".into(),
            kind: ToolKind::Read,
            input: json!({"type":"object"}),
            output: None,
        },
        status_shape(),
    ];
    if mode == NOTION_MIXED_INVENTORY {
        tools.push(ToolShape {
            name: "notion-get-self".into(),
            kind: ToolKind::Read,
            input: json!({"type":"object"}),
            output: None,
        });
        tools.push(ToolShape {
            name: "notion-fetch".into(),
            kind: ToolKind::Read,
            input: json!({
                "type":"object","properties":{"id":{"type":"string"}},"required":["id"]
            }),
            output: None,
        });
    }
    tools
}

fn notion_sign_in(tools: Vec<ToolShape>) -> crate::SignIn {
    crate::SignIn {
        account: crate::Account {
            id: "sample-viewer".into(),
            name: "Sample Viewer".into(),
            workspace_id: "sample-workspace".into(),
            workspace: "Sample Workspace".into(),
        },
        tools,
    }
}

#[tokio::test]
async fn notion_checks_saved_inventories_for_usable_public_tools() {
    for (mode, expected_tools) in [
        (NOTION_LEGACY_INVENTORY, &[][..]),
        (NOTION_MIXED_INVENTORY, &["notion-fetch"][..]),
    ] {
        let fixture = Fixture::new().await;
        fixture.service.mode.store(mode, Ordering::SeqCst);
        let verified = mode == NOTION_MIXED_INVENTORY;
        let sign_in = if verified {
            super::notion::verify(fixture.address, KEY).await.unwrap()
        } else {
            notion_sign_in(notion_inventory(mode))
        };
        fixture.save_notion_sign_in(crate::Notion::ADDRESS, sign_in);
        fixture.broker.register_remote_connector(
            Arc::new(PageFixture {
                address: fixture.address,
                adapter: Arc::new(crate::Notion),
            }),
            true,
        );

        let settings = fixture.broker.tool_settings("notion").unwrap();
        let settings_tools: Vec<_> = settings.iter().map(|item| item.key.tool.as_str()).collect();
        assert_eq!(settings_tools, expected_tools);
        let listing = fixture
            .answer(
                ConnectorAction::Tools {
                    words: "notion".into(),
                }
                .command()
                .unwrap(),
            )
            .await;
        let discovered_tools: Vec<_> = listing
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["tool"].as_str().unwrap())
            .collect();
        assert_eq!(discovered_tools, expected_tools);

        let findings = fixture.broker.check_connection("notion", None, None).await;
        if expected_tools.is_empty() {
            assert!(
                findings.iter().any(|finding| {
                    finding.state == CheckState::Fix
                        && finding.message.contains("no usable reviewed tools")
                }),
                "{findings:?}"
            );
        } else {
            assert!(
                findings
                    .iter()
                    .all(|finding| finding.state == CheckState::Passed),
                "{findings:?}"
            );
            assert!(
                findings
                    .iter()
                    .any(|finding| finding.message.contains("empty arguments")),
                "{findings:?}"
            );
        }
        assert_eq!(
            fixture.service.called.load(Ordering::SeqCst),
            usize::from(verified)
        );
    }
}

#[tokio::test]
async fn notion_page_updates_require_the_reviewed_fetch_to_remain_compatible() {
    let fixture = Fixture::new().await;
    fixture.broker.register_remote_connector(
        Arc::new(PageFixture {
            address: fixture.address,
            adapter: Arc::new(crate::Notion),
        }),
        true,
    );
    let listing = || {
        ConnectorAction::Tools {
            words: "notion".into(),
        }
        .command()
        .unwrap()
    };

    let mut old_tools = page_tools(PluginConnectorId::Notion);
    old_tools.retain(|tool| tool.name != "notion-fetch");
    fixture.service.mode.store(PAGE_CHANGES, Ordering::SeqCst);
    fixture.save_notion_sign_in(crate::Notion::ADDRESS, notion_sign_in(old_tools));
    let settings = fixture.broker.tool_settings("notion").unwrap();
    assert_eq!(
        settings
            .iter()
            .map(|tool| tool.key.tool.as_str())
            .collect::<Vec<_>>(),
        ["notion-create-pages"]
    );
    let discovered = fixture.answer(listing()).await;
    assert_eq!(discovered.as_array().unwrap().len(), 1);
    assert_eq!(discovered[0]["tool"], "notion-create-pages");
    let findings = fixture.broker.check_connection("notion", None, None).await;
    assert!(
        findings
            .iter()
            .any(|finding| finding.state == CheckState::Fix),
        "{findings:?}"
    );

    fixture.save_notion_sign_in(
        crate::Notion::ADDRESS,
        notion_sign_in(page_tools(PluginConnectorId::Notion)),
    );
    for (mode, update_available) in [(NOTION_COMPARISON_WRITES, false), (PAGE_CHANGES, true)] {
        fixture.service.mode.store(mode, Ordering::SeqCst);
        let discovered = fixture.answer(listing()).await;
        assert_eq!(
            discovered
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["tool"] == "notion-update-page"),
            update_available,
            "{discovered}"
        );
        assert!(
            discovered
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["tool"] == "notion-create-pages"),
            "{discovered}"
        );
        let findings = fixture.broker.check_connection("notion", None, None).await;
        assert_eq!(
            findings
                .iter()
                .all(|finding| finding.state == CheckState::Passed),
            update_available,
            "{findings:?}"
        );
    }
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn valid_built_in_page_changes_send_the_provider_arguments() {
    let fixture = Fixture::new().await;
    fixture.service.mode.store(PAGE_CHANGES, Ordering::SeqCst);
    let providers: [(PluginConnectorId, Arc<dyn RemoteConnector>); 2] = [
        (PluginConnectorId::Notion, Arc::new(crate::Notion)),
        (PluginConnectorId::Atlassian, Arc::new(crate::Atlassian)),
    ];
    for (provider, adapter) in providers {
        let pending = fixture
            .session
            .read(|workspace| workspace.begin_plugin_connector_browser_sign_in(provider))
            .unwrap();
        let workspace_id = if provider == PluginConnectorId::Atlassian {
            super::atlassian::site_binding(
                &super::atlassian::sites(&page_reply(page_sites())).unwrap(),
            )
        } else {
            "sample-workspace".into()
        };
        let resource = if provider == PluginConnectorId::Atlassian {
            crate::Atlassian::RESOURCE
        } else {
            adapter.binding_address()
        };
        let checked = pending
            .check_with_account(
                adapter.binding_address(),
                BrowserGrant {
                    resource: resource.into(),
                    token_endpoint: fixture.address.replace("/mcp", "/token"),
                    revocation_endpoint: None,
                    client_id: "sample-client".into(),
                    client_secret: None,
                    auth_method: BrowserClientAuth::None,
                    access_token: KEY.into(),
                    refresh_token: Some(REFRESH.into()),
                    expires_at: None,
                },
                crate::Account {
                    id: "sample-viewer".into(),
                    name: "Sample Viewer".into(),
                    workspace_id,
                    workspace: "Sample Workspace".into(),
                },
                page_tools(provider),
            )
            .unwrap();
        fixture
            .session
            .write(move |workspace| workspace.complete_plugin_connector_sign_in(checked))
            .unwrap();
        fixture.broker.register_remote_connector(
            Arc::new(PageFixture {
                address: fixture.address,
                adapter,
            }),
            true,
        );
        for choice in fixture.broker.tool_settings(provider.as_str()).unwrap() {
            fixture
                .broker
                .choose_tools(
                    provider.as_str(),
                    choice.key.kind,
                    Some(choice.key),
                    ToolChoice::Allow,
                )
                .unwrap();
        }
    }

    let passages = json!([{"old": "Existing passage", "new": "New passage"}]);
    for (connector, tool, input) in [
        (
            "notion",
            "notion-create-pages",
            json!({"title": "Plan", "markdown": "Review text"}),
        ),
        (
            "notion",
            "notion-update-page",
            json!({"page_id": PAGE_ID, "passages": passages}),
        ),
        (
            "atlassian",
            "updateConfluenceContent",
            json!({
                "cloudId": SITE, "pageId": "718", "snapshot": "v:4",
                "blocks": [{"id": "a5e1", "html": "<p>New passage</p>"}],
            }),
        ),
    ] {
        let output = fixture
            .answer(
                ConnectorAction::Call {
                    connector: connector.into(),
                    tool: tool.into(),
                    input: input.as_object().unwrap().clone(),
                    set: Vec::new(),
                    again: false,
                }
                .command()
                .unwrap(),
            )
            .await;
        assert_eq!(output["state"], "made", "{tool}: {output}");
        if tool == "notion-create-pages" {
            let call: CallPage = serde_json::from_value(output).unwrap();
            let receipt = fixture
                .session
                .read(|workspace| {
                    workspace.connector_change_receipt(
                        &fixture.caller.caller.chat_id,
                        "fixture-turn",
                        call.id,
                    )
                })
                .unwrap()
                .unwrap();
            assert_eq!(receipt.summary.target, "“Plan”");
            let approved = receipt.approved_input.unwrap();
            assert_eq!(approved.place, "Private in Notion");
            assert!(matches!(
                approved.preview,
                Some(ConnectorApprovalPreview::Page { title, .. }) if title == "Plan"
            ));
        }
    }
    assert_eq!(fixture.service.writes.load(Ordering::SeqCst), 3);
}
