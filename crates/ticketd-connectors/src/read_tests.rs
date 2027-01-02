#![allow(clippy::unwrap_used)]

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use ticketd_core::app_channel::{AppCommand, AppReply};
use ticketd_core::connector_calls::{
    CallPage, CallState, CallStep, ConnectorAction, STEP_RECORD, ToolChoice,
};
use ticketd_core::connector_setup::ToolKind;
use ticketd_core::{
    ChatItem, ChatObservation, ChatToolState, NewChat, Workspace, WorkspaceSession,
};
use tokio::sync::{Notify, Semaphore};
use uuid::Uuid;

use super::reads::{
    ChangeApproval, PreparedRead, ReadAdmission, ReadAnswer, ReadBroker, ReadCaller, ReadError,
    ReadPermit, ReadServer, ReadTool,
};

struct SlowService {
    arrived: Notify,
    release: Semaphore,
    reads: AtomicUsize,
}

impl ReadServer for SlowService {
    fn tools(&self) -> Vec<ReadTool> {
        vec![ReadTool {
            connector: "fixture".into(),
            tool: "read_note".into(),
            description: "Read one synthetic note".into(),
            input: json!({"type": "object", "properties": {"id": {"type": "string"}}}),
        }]
    }

    fn prepare(&self, _: &str, input: Map<String, Value>) -> Result<PreparedRead, ReadError> {
        assert_eq!(input["id"], "/notes/42");
        Ok(PreparedRead {
            tool: "read_note".into(),
            place: "Release note".into(),
            target: "Release note".into(),
            input,
        })
    }

    fn read<'a>(
        &'a self,
        _: &'a PreparedRead,
        permit: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            self.arrived.notify_one();
            let _release = self.release.acquire().await.unwrap();
            permit.while_current(|| self.reads.fetch_add(1, Ordering::SeqCst))?;
            Ok(ReadAnswer {
                text: format!("{}é😀", "a".repeat(24_999)),
                link: None,
                target: None,
            })
        })
    }
}

fn admission(chat: &str) -> ReadAdmission {
    ReadAdmission {
        change_approval: None,
        unattended_refusal: None,
        caller: ReadCaller {
            chat_id: chat.to_owned(),
            participant_id: None,
            run_id: None,
            agent_id: None,
            turn_id: None,
            advice_lead_chat_id: None,
        },
        while_current: Arc::new(|effect| {
            effect();
            true
        }),
    }
}

fn read_call(connector: &str) -> AppCommand {
    ConnectorAction::Call {
        connector: connector.into(),
        tool: "read_note".into(),
        input: Map::new(),
        set: vec!["id=/notes/42".into()],
        again: false,
    }
    .command()
    .unwrap()
}

fn read_result(id: Uuid, from: usize) -> AppCommand {
    ConnectorAction::Result { id, from }.command().unwrap()
}

fn page(reply: AppReply) -> CallPage {
    let AppReply::Success { output } = reply else {
        panic!("expected a structured connector result, got {reply:?}");
    };
    serde_json::from_value(output).unwrap()
}

fn setup() -> (
    tempfile::TempDir,
    Workspace,
    String,
    Arc<SlowService>,
    Arc<ReadBroker>,
) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: folder.path().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: "test-turn".into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    let session = WorkspaceSession::for_file(path).unwrap();
    let service = Arc::new(SlowService {
        arrived: Notify::new(),
        release: Semaphore::new(0),
        reads: AtomicUsize::new(0),
    });
    let broker = Arc::new(ReadBroker::new(
        Arc::new(move || session.workspace()),
        [("fixture", service.clone() as Arc<dyn ReadServer>)].into(),
    ));
    (folder, workspace, chat.id, service, broker)
}

#[tokio::test]
async fn an_interrupted_command_leaves_one_paged_read_and_one_record_in_its_own_chat() {
    let (_folder, workspace, chat_id, service, broker) = setup();
    let caller = admission(&chat_id);
    let request = read_call("fixture");
    let id = request.id;
    let first_command = tokio::spawn(broker.clone().answers(caller.clone(), request));
    tokio::time::timeout(Duration::from_secs(5), service.arrived.notified())
        .await
        .unwrap();
    first_command.abort();
    assert!(first_command.await.unwrap_err().is_cancelled());

    let unavailable = broker
        .clone()
        .answers(admission("some-other-chat"), read_result(id, 0))
        .await;
    assert!(matches!(
        unavailable,
        AppReply::Error { code, .. } if code == "result_unavailable"
    ));

    let before_read = workspace.change_token().unwrap();
    service.release.add_permits(1);
    let first = page(
        broker
            .clone()
            .answers(caller.clone(), read_result(id, 0))
            .await,
    );
    assert!(
        workspace.change_token().unwrap() > before_read,
        "Plugins must refresh Recent activity when a read completes"
    );
    assert_eq!(first.id, id);
    assert_eq!(first.state, CallState::Made);
    assert_eq!(first.more, Some(25_000));
    assert!(first.answer.unwrap().ends_with('é'));
    let last = page(
        broker
            .clone()
            .answers(caller.clone(), read_result(id, first.more.unwrap()))
            .await,
    );
    assert_eq!(last.id, id);
    assert_eq!(last.more, None);
    assert_eq!(last.answer.as_deref(), Some("😀"));

    let repeated = read_call("FIXTURE");
    let alias = repeated.id;
    let repeat = page(broker.clone().answers(caller.clone(), repeated).await);
    assert_eq!(repeat.id, id);
    let result_from_alias = page(broker.answers(caller, read_result(alias, 25_000)).await);
    assert_eq!(result_from_alias.answer.as_deref(), Some("😀"));
    assert_eq!(service.reads.load(Ordering::SeqCst), 1);

    let items = workspace.chat_snapshot(&chat_id, 30).unwrap().items;
    let mut steps = items.iter().filter_map(|item| match item {
        ChatItem::Tool(tool) if tool.name == STEP_RECORD => Some(tool),
        _ => None,
    });
    let step = steps.next().unwrap();
    assert!(steps.next().is_none());
    assert_eq!(step.id, format!("ticketd:connector:{id}"));
    assert_eq!(step.turn_id.as_deref(), Some("test-turn"));
    assert_eq!(step.state, ChatToolState::Completed);
    assert_eq!(step.output, None);
    assert_eq!(
        serde_json::from_str::<CallStep>(&step.input).unwrap(),
        CallStep {
            blocked: false,
            connector: "fixture".into(),
            tool: "read_note".into(),
            target: "Release note".into(),
            why: None,
            recovery: None,
            limit: None,
        },
    );
}

#[tokio::test]
async fn stopping_a_chat_before_transport_refuses_the_read_even_after_a_new_admission() {
    let (_folder, workspace, chat_id, service, broker) = setup();
    let active = Arc::new(Mutex::new(true));
    let active_until_stop = active.clone();
    let stopped_caller = ReadAdmission {
        while_current: Arc::new(move |effect| {
            let is_current = active_until_stop.lock().unwrap();
            if *is_current {
                effect();
            }
            *is_current
        }),
        ..admission(&chat_id)
    };
    let request = read_call("fixture");
    let id = request.id;
    let command = tokio::spawn(broker.clone().answers(stopped_caller, request));
    tokio::time::timeout(Duration::from_secs(5), service.arrived.notified())
        .await
        .unwrap();

    *active.lock().unwrap() = false;
    service.release.add_permits(1);
    let original = tokio::time::timeout(Duration::from_secs(5), command)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        original,
        AppReply::Error { code, .. } if code == "inactive_session"
    ));

    let outcome = page(
        broker
            .answers(admission(&chat_id), read_result(id, 0))
            .await,
    );
    assert_eq!(outcome.state, CallState::NotMade);
    assert_eq!(outcome.answer, None);
    assert_eq!(service.reads.load(Ordering::SeqCst), 0);
    assert!(workspace.has_connector_call(&chat_id, None, id).unwrap());
}

#[tokio::test]
async fn an_unavailable_workspace_is_distinct_from_a_chat_without_an_active_turn() {
    let service = Arc::new(SlowService {
        arrived: Notify::new(),
        release: Semaphore::new(0),
        reads: AtomicUsize::new(0),
    });
    let unavailable = Arc::new(ReadBroker::new(
        Arc::new(|| Err(ticketd_core::Error::Chat("private fixture detail".into()))),
        [("fixture", service.clone() as Arc<dyn ReadServer>)].into(),
    ));
    let reply = unavailable
        .answers(admission("fixture-chat"), read_call("fixture"))
        .await;
    assert!(matches!(&reply, AppReply::Error { code, .. } if code == "workspace_error"));
    assert!(!format!("{reply:?}").contains("private fixture detail"));

    let (_folder, mut workspace, chat, _service, broker) = setup();
    workspace
        .record_chat_observations(
            &chat,
            vec![ChatObservation::TurnEnded {
                turn_id: "test-turn".into(),
                state: ticketd_core::ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    assert!(matches!(
        broker.answers(admission(&chat), read_call("fixture")).await,
        AppReply::Error { code, .. } if code == "no_active_chat"
    ));
    assert_eq!(service.reads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn blocking_a_read_while_it_waits_prevents_the_transport_effect() {
    use ticketd_core::{connector_calls::ToolChoice, connector_setup::ToolKind};

    let (_folder, workspace, chat, service, broker) = setup();
    let pending = tokio::spawn(
        broker
            .clone()
            .answers(admission(&chat), read_call("fixture")),
    );
    tokio::time::timeout(Duration::from_secs(5), service.arrived.notified())
        .await
        .unwrap();
    broker
        .choose_tools("fixture", ToolKind::Read, None, ToolChoice::Block)
        .unwrap();
    service.release.add_permits(1);

    assert_eq!(page(pending.await.unwrap()).state, CallState::Blocked);
    assert_eq!(service.reads.load(Ordering::SeqCst), 0);
    let history = workspace.chat_snapshot(&chat, 20).unwrap();
    assert!(
        history
            .items
            .iter()
            .any(|item| matches!(item, ChatItem::Tool(tool)
        if serde_json::from_str::<CallStep>(&tool.input).is_ok_and(|step| step.blocked)))
    );
}

#[tokio::test]
async fn failed_read_approval_save_reports_workspace_recovery_without_dispatch() {
    let (_folder, workspace, chat, service, broker) = setup();
    broker
        .choose_tools("fixture", ToolKind::Read, None, ToolChoice::Ask)
        .unwrap();
    let mut caller = admission(&chat);
    caller.caller.turn_id = Some("test-turn".into());
    let asked = Arc::new(AtomicUsize::new(0));
    caller.change_approval = Some(ChangeApproval {
        while_current: caller.while_current.clone(),
        ask: Arc::new({
            let asked = asked.clone();
            move |_| {
                asked.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err(ReadError::APPROVAL_NOT_SAVED) })
            }
        }),
    });
    // Let the fixture finish if the broker unexpectedly invokes the read.
    service.release.add_permits(1);
    let request = read_call("fixture");
    let id = request.id;
    let outcome = page(broker.answers(caller, request).await);
    assert_eq!(outcome.id, id);
    assert_eq!(outcome.state, CallState::NotMade);
    assert_eq!(
        outcome.why.as_deref(),
        Some("Could not save the approval prompt in the Workspace.")
    );
    assert_eq!(
        outcome.next.as_deref(),
        Some("Check the Workspace before asking again.")
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(service.reads.load(Ordering::SeqCst), 0);

    let items = workspace.chat_snapshot(&chat, 20).unwrap().items;
    let step = items
        .iter()
        .find_map(|item| match item {
            ChatItem::Tool(tool)
                if tool.name == STEP_RECORD && tool.id == format!("ticketd:connector:{id}") =>
            {
                Some(serde_json::from_str::<CallStep>(&tool.input).unwrap())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(step.why, outcome.why);
}
