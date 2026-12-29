#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use ticketd_core::app_channel::{AppCommand, AppReply};
use ticketd_core::connector_calls::{
    CHANGE_STEP_RECORD, CallPage, CallState, ChangeOwner, ChangeStart, ConnectorAction,
    DEVELOPMENT_CONNECTOR, NewChange,
};
use ticketd_core::{
    ChatItem, ChatObservation, ChatToolState, ChatTurnState, NewChat, Workspace, WorkspaceSession,
};
use tokio::sync::{Notify, Semaphore};
use uuid::Uuid;

use crate::reads::{
    ChangeReply, DevelopmentChanges, PreparedChange, ReadAdmission, ReadAnswer, ReadBroker,
    ReadCaller, ReadError, ReadTool,
};

struct Service {
    sends: AtomicUsize,
    refused: AtomicBool,
    arrived: Notify,
    release: Arc<Semaphore>,
}

impl Default for Service {
    fn default() -> Self {
        Self {
            sends: AtomicUsize::new(0),
            refused: AtomicBool::new(false),
            arrived: Notify::new(),
            release: Arc::new(Semaphore::new(0)),
        }
    }
}

fn error(why: &'static str) -> ReadError {
    ReadError {
        code: "simulated",
        why: why.into(),
        next: "Inspect the note.",
    }
}

impl DevelopmentChanges for Service {
    fn tools(&self) -> Vec<ReadTool> {
        vec![ReadTool {
            connector: DEVELOPMENT_CONNECTOR,
            tool: "update_note",
            description: "Change a fixture note",
            input: json!({"type": "object", "properties": {
                "id": {"type": "string"}, "text": {"type": "string"}
            }}),
        }]
    }

    fn prepare(&self, _: &str, input: Map<String, Value>) -> Result<PreparedChange, ReadError> {
        Ok(PreparedChange {
            place: input["id"].as_str().unwrap().to_ascii_lowercase(),
            target: "Fixture note".into(),
            input,
        })
    }

    fn send_once(&self, call: PreparedChange) -> Result<ChangeReply, ReadError> {
        let text = call.input["text"].as_str().unwrap().to_owned();
        if text == "refused locally" && !self.refused.swap(true, Ordering::SeqCst) {
            return Err(error("Local refusal before transport."));
        }
        let n = self.sends.fetch_add(1, Ordering::SeqCst) + 1;
        self.arrived.notify_one();
        let release = self.release.clone();
        Ok(Box::pin(async move {
            if text == "hold reply" {
                let permit = release.acquire().await.unwrap();
                permit.forget();
            }
            if matches!(
                text.as_str(),
                "lost reply" | "401 after delivery" | "malformed reply"
            ) {
                return Err(error("No valid confirmation arrived."));
            }
            Ok(ReadAnswer {
                text: format!("Applied change {n}"),
                link: None,
                target: None,
            })
        }))
    }
}

struct Fixture {
    _folder: tempfile::TempDir,
    path: PathBuf,
    chat: String,
    service: Arc<Service>,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("workspace.sqlite3");
        let chat = new_chat(&path);
        Self {
            _folder: folder,
            path,
            chat,
            service: Arc::default(),
        }
    }

    fn broker(&self) -> Arc<ReadBroker> {
        let session = WorkspaceSession::for_file(&self.path).unwrap();
        Arc::new(
            ReadBroker::new(Arc::new(move || session.workspace()), Default::default())
                .with_development_changes(self.service.clone()),
        )
    }

    fn sends(&self) -> usize {
        self.service.sends.load(Ordering::SeqCst)
    }

    async fn arrived(&self) {
        tokio::time::timeout(Duration::from_secs(10), self.service.arrived.notified())
            .await
            .unwrap();
    }

    fn owner(&self, chat: &str) -> ChangeOwner {
        ChangeOwner {
            chat_id: chat.into(),
            run_id: None,
            generation: Workspace::open(&self.path)
                .unwrap()
                .chat_change_cursor()
                .unwrap()
                .0,
        }
    }

    fn workspace(&self) -> Workspace {
        Workspace::open(&self.path).unwrap()
    }
}

fn new_chat(path: &Path) -> String {
    let mut workspace = Workspace::open(path).unwrap();
    let id = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: path.parent().unwrap().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    start_turn(&mut workspace, &id);
    id
}

fn start_turn(workspace: &mut Workspace, chat: &str) {
    workspace
        .record_chat_observations(
            chat,
            vec![ChatObservation::TurnStarted {
                turn_id: Uuid::new_v4().to_string(),
                native_turn_id: None,
                origin: None,
            }],
        )
        .unwrap();
}

fn advance_turn(workspace: &mut Workspace, chat: &str) {
    let turn = workspace.chat(chat).unwrap().active_turn.unwrap().id;
    workspace
        .record_chat_observations(
            chat,
            vec![ChatObservation::TurnEnded {
                turn_id: turn,
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    start_turn(workspace, chat);
}

fn caller(chat: &str) -> ReadAdmission {
    ReadAdmission {
        caller: ReadCaller {
            chat_id: chat.into(),
            participant_id: None,
            run_id: None,
            agent_id: None,
            advice_lead_chat_id: None,
        },
        while_current: Arc::new(|effect| {
            effect();
            true
        }),
    }
}

fn request(connector: &str, place: &str, text: &str, again: bool) -> AppCommand {
    ConnectorAction::Call {
        connector: connector.into(),
        tool: "update_note".into(),
        input: Map::new(),
        set: vec![format!("id={place}"), format!("text={text}")],
        again,
    }
    .command()
    .unwrap()
}

fn result(id: Uuid) -> AppCommand {
    ConnectorAction::Result { id, from: 0 }.command().unwrap()
}

fn page(reply: AppReply) -> CallPage {
    let AppReply::Success { output } = reply else {
        panic!("expected a connector result, got {reply:?}");
    };
    serde_json::from_value(output).unwrap()
}

#[tokio::test]
async fn eight_commands_and_a_lost_waiter_share_one_durable_answer() {
    let fixture = Fixture::new();
    let broker = fixture.broker();
    let caller = caller(&fixture.chat);
    let first = request("development", "one", "hold reply", false);
    let id = first.id;
    let first_waiter = tokio::spawn(broker.clone().answers(caller.clone(), first));
    fixture.arrived().await;
    first_waiter.abort();

    let mut duplicates = Vec::new();
    for _ in 0..7 {
        let repeated = request("  DEVELOPMENT ", "one", "hold reply", false);
        let alias = repeated.id;
        duplicates.push((
            alias,
            tokio::spawn(broker.clone().answers(caller.clone(), repeated)),
        ));
    }
    fixture.service.release.add_permits(1);
    for (alias, duplicate) in duplicates {
        let repeated = page(duplicate.await.unwrap());
        assert_eq!(repeated.id, id);
        assert_eq!(repeated.answer.as_deref(), Some("Applied change 1"));
        assert_eq!(
            repeated.reused.as_deref(),
            Some("Reused the original change. Nothing was sent by this command.")
        );
        let reopened = page(
            fixture
                .broker()
                .answers(caller.clone(), result(alias))
                .await,
        );
        assert_eq!(reopened.id, id);
        assert_eq!(reopened.answer, repeated.answer);
    }
    assert_eq!(fixture.sends(), 1);
    assert_eq!(
        fixture
            .workspace()
            .pending_connector_change_notes(&fixture.chat)
            .unwrap()
            .len(),
        1
    );

    let other = new_chat(&fixture.path);
    assert!(matches!(
        broker.clone().answers(self::caller(&other), result(id)).await,
        AppReply::Error { code, .. } if code == "result_unavailable"
    ));
    fixture.service.release.add_permits(2);
    let again = page(
        broker
            .clone()
            .answers(
                caller.clone(),
                request("development", "one", "hold reply", true),
            )
            .await,
    );
    assert_eq!(again.answer.as_deref(), Some("Applied change 2"));
    advance_turn(&mut fixture.workspace(), &fixture.chat);
    let later = page(
        broker
            .answers(caller, request("development", "one", "hold reply", false))
            .await,
    );
    assert_eq!(later.answer.as_deref(), Some("Applied change 3"));
}

#[tokio::test]
async fn only_proven_non_delivery_permits_a_fresh_call_without_approval() {
    let fixture = Fixture::new();
    let broker = fixture.broker();
    let chat = &fixture.chat;
    let call = caller(chat);
    let request_refused = request("development", "clean", "refused locally", false);
    let refused = page(
        broker
            .clone()
            .answers(call.clone(), request_refused.clone())
            .await,
    );
    assert_eq!(refused.state, CallState::NotMade);
    assert_eq!(fixture.sends(), 0);
    let same_command = page(broker.clone().answers(call.clone(), request_refused).await);
    assert_eq!(same_command.state, CallState::NotMade);
    assert_eq!(fixture.sends(), 0);
    let safe = page(
        broker
            .clone()
            .answers(
                call.clone(),
                request("development", "clean", "refused locally", false),
            )
            .await,
    );
    assert_eq!(safe.state, CallState::Made);

    for (place, reply) in [
        ("loop", "lost reply"),
        ("unauthorized", "401 after delivery"),
        ("broken", "malformed reply"),
    ] {
        let uncertain = page(
            broker
                .clone()
                .answers(call.clone(), request("development", place, reply, false))
                .await,
        );
        assert_eq!(uncertain.state, CallState::NotConfirmed);
        assert!(uncertain.answer.is_none());
        let same = page(
            broker
                .clone()
                .answers(call.clone(), request("development", place, reply, false))
                .await,
        );
        assert_eq!(same.id, uncertain.id);
        assert_eq!(same.state, CallState::NotConfirmed);
    }
    assert_eq!(fixture.sends(), 4);
    advance_turn(&mut fixture.workspace(), chat);
    let later = page(
        broker
            .clone()
            .answers(
                call.clone(),
                request("development", "loop", "different wording", true),
            )
            .await,
    );
    assert_eq!(later.state, CallState::Blocked);
    let adviser = new_chat(&fixture.path);
    let mut advising = caller(&adviser);
    advising.caller.advice_lead_chat_id = Some(chat.clone());
    let retry = page(
        broker
            .answers(
                advising,
                request("DEVELOPMENT", "LOOP", "asked again by an adviser", true),
            )
            .await,
    );
    assert_eq!(retry.state, CallState::Blocked);
    assert_eq!(fixture.sends(), 4);
    assert_eq!(
        fixture
            .workspace()
            .pending_connector_change_notes(&adviser)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn lead_stop_refuses_a_queued_adviser_but_records_the_send_that_left() {
    let fixture = Fixture::new();
    let broker = fixture.broker();
    let advice = new_chat(&fixture.path);
    let live = Arc::new(Mutex::new(true));
    let mut advising = caller(&advice);
    advising.caller.advice_lead_chat_id = Some(fixture.chat.clone());
    advising.while_current = Arc::new({
        let live = live.clone();
        move |effect| {
            let active = live.lock().unwrap();
            if *active {
                effect();
            }
            *active
        }
    });
    let first = request("development", "one", "hold reply", false);
    let first_id = first.id;
    let first_call = tokio::spawn(broker.clone().answers(advising.clone(), first));
    fixture.arrived().await;
    let second = request("development", "two", "queued", false);
    let second_id = second.id;
    let second_call = tokio::spawn(broker.clone().answers(advising.clone(), second));
    let owner = fixture.owner(&advice);
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if fixture
                .workspace()
                .connector_change_result(&owner, second_id)
                .unwrap()
                .is_some()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    *live.lock().unwrap() = false;
    fixture.service.release.add_permits(1);
    for stopped in [first_call, second_call] {
        assert!(
            matches!(stopped.await.unwrap(), AppReply::Error { code, .. } if code == "inactive_session")
        );
    }

    let later = caller(&advice);
    assert_eq!(
        page(
            broker
                .clone()
                .answers(later.clone(), result(first_id))
                .await
        )
        .state,
        CallState::Made
    );
    assert_eq!(
        page(broker.answers(later, result(second_id)).await).state,
        CallState::NotMade
    );
    assert_eq!(fixture.sends(), 1);
    assert_eq!(
        fixture
            .workspace()
            .pending_connector_change_notes(&advice)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn startup_and_restore_end_each_crash_cut_without_claiming_again() {
    let fixture = Fixture::new();
    let mut workspace = fixture.workspace();
    let owner = fixture.owner(&fixture.chat);
    let turn = workspace
        .chat(&fixture.chat)
        .unwrap()
        .active_turn
        .unwrap()
        .id;
    let open = |fingerprint, place: &str| NewChange {
        id: Uuid::new_v4(),
        owner: owner.clone(),
        turn_id: turn.clone(),
        participant_id: None,
        agent_id: None,
        advice_lead_chat_id: None,
        connector: DEVELOPMENT_CONNECTOR,
        tool: "update_note",
        fingerprint: [fingerprint; 32],
        place: place.into(),
        target: place.into(),
        again: false,
    };
    let waiting = open(1, "Waiting cut");
    let sending = open(2, "Sending cut");
    for call in [&waiting, &sending] {
        assert!(matches!(
            workspace.open_connector_change(call, || true).unwrap(),
            ChangeStart::Opened
        ));
    }
    assert!(workspace.claim_connector_change(&sending, || true).unwrap());
    assert!(!workspace.claim_connector_change(&sending, || true).unwrap());

    let backup = fixture._folder.path().join("open.backup");
    workspace.backup(&backup).unwrap();
    workspace.recover_connector_changes().unwrap();
    workspace.recover_connector_changes().unwrap();
    for (call, state) in [
        (&waiting, CallState::NotMade),
        (&sending, CallState::NotConfirmed),
    ] {
        assert_eq!(
            workspace
                .connector_change_result(&owner, call.id)
                .unwrap()
                .unwrap()
                .state,
            state
        );
        assert!(!workspace.claim_connector_change(call, || true).unwrap());
    }
    assert_eq!(
        workspace
            .pending_connector_change_notes(&fixture.chat)
            .unwrap()
            .len(),
        2
    );
    drop(workspace);

    Workspace::restore(&fixture.path, &backup).unwrap();
    let workspace = fixture.workspace();
    let items = workspace.chat_snapshot(&fixture.chat, 30).unwrap().items;
    let steps: Vec<_> = items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == CHANGE_STEP_RECORD => Some(tool.state),
            _ => None,
        })
        .collect();
    assert_eq!(steps, vec![ChatToolState::Unknown; 2]);
    let notes = workspace
        .pending_connector_change_notes(&fixture.chat)
        .unwrap();
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().all(|(_, text)| text.contains("not confirmed")));
    let replaced = fixture.owner(&fixture.chat);
    assert!(
        workspace
            .connector_change_result(&owner, sending.id)
            .is_err()
    );
    assert!(
        workspace
            .connector_change_result(&replaced, sending.id)
            .unwrap()
            .is_none()
    );
}
