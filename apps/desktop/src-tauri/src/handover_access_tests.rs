#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

//! What a person is told the next Agent can still open.

use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Value, json};
use ticketd_connectors::reads::{
    PreparedRead, ReadAnswer, ReadBroker, ReadError, ReadPermit, ReadServer, ReadTool,
};
use ticketd_core::{
    BeginHandover, ChatLink, ChatLinkKind, HandoverTiming, HandoverTo, NewChat, Workspace,
    connector_calls::{KindChoice, ReviewedConnectorTool, ToolChoice, ToolKindChoices},
    connector_setup::{PluginConnectorStatus, ToolKind},
};

use super::*;
use crate::terminal::MainObjectOwner;
use crate::workspace_session::Session;

/// A service with made-up tools. The list never calls one.
struct Service {
    id: &'static str,
    name: &'static str,
    status: PluginConnectorStatus,
    tools: Vec<(&'static str, ToolKind)>,
}

impl ReadServer for Service {
    fn display_name(&self) -> Option<&str> {
        Some(self.name)
    }

    fn setup_status(
        &self,
        _: &Workspace,
    ) -> Result<Option<PluginConnectorStatus>, ticketd_core::Error> {
        Ok(Some(self.status))
    }

    fn tools(&self) -> Vec<ReadTool> {
        self.tools
            .iter()
            .map(|(tool, _)| ReadTool {
                connector: Cow::Borrowed(self.id),
                tool: Cow::Borrowed(*tool),
                description: Cow::Borrowed("A made-up tool."),
                input: json!({}),
            })
            .collect()
    }

    fn policy_tools(
        &self,
        _: &Workspace,
    ) -> Result<Vec<ReviewedConnectorTool>, ticketd_core::Error> {
        Ok(self
            .tools
            .iter()
            .map(|(tool, kind)| {
                ReviewedConnectorTool::new(self.id, tool, "A made-up tool.", *kind, &Value::Null)
            })
            .collect())
    }

    fn prepare(
        &self,
        _: &str,
        _: serde_json::Map<String, Value>,
    ) -> Result<PreparedRead, ReadError> {
        unreachable!("the list calls no service")
    }

    fn read<'a>(
        &'a self,
        _: &'a PreparedRead,
        _: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
        unreachable!("the list calls no service")
    }
}

fn opener(path: &Path) -> OpenWorkspaceFn {
    let session = Arc::new(Session::new());
    let path = path.to_owned();
    Arc::new(move || session.open(|| Workspace::open(&path)))
}

fn closed() -> OpenWorkspaceFn {
    Arc::new(|| Err(ticketd_core::Error::Chat("closed for this test".into())))
}

fn registry(open: OpenWorkspaceFn) -> Arc<TerminalRegistry> {
    // An empty zsh config folder keeps a developer's own title out of the list.
    static EMPTY: std::sync::LazyLock<tempfile::TempDir> =
        std::sync::LazyLock::new(|| tempfile::tempdir().unwrap());
    Arc::new(
        TerminalRegistry::new(open, Arc::new(|| None)).with_shell_env(vec![(
            "ZDOTDIR".into(),
            EMPTY.path().as_os_str().to_owned(),
        )]),
    )
}

fn broker(open: OpenWorkspaceFn, services: Vec<Service>) -> Arc<ReadBroker> {
    let servers: HashMap<&'static str, Arc<dyn ReadServer>> = services
        .into_iter()
        .map(|service| (service.id, Arc::new(service) as Arc<dyn ReadServer>))
        .collect();
    Arc::new(ReadBroker::new(open, servers))
}

struct Fixture {
    dir: tempfile::TempDir,
    open: OpenWorkspaceFn,
    chat: String,
    handover: String,
    ticket: String,
    plan: String,
    unlinked: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Test payment retries").unwrap().id;
    let unlinked = workspace.create_ticket("Something else").unwrap().id;
    let plan = workspace.create_plan("Safer checkout").unwrap().id;
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: vec![
                    ChatLink {
                        kind: ChatLinkKind::Ticket,
                        id: ticket.clone(),
                    },
                    ChatLink {
                        kind: ChatLinkKind::Plan,
                        id: plan.clone(),
                    },
                ],
            },
        )
        .unwrap()
        .id;
    let handover = workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "begin".into(),
            chat_id: chat.clone(),
            to: HandoverTo {
                harness: Some("codex".into()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    Fixture {
        open: opener(&path),
        dir,
        chat,
        handover,
        ticket,
        plan,
        unlinked,
    }
}

impl Fixture {
    fn read(&self, terminals: &TerminalRegistry, broker: &ReadBroker) -> HandoverAccessView {
        read_access(&self.open, terminals, broker, &self.handover).unwrap()
    }

    async fn terminal(&self, registry: &TerminalRegistry, owner: MainObjectOwner) -> String {
        registry
            .spawn(
                owner,
                Some(self.dir.path().to_string_lossy().into_owned()),
                80,
                24,
                Arc::new(|_| true),
            )
            .await
            .unwrap()
            .id
    }
}

#[tokio::test]
async fn the_terminals_listed_are_the_ones_the_agent_can_read() {
    let f = fixture();
    let registry = registry(Arc::clone(&f.open));
    let broker = broker(Arc::clone(&f.open), Vec::new());
    let mut readable = Vec::new();
    for owner in [
        MainObjectOwner::Chat { id: f.chat.clone() },
        MainObjectOwner::Ticket {
            id: f.ticket.clone(),
        },
        MainObjectOwner::Plan { id: f.plan.clone() },
    ] {
        readable.push(f.terminal(&registry, owner).await);
    }
    f.terminal(
        &registry,
        MainObjectOwner::Ticket {
            id: f.unlinked.clone(),
        },
    )
    .await;
    let hidden = f
        .terminal(&registry, MainObjectOwner::Chat { id: f.chat.clone() })
        .await;
    registry.set_hidden_from_agents(&hidden, true).unwrap();

    let listed = |view: &HandoverAccessView| -> Vec<String> {
        view.terminals
            .as_ref()
            .unwrap()
            .iter()
            .map(|terminal| terminal.id.clone())
            .collect()
    };
    let before = f.read(&registry, &broker);
    assert_eq!(listed(&before), readable);
    let owners = resolve_allowed_owners(&f.open, &f.chat).unwrap();
    let agent_sees: Vec<String> = registry
        .list_for_owners(&owners)
        .into_iter()
        .map(|terminal| terminal.id)
        .collect();
    assert_eq!(listed(&before), agent_sees);

    registry.set_hidden_from_agents(&readable[1], true).unwrap();
    let after = f.read(&registry, &broker);
    assert_eq!(listed(&after), [readable[0].clone(), readable[2].clone()]);
    assert_ne!(after.parts, before.parts);
    registry.shutdown_all().await;
}

#[tokio::test]
async fn a_new_title_is_no_change_and_a_terminal_that_ends_is() {
    let f = fixture();
    let registry = registry(Arc::clone(&f.open));
    let broker = broker(Arc::clone(&f.open), Vec::new());
    let id = f
        .terminal(&registry, MainObjectOwner::Chat { id: f.chat.clone() })
        .await;
    let owners = resolve_allowed_owners(&f.open, &f.chat).unwrap();
    let listed = registry.list_for_owners(&owners);
    let before = access_parts(&f.open, &registry, &broker, &f.handover);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].id, format!("terminal:{id}"));
    assert_eq!(parts(Some(&listed), Some(&[])), before);

    // A program running in it renames it.
    let mut renamed = listed.clone();
    renamed[0].title = "busy".into();
    assert_eq!(parts(Some(&renamed), Some(&[])), before);

    let mut ended = listed;
    ended[0].status = TerminalStatus::Exited { code: 0 };
    let ended = parts(Some(&ended), Some(&[]));
    assert_eq!(ended.len(), 1);
    assert_ne!(ended, before);
    registry.shutdown_all().await;
}

#[test]
fn services_show_the_choice_for_each_kind_and_that_a_sign_in_ended() {
    let f = fixture();
    let service = |id, name, status, tools| Service {
        id,
        name,
        status,
        tools,
    };
    let broker = broker(
        Arc::clone(&f.open),
        vec![
            service(
                "tracker",
                "Tracker",
                PluginConnectorStatus::Connected,
                vec![
                    ("find", ToolKind::Read),
                    ("open", ToolKind::Read),
                    ("post", ToolKind::Send),
                    ("edit", ToolKind::Change),
                    ("remove", ToolKind::Delete),
                ],
            ),
            service(
                "docs",
                "Docs",
                PluginConnectorStatus::SignInAgain,
                vec![("find", ToolKind::Read)],
            ),
            service(
                "empty",
                "Empty",
                PluginConnectorStatus::Connected,
                Vec::new(),
            ),
        ],
    );
    let registry = registry(Arc::clone(&f.open));
    let settings = broker.tool_settings("tracker").unwrap();
    let key = |name: &str| {
        settings
            .iter()
            .find(|setting| setting.key.tool == name)
            .map(|setting| setting.key.clone())
    };
    broker
        .choose_tools("tracker", ToolKind::Read, key("open"), ToolChoice::Ask)
        .unwrap();
    broker
        .choose_tools("tracker", ToolKind::Change, key("edit"), ToolChoice::Block)
        .unwrap();

    let view = f.read(&registry, &broker);
    let services = view.services.unwrap();
    let listed: Vec<_> = services
        .iter()
        .map(|service| (service.name.as_str(), service.state, service.choices))
        .collect();
    assert_eq!(
        listed,
        [
            (
                "Docs",
                HandoverServiceState::SignedOut,
                ToolKindChoices {
                    read: Some(KindChoice::Allow),
                    ..ToolKindChoices::default()
                }
            ),
            (
                "Tracker",
                HandoverServiceState::Ready,
                ToolKindChoices {
                    read: Some(KindChoice::Mixed),
                    send: Some(KindChoice::Ask),
                    change: Some(KindChoice::Block),
                    delete: Some(KindChoice::Ask),
                }
            ),
        ]
    );
    assert_eq!(view.unknown.len(), 2);
}

#[test]
fn a_part_that_cannot_be_read_says_so_and_the_rest_is_still_returned() {
    let f = fixture();
    let terminals_fail = f.read(
        &registry(closed()),
        &broker(Arc::clone(&f.open), Vec::new()),
    );
    assert!(terminals_fail.terminals.is_none());
    assert!(terminals_fail.folder.is_some());
    assert_eq!(terminals_fail.records.unwrap().len(), 2);
    assert_eq!(terminals_fail.services.unwrap().len(), 0);

    let services_fail = f.read(
        &registry(Arc::clone(&f.open)),
        &broker(
            closed(),
            vec![Service {
                id: "tracker",
                name: "Tracker",
                status: PluginConnectorStatus::Connected,
                tools: vec![("find", ToolKind::Read)],
            }],
        ),
    );
    assert!(services_fail.services.is_none());
    assert!(services_fail.folder.is_some());
    assert_eq!(services_fail.terminals.unwrap().len(), 0);
}

#[path = "handover_agreement_tests.rs"]
mod agreement;
