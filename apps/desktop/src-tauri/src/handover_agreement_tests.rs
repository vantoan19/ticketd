//! What the list says the next Agent can open is what its calls are answered with, and
//! the Agent before it is answered nothing once it was released.

use std::sync::{Mutex, Weak};
use std::time::Duration;

use ticketd_chat_host::{
    CallerAdmission, Capabilities, Capability, ChatHost, EventKind, NativeTurnId, SendMode,
    TurnOutcome,
};
use ticketd_connectors::reads::{ChangeApproval, ReadAdmission};
use ticketd_core::{
    HandoverPhase, HandoverWait, SendHandover,
    app_channel::{AppReply, CallerClaims, SessionSecret},
    connector_calls::{CallPage, CallState, ConnectorAction},
    harnesses::ANTIGRAVITY,
    terminal_ipc::TerminalIpcAction,
};
use ticketd_test_support::chat::FakeAdapter;

use super::*;
use crate::terminal::ipc::process_request;

/// A made-up service whose one tool answers.
struct Answering(Service);

impl ReadServer for Answering {
    fn display_name(&self) -> Option<&str> {
        self.0.display_name()
    }

    fn setup_status(
        &self,
        workspace: &Workspace,
    ) -> Result<Option<PluginConnectorStatus>, ticketd_core::Error> {
        self.0.setup_status(workspace)
    }

    fn tools(&self) -> Vec<ReadTool> {
        self.0.tools()
    }

    fn policy_tools(
        &self,
        workspace: &Workspace,
    ) -> Result<Vec<ReviewedConnectorTool>, ticketd_core::Error> {
        self.0.policy_tools(workspace)
    }

    fn prepare(
        &self,
        _: &str,
        input: serde_json::Map<String, Value>,
    ) -> Result<PreparedRead, ReadError> {
        Ok(PreparedRead {
            tool: "find".into(),
            place: "A made-up place".into(),
            target: "A made-up place".into(),
            input,
        })
    }

    fn read<'a>(
        &'a self,
        _: &'a PreparedRead,
        permit: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            permit.check()?;
            Ok(ReadAnswer {
                text: "found".into(),
                link: None,
                target: None,
            })
        })
    }
}

fn answering(id: &'static str) -> (&'static str, Arc<dyn ReadServer>) {
    let service = Answering(Service {
        id,
        name: id,
        status: PluginConnectorStatus::Connected,
        tools: vec![("find", ToolKind::Read)],
    });
    (id, Arc::new(service))
}

const CHOICES: [(&str, ToolChoice, KindChoice); 3] = [
    ("allowed", ToolChoice::Allow, KindChoice::Allow),
    ("asked", ToolChoice::Ask, KindChoice::Ask),
    ("blocked", ToolChoice::Block, KindChoice::Block),
];

async fn until(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out: {what}"));
}

async fn terminal_call(
    registry: &Arc<TerminalRegistry>,
    caller: &CallerAdmission,
    action: TerminalIpcAction,
) -> AppReply {
    process_request(Arc::clone(registry), caller.clone(), action.command()).await
}

fn read_of(terminal: &str) -> TerminalIpcAction {
    TerminalIpcAction::Read {
        terminal_id: terminal.to_owned(),
        offset: None,
        limit: None,
    }
}

/// Calls the service's tool as the app channel does. Every question is declined and
/// noted in `asked`.
async fn service_call(
    broker: &Arc<ReadBroker>,
    caller: &CallerAdmission,
    service: &str,
    asked: &Arc<Mutex<Vec<String>>>,
) -> AppReply {
    let (while_current, approving) = (caller.clone(), caller.clone());
    let asked = Arc::clone(asked);
    let admission = ReadAdmission {
        caller: caller.caller(),
        unattended_refusal: None,
        change_approval: Some(ChangeApproval {
            ask: Arc::new(move |approval| {
                asked.lock().unwrap().push(approval.service);
                Box::pin(async { Ok(Some(false)) })
            }),
            while_current: Arc::new(move |effect| approving.with_admission(effect).is_ok()),
        }),
        while_current: Arc::new(move |effect| while_current.with_admission(effect).is_ok()),
    };
    let command = ConnectorAction::Call {
        connector: service.into(),
        tool: "find".into(),
        input: serde_json::Map::new(),
        set: Vec::new(),
        again: false,
    }
    .command()
    .unwrap();
    Arc::clone(broker).answers(admission, command).await
}

fn outcome(reply: AppReply) -> CallState {
    let AppReply::Success { output } = reply else {
        panic!("expected a connector result, got {reply:?}");
    };
    serde_json::from_value::<CallPage>(output).unwrap().state
}

fn refused(reply: &AppReply) -> bool {
    matches!(reply, AppReply::Error { .. })
}

#[tokio::test]
async fn what_is_listed_is_what_the_calls_answer_and_the_agent_before_gets_nothing() {
    let f = fixture();
    // The fixture's handoff is not the one under test.
    let mut workspace = (f.open)().unwrap();
    workspace.cancel_chat_handover(&f.handover).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: f.dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: vec![
                    ChatLink {
                        kind: ChatLinkKind::Ticket,
                        id: f.ticket.clone(),
                    },
                    ChatLink {
                        kind: ChatLinkKind::Plan,
                        id: f.plan.clone(),
                    },
                ],
            },
        )
        .unwrap()
        .id;

    let registry = registry(Arc::clone(&f.open));
    let mut readable = Vec::new();
    for owner in [
        MainObjectOwner::Chat { id: chat.clone() },
        MainObjectOwner::Ticket {
            id: f.ticket.clone(),
        },
        MainObjectOwner::Plan { id: f.plan.clone() },
    ] {
        readable.push(f.terminal(&registry, owner).await);
    }
    let unlinked = f
        .terminal(
            &registry,
            MainObjectOwner::Ticket {
                id: f.unlinked.clone(),
            },
        )
        .await;
    let hidden = f
        .terminal(&registry, MainObjectOwner::Chat { id: chat.clone() })
        .await;
    registry.set_hidden_from_agents(&hidden, true).unwrap();

    // Each readable terminal shows words that only its output has.
    for terminal in &readable {
        #[cfg(unix)]
        let print: &[u8] = b"printf 'SHOWN-%s\\n' 'IN-TERMINAL'\n";
        #[cfg(windows)]
        let print: &[u8] = b"echo SHOWN-^I^N-^T^E^R^M^I^N^A^L\r\n";
        registry.write(terminal, print).unwrap();
        until("the terminal printed", || {
            registry
                .read_output_paged(terminal, None, None)
                .unwrap()
                .lines
                .join("\n")
                .contains("SHOWN-IN-TERMINAL")
        })
        .await;
    }

    let broker = Arc::new(ReadBroker::new(
        Arc::clone(&f.open),
        CHOICES.map(|(id, ..)| answering(id)).into_iter().collect(),
    ));
    for (id, choice, _) in CHOICES {
        let key = broker.tool_settings(id).unwrap()[0].key.clone();
        broker
            .choose_tools(id, ToolKind::Read, Some(key), choice)
            .unwrap();
    }

    let session =
        ticketd_core::WorkspaceSession::for_file(f.dir.path().join("workspace.sqlite3")).unwrap();
    let from = FakeAdapter::codex();
    let to = FakeAdapter::new(
        &ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unknown {
                reason: String::new(),
            },
        },
    );
    let host = ChatHost::new(
        Arc::new(move || session.workspace()),
        vec![Arc::new(from.clone()), Arc::new(to.clone())],
    )
    .unwrap();

    // The Agent before: its program is answered while it works.
    host.send(&chat, None, "Build it.", SendMode::Auto)
        .await
        .unwrap();
    until("the first message is taken", || {
        (f.open)()
            .unwrap()
            .chat(&chat)
            .unwrap()
            .active_turn
            .is_some()
    })
    .await;
    let proof: Option<SessionSecret> = from.opens()[0].secret;
    let before = host.admit_caller(proof, &CallerClaims::default()).unwrap();
    assert!(!refused(
        &terminal_call(&registry, &before, TerminalIpcAction::List).await
    ));
    assert!(
        from.emit(EventKind::TurnEnded {
            turn: NativeTurnId::new("turn-1"),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await
    );
    until("the Turn has ended", || {
        (f.open)()
            .unwrap()
            .chat(&chat)
            .unwrap()
            .active_turn
            .is_none()
    })
    .await;

    let begin = BeginHandover {
        request_id: "switch".into(),
        chat_id: chat.clone(),
        to: HandoverTo {
            harness: Some("antigravity".into()),
            ..HandoverTo::default()
        },
        timing: HandoverTiming::Now,
        cancel_restart: None,
    };
    // Held with no message, so the release can be looked at before anything is sent.
    let handover = {
        let mut workspace = (f.open)().unwrap();
        let id = workspace.begin_chat_handover(&begin).unwrap().id;
        workspace
            .hold_chat_handover(&id, HandoverWait::Reopened, None)
            .unwrap();
        id
    };
    host.notify_changed(&chat).await.unwrap();
    until("the Chat is released", || {
        (f.open)().unwrap().chat_handover(&handover).unwrap().phase == HandoverPhase::Review
    })
    .await;

    // Released, and no other program opened yet: the proof is worth nothing already.
    assert!(to.opens().is_empty());
    assert!(before.check().is_err());
    assert!(host.admit_caller(proof, &CallerClaims::default()).is_err());
    assert!(refused(
        &terminal_call(&registry, &before, TerminalIpcAction::List).await
    ));

    // The list, then a message sent with the Plan's record left out of the message.
    let view = read_access(&f.open, &registry, &broker, &handover).unwrap();
    let listed: Vec<String> = view
        .terminals
        .unwrap()
        .into_iter()
        .map(|terminal| terminal.id)
        .collect();
    assert_eq!(listed, readable);
    let services: Vec<(String, Option<KindChoice>)> = view
        .services
        .unwrap()
        .into_iter()
        .map(|service| (service.connector, service.choices.read))
        .collect();
    assert_eq!(
        services,
        CHOICES.map(|(id, _, said)| (id.to_owned(), Some(said)))
    );
    let review = (f.open)().unwrap().chat_handover_review(&handover).unwrap();
    let plan_record = format!("chat:{chat}:record:plan:{}", f.plan);
    assert!(review.sections.iter().any(|s| s.id == plan_record));
    host.cancel_handover(&handover).await.unwrap();
    let handover = host
        .send_handover(SendHandover {
            begin: BeginHandover {
                request_id: "send".into(),
                ..begin
            },
            text: "Check it.".into(),
            files: Vec::new(),
            left_out: vec![plan_record],
            edits: Vec::new(),
            account: None,
            links: Vec::new(),
            desktop_access: Default::default(),
        })
        .await
        .unwrap()
        .id;
    until("the next Agent is working", || {
        let workspace = (f.open)().unwrap();
        workspace.chat_handover(&handover).unwrap().phase == HandoverPhase::Accepted
            && workspace.chat(&chat).unwrap().active_turn.is_some()
    })
    .await;

    // Nothing shown in a terminal went along, and neither did the Plan left out, which
    // stays linked to the Chat.
    let sent = format!("{:?}", to.written());
    assert!(!sent.contains("SHOWN-IN-TERMINAL"), "{sent}");
    assert!(!sent.contains("Safer checkout"), "{sent}");
    let links = (f.open)().unwrap().chat(&chat).unwrap().links;
    assert!(links.iter().any(|link| link.id == f.plan), "{links:?}");

    // The Agent that arrived is answered as the list said, the left-out Plan's too.
    let after = host
        .admit_caller(to.opens()[0].secret, &CallerClaims::default())
        .unwrap();
    let AppReply::Success { output } =
        terminal_call(&registry, &after, TerminalIpcAction::List).await
    else {
        panic!("the next Agent could not list terminals");
    };
    let seen: Vec<&str> = output
        .as_array()
        .unwrap()
        .iter()
        .map(|terminal| terminal["id"].as_str().unwrap())
        .collect();
    assert_eq!(seen, listed);
    for terminal in &readable {
        let reply = terminal_call(&registry, &after, read_of(terminal)).await;
        assert!(!refused(&reply), "{reply:?}");
    }
    for terminal in [&hidden, &unlinked] {
        assert!(refused(
            &terminal_call(&registry, &after, read_of(terminal)).await
        ));
    }
    let asked = Arc::new(Mutex::new(Vec::new()));
    let allowed = service_call(&broker, &after, "allowed", &asked).await;
    assert_eq!(outcome(allowed), CallState::Made);
    assert!(asked.lock().unwrap().is_empty());
    let declined = service_call(&broker, &after, "asked", &asked).await;
    assert_ne!(outcome(declined), CallState::Made);
    assert_eq!(*asked.lock().unwrap(), ["asked"]);
    let blocked = service_call(&broker, &after, "blocked", &asked).await;
    assert_eq!(outcome(blocked), CallState::Blocked);

    // A copy of the old proof, used while the next program is open.
    assert!(host.admit_caller(proof, &CallerClaims::default()).is_err());
    assert!(refused(
        &terminal_call(&registry, &before, read_of(&readable[0])).await
    ));
    assert!(refused(
        &service_call(&broker, &before, "allowed", &asked).await
    ));
    registry.shutdown_all().await;
}

#[tokio::test]
async fn waiting_handover_stops_when_an_omitted_plan_terminal_becomes_visible() {
    waiting_terminal_access_case(TerminalChange::Visible).await;
}

#[tokio::test]
async fn waiting_handover_stops_when_an_omitted_plan_terminal_becomes_hidden() {
    waiting_terminal_access_case(TerminalChange::Hidden).await;
}

#[tokio::test]
async fn waiting_handover_stops_when_the_approved_terminal_list_is_missing() {
    waiting_terminal_access_case(TerminalChange::MissingApproval).await;
}

#[tokio::test]
async fn a_waiting_handover_proceeds_when_only_an_unlinked_terminal_changes() {
    waiting_terminal_access_case(TerminalChange::Unlinked).await;
}

#[tokio::test]
async fn waiting_handover_stops_when_live_terminal_access_cannot_be_checked() {
    waiting_terminal_access_case(TerminalChange::Unavailable).await;
}

#[derive(Clone, Copy)]
enum TerminalChange {
    Visible,
    Hidden,
    Unlinked,
    MissingApproval,
    Unavailable,
}

async fn waiting_terminal_access_case(change: TerminalChange) {
    let hidden_at_send = match change {
        TerminalChange::MissingApproval => None,
        TerminalChange::Hidden => Some(false),
        TerminalChange::Visible | TerminalChange::Unlinked | TerminalChange::Unavailable => {
            Some(true)
        }
    };

    let f = fixture_for("codex", "antigravity");
    (f.open)()
        .unwrap()
        .cancel_chat_handover(&f.handover)
        .unwrap();
    let registry = registry(Arc::clone(&f.open));
    let owner = match change {
        TerminalChange::Unlinked => MainObjectOwner::Ticket {
            id: f.unlinked.clone(),
        },
        _ => MainObjectOwner::Plan { id: f.plan.clone() },
    };
    let terminal = f.terminal(&registry, owner).await;
    if let Some(hidden) = hidden_at_send {
        registry.set_hidden_from_agents(&terminal, hidden).unwrap();
    }
    let owners = resolve_allowed_owners(&f.open, &f.chat).unwrap();
    let session =
        ticketd_core::WorkspaceSession::for_file(f.dir.path().join("workspace.sqlite3")).unwrap();
    let from = FakeAdapter::codex();
    let to = FakeAdapter::new(
        &ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unknown {
                reason: String::new(),
            },
        },
    );
    let host = ChatHost::new(
        Arc::new(move || session.workspace()),
        vec![Arc::new(from.clone()), Arc::new(to.clone())],
    )
    .unwrap();
    let reader = if matches!(change, TerminalChange::Unavailable) {
        Weak::new()
    } else {
        Arc::downgrade(&registry)
    };
    host.set_handover_terminal_source(terminal_source(reader));
    host.send(&f.chat, None, "Build it.", SendMode::Auto)
        .await
        .unwrap();
    until("the source is working", || {
        (f.open)()
            .unwrap()
            .chat(&f.chat)
            .unwrap()
            .active_turn
            .is_some()
    })
    .await;

    let text = "Check the retry path.";
    let saved = host
        .send_handover(SendHandover {
            begin: BeginHandover {
                request_id: "wait-for-source".into(),
                chat_id: f.chat.clone(),
                to: HandoverTo {
                    harness: Some("antigravity".into()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::AfterTurn,
                cancel_restart: None,
            },
            text: text.into(),
            files: Vec::new(),
            left_out: vec![format!("chat:{}:record:plan:{}", f.chat, f.plan)],
            edits: Vec::new(),
            account: None,
            links: Vec::new(),
            desktop_access: HandoverDesktopAccess {
                terminal_observations: hidden_at_send.map(|_| terminal_observations(&registry)),
                ..HandoverDesktopAccess::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(saved.phase, HandoverPhase::Waiting);
    if matches!(
        change,
        TerminalChange::Visible | TerminalChange::Hidden | TerminalChange::Unlinked
    ) {
        let hidden = hidden_at_send.unwrap();
        assert_eq!(registry.list_for_owners(&owners).is_empty(), hidden);
        registry.set_hidden_from_agents(&terminal, !hidden).unwrap();
        assert_eq!(
            registry.list_for_owners(&owners).is_empty(),
            !hidden || matches!(change, TerminalChange::Unlinked)
        );
    }
    assert!(
        from.emit(EventKind::TurnEnded {
            turn: NativeTurnId::new("turn-1"),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await
    );
    let read = || (f.open)().unwrap().chat_handover(&saved.id).unwrap();
    until("the host held or delivered the handoff", || {
        let row = read();
        row.waits.is_some() || row.phase == HandoverPhase::Accepted
    })
    .await;
    let row = read();
    if matches!(change, TerminalChange::Unlinked) {
        assert_eq!(row.phase, HandoverPhase::Accepted, "{row:?}");
        assert_eq!(to.opens().len(), 1);
    } else {
        assert_eq!(row.waits, Some(HandoverWait::Changed), "{row:?}");
        let expected = match change {
            TerminalChange::Unavailable => "Terminal access could not be checked",
            _ => "Terminal access",
        };
        assert!(
            row.refusal.as_deref().unwrap().contains(expected),
            "{row:?}"
        );
        assert_eq!(row.draft, text);
        assert!(to.opens().is_empty());
    }

    if matches!(change, TerminalChange::Visible) {
        // The notice covers this precise set of readable terminals.
        let started = host
            .start_handover_with_access(
                &saved.id,
                row.wait_revision,
                terminal_source(Arc::downgrade(&registry))(),
            )
            .await
            .unwrap();
        assert!(started.waits.is_none(), "{started:?}");
        until("the destination accepted the confirmed handoff", || {
            read().phase == HandoverPhase::Accepted
        })
        .await;
        assert_eq!(to.opens().len(), 1);
    }

    registry.shutdown_all().await;
}
