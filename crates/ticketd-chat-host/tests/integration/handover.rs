//! A pending handover holds a Chat: whatever way into its Harness is taken, nothing is
//! written and no program is opened or closed, until the handover is cancelled.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

mod after_turn;
mod r#continue;
mod release;
mod stop;
mod stop_program;
mod switch;

use crate::settle::{hold, sent_with, settle, sign_out, write_message};
use crate::supervisor::{recorded, settings};
use ticketd_chat_host::{
    Activity, AdviceCoordinator, ApprovalDecision, ChatHost, EventKind, HarnessAdapter, HostError,
    InteractionAnswer, InteractionKind, InteractionRequest, NativeRequestId, NativeSessionId,
    NativeSubAgentId, NativeTurnId, Refusal, ResumeMode, SendMode, SettingKey, SettingOutcome,
    StartSettings, SubAgentOutcome, SubAgentStart, TurnOutcome, WorkspaceOpener, with_advice,
};
use ticketd_core::{
    AgentChanges, AgentHarness, BeginHandover, ChatAttachmentContent, ChatDelivery, ChatHandover,
    ChatItem, ChatMessage, Error, HandoverTiming, HandoverTo, NewChat, RunsWith, Workspace,
    WorkspaceSession,
};
use ticketd_test_support::chat::{FakeAdapter, Written, chat_host_with_memory};
use ticketd_test_support::workspace::temp_workspace;

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    fake: FakeAdapter,
    host: ChatHost,
    chat: String,
}

fn opener(path: &std::path::Path) -> WorkspaceOpener {
    let session = WorkspaceSession::for_file(path).unwrap();
    Arc::new(move || session.workspace())
}

fn start_host(path: &std::path::Path, fake: &FakeAdapter) -> ChatHost {
    host_with(path, &[fake])
}

fn host_with(path: &std::path::Path, fakes: &[&FakeAdapter]) -> ChatHost {
    let adapters = fakes
        .iter()
        .map(|fake| Arc::new((*fake).clone()) as Arc<dyn HarnessAdapter>)
        .collect();
    let host = chat_host_with_memory(opener(path), adapters).unwrap();
    address_as_the_desktop_does(&host);
    host
}

/// Each message goes to whom it is for with what that Agent is given, and is held if
/// they may no longer answer.
fn address_as_the_desktop_does(host: &ChatHost) {
    host.set_addressing(with_advice(Arc::new(|core, chat, message| {
        core.address_chat_input(chat, message)
            .map_err(|error| error.to_string())
    })));
}

fn request(id: &str, chat: &str) -> BeginHandover {
    BeginHandover {
        cancel_restart: None,
        request_id: id.to_owned(),
        chat_id: chat.to_owned(),
        to: HandoverTo {
            harness: Some("antigravity".to_owned()),
            ..HandoverTo::default()
        },
        timing: HandoverTiming::AfterTurn,
    }
}

fn turn(id: &str) -> NativeTurnId {
    NativeTurnId::new(id)
}

fn held_error<T>(result: Result<T, HostError>) -> bool {
    matches!(result, Err(HostError::Core(Error::ChatHandoverPending(_))))
}

impl Fixture {
    fn new(fake: FakeAdapter) -> Self {
        ticketd_chat_host::test_hooks::raise_input_checkout_timeout();
        let (dir, path) = temp_workspace().unwrap();
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: ticketd_chat_host::HarnessAdapter::harness(&fake)
                        .key
                        .as_str()
                        .to_owned(),
                    execution_folder: dir.path().to_str().unwrap().to_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id;
        let host = start_host(&path, &fake);
        Self {
            _dir: dir,
            path,
            fake,
            host,
            chat,
        }
    }

    fn core(&self) -> Workspace {
        Workspace::open(&self.path).unwrap()
    }

    async fn begin(&self) -> ChatHandover {
        hold(&self.host, &self.path, request("handover", &self.chat)).await
    }

    async fn cancel(&self, handover: &ChatHandover) {
        self.host.cancel_handover(&handover.id).await.unwrap();
        settle(&self.host).await;
    }

    async fn resume_queue(&self) {
        self.host.resume_queue(&self.chat).await.unwrap();
        settle(&self.host).await;
    }

    async fn send(&self, text: &str) -> ChatMessage {
        let message = self
            .host
            .send(&self.chat, None, text, SendMode::Auto)
            .await
            .unwrap();
        settle(&self.host).await;
        message
    }

    async fn emit(&self, kind: EventKind) {
        assert!(self.fake.emit(kind).await);
        settle(&self.host).await;
    }

    async fn end_turn(&self) {
        self.emit(EventKind::TurnEnded {
            turn: turn("turn-1"),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await;
    }

    async fn live(&self) -> ticketd_chat_host::ChatLive {
        self.host.attach(&self.chat).await.unwrap().0.live
    }

    fn sent(&self) -> Vec<String> {
        self.fake
            .written()
            .into_iter()
            .filter_map(|written| match written {
                Written::Submit(submission) => Some(submission.text),
                _ => None,
            })
            .collect()
    }

    fn held_texts(&self) -> Vec<String> {
        self.core()
            .chat_held_messages(&self.chat)
            .unwrap()
            .into_iter()
            .map(|held| held.message.text)
            .collect()
    }

    fn queued(&self) -> Vec<String> {
        self.core()
            .chat_queue(&self.chat)
            .unwrap()
            .into_iter()
            .map(|message| message.text)
            .collect()
    }

    fn message(&self, id: &str) -> ChatMessage {
        self.core()
            .chat_snapshot(&self.chat, 500)
            .unwrap()
            .items
            .into_iter()
            .find_map(|item| match item {
                ChatItem::Message(message) if message.id == id => Some(message),
                _ => None,
            })
            .unwrap()
    }

    fn notices(&self) -> usize {
        self.core()
            .chat_snapshot(&self.chat, 500)
            .unwrap()
            .items
            .into_iter()
            .filter(|item| matches!(item, ChatItem::Notice(_)))
            .count()
    }

    fn closes(&self) -> usize {
        self.fake
            .written()
            .iter()
            .filter(|written| matches!(written, Written::Close(_)))
            .count()
    }

    /// Nothing reached the Harness, the message waits and nothing looks broken.
    async fn assert_waits_quietly(&self, sent: &[&str], queued: &[&str]) {
        assert_eq!(self.sent(), sent);
        assert_eq!(self.queued(), queued);
        let live = self.live().await;
        assert_eq!(live.problem, None);
        assert_eq!(self.notices(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_held_chat_saves_what_the_person_sends_and_gives_the_harness_nothing() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.end_turn().await;
    let handover = f.begin().await;
    assert!(f.live().await.held);

    let new = f.send("new").await;
    f.host
        .send(&f.chat, None, "waiting", SendMode::Queue)
        .await
        .unwrap();
    settle(&f.host).await;

    assert!(held_error(f.host.send_queued_now(&f.chat, &new.id).await));
    assert!(held_error(f.host.resend(&f.chat, &new.id).await));
    assert!(held_error(f.host.resume_queue(&f.chat).await));
    assert!(held_error(
        f.host
            .continue_after_limit(&f.chat, std::time::SystemTime::now())
            .await,
    ));
    assert!(held_error(
        f.host.continue_interrupted(&f.chat, "turn").await
    ));
    assert!(held_error(
        f.host.send_sub_agent(&f.chat, "child", "look").await
    ));
    assert!(held_error(
        f.host
            .prepare_first_send(&f.chat, StartSettings::default())
            .await
    ));
    assert!(held_error(
        f.host
            .resume(
                &f.chat,
                ResumeMode::FreshSession {
                    history: "earlier".into()
                }
            )
            .await
    ));
    f.host.schedule_review_handoff(&f.chat).await.unwrap();
    settle(&f.host).await;

    f.assert_waits_quietly(&["first"], &["new", "waiting"])
        .await;
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.closes(), 1, "the idle source is closed for the handoff");

    f.cancel(&handover).await;
    assert!(!f.live().await.held);
    f.resume_queue().await;
    // Written for whoever would have taken over, so only the person sends them now.
    assert_eq!(f.sent(), ["first"]);
    assert_eq!(f.held_texts(), ["new", "waiting"]);
}

#[tokio::test(start_paused = true)]
async fn a_held_chat_opens_no_program_for_a_new_message() {
    let f = Fixture::new(FakeAdapter::claude());
    let handover = f.begin().await;

    f.send("hello").await;

    assert_eq!(f.fake.opens().len(), 0);
    f.cancel(&handover).await;
    f.resume_queue().await;
    assert!(f.sent().is_empty());
    assert_eq!(f.held_texts(), ["hello"]);
}

#[tokio::test(start_paused = true)]
async fn a_hold_that_lands_before_the_write_keeps_a_new_turn_unsent() {
    let f = Fixture::new(FakeAdapter::codex());
    let (boundary, release) = f.fake.hold_next_submit_write();
    let message = f.send("now").await;
    boundary.await.unwrap();

    let handover = f.begin().await;
    release.send(()).unwrap();
    settle(&f.host).await;

    f.assert_waits_quietly(&[], &["now"]).await;
    f.cancel(&handover).await;
    f.resume_queue().await;
    assert_eq!(f.sent(), ["now"]);
    assert_eq!(
        f.message(&message.id).attempts.last().unwrap().delivery,
        ChatDelivery::Acknowledged
    );
}

#[tokio::test(start_paused = true)]
async fn a_hold_that_lands_after_the_write_reports_the_real_delivery() {
    let f = Fixture::new(FakeAdapter::codex());
    let (boundary, release) = f.fake.hold_next_admitted_submit_write();
    let message = f.send("now").await;
    boundary.await.unwrap();

    f.begin().await;
    release.send(()).unwrap();
    settle(&f.host).await;

    assert_eq!(f.sent(), ["now"]);
    assert_eq!(
        f.message(&message.id).attempts[0].delivery,
        ChatDelivery::Acknowledged
    );
}

#[tokio::test(start_paused = true)]
async fn a_held_steer_is_queued_and_the_running_turn_goes_on() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let (boundary, release) = f.fake.hold_next_submit_write();
    f.send("correction").await;
    boundary.await.unwrap();

    f.begin().await;
    release.send(()).unwrap();
    settle(&f.host).await;
    f.send("later").await;

    f.assert_waits_quietly(&["first"], &["correction", "later"])
        .await;
    assert_eq!(f.live().await.activity, Activity::Working);
    assert_eq!(f.closes(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_persons_answer_and_stop_still_reach_the_running_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("approval"),
        turn: None,
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            description: "Run the tests".into(),
            reason: None,
            proposed_edits: None,
            decisions: vec![ApprovalDecision::Allow],
        },
        detail: None,
    }))
    .await;
    f.begin().await;

    let question = f.live().await.interactions[0].interaction_id.clone();
    f.host
        .respond(
            &f.chat,
            &question,
            InteractionAnswer::Approval(ApprovalDecision::Allow),
        )
        .await
        .unwrap();
    settle(&f.host).await;
    assert_eq!(f.fake.respond_calls(), 1);

    f.host.stop(&f.chat).await.unwrap();
    settle(&f.host).await;
    assert!(
        f.fake
            .written()
            .iter()
            .any(|written| matches!(written, Written::Interrupt(_)))
    );
}

#[tokio::test(start_paused = true)]
async fn a_restart_keeps_the_hold_and_what_waits_behind_it() {
    let f = Fixture::new(FakeAdapter::codex());
    let handover = f.begin().await;
    let file = ChatAttachmentContent::from_data_url(
        "saved.txt",
        "data:text/plain;base64,c25hcHNob3Q=",
        100,
    )
    .unwrap();
    let first = f
        .host
        .send_with_attachments(&f.chat, None, "with a file", SendMode::Auto, vec![file])
        .await
        .unwrap();
    f.send("second").await;

    let host = start_host(&f.path, &f.fake);
    host.send(&f.chat, None, "after restart", SendMode::Auto)
        .await
        .unwrap();
    settle(&host).await;
    assert!(held_error(host.resume_queue(&f.chat).await));
    settle(&host).await;

    assert_eq!(f.sent(), Vec::<String>::new());
    assert_eq!(f.fake.opens().len(), 0);
    assert_eq!(f.queued(), ["with a file", "second", "after restart"]);
    assert_eq!(f.message(&first.id).attachments.len(), 1);
    assert_eq!(
        f.core()
            .open_chat_handover(&f.chat)
            .unwrap()
            .map(|open| open.id),
        Some(handover.id)
    );
}

#[tokio::test(start_paused = true)]
async fn a_restart_prompt_refused_at_the_write_is_dropped_quietly() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.end_turn().await;
    let (boundary, release) = f.fake.hold_next_submit_write();
    ticketd_chat_host::test_hooks::restart_after_limit(&f.host, &f.chat)
        .await
        .unwrap();
    boundary.await.unwrap();

    f.begin().await;
    release.send(()).unwrap();
    settle(&f.host).await;

    f.assert_waits_quietly(&["first"], &[]).await;
}

#[tokio::test(start_paused = true)]
async fn a_hold_that_lands_before_the_write_keeps_sub_agent_input_unsent() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.accept_sub_agent_input();
    f.send("first").await;
    f.emit(EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        parent: None,
        tool: None,
        started_by_person: false,
        background: true,
        native: serde_json::json!({"description": "Worker"}),
    }))
    .await;
    f.emit(EventKind::SubAgentDirectInput {
        sub_agent: NativeSubAgentId::new("child"),
        available: true,
    })
    .await;
    let (boundary, release) = f.fake.hold_next_submit_write();
    let (host, chat) = (f.host.clone(), f.chat.clone());
    let send = tokio::spawn(async move { host.send_sub_agent(&chat, "child", "look").await });
    boundary.await.unwrap();

    let handover = f.begin().await;
    release.send(()).unwrap();

    assert!(matches!(
        send.await.unwrap(),
        Err(HostError::SubAgentInputRefused(Refusal::Held))
    ));
    assert_eq!(f.fake.sub_agent_inputs(), Vec::<String>::new());
    f.cancel(&handover).await;
    f.host
        .send_sub_agent(&f.chat, "child", "look again")
        .await
        .unwrap();
    assert_eq!(f.fake.sub_agent_inputs(), ["look again"]);
}

#[tokio::test(start_paused = true)]
async fn a_hold_the_host_has_not_marked_yet_is_met_by_the_workspace() {
    let f = Fixture::new(FakeAdapter::codex());
    // Saved without the host, so only the transaction that records a send can refuse.
    f.core()
        .begin_chat_handover(&request("handover", &f.chat))
        .unwrap();

    f.send("waits").await;

    f.assert_waits_quietly(&[], &["waits"]).await;
}

#[tokio::test(start_paused = true)]
async fn after_cancel_a_queued_message_keeps_its_recipient_attachment_and_open_edit() {
    let f = Fixture::new(FakeAdapter::codex());
    let reviewer = f
        .core()
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            instructions: Some("REVIEWER-DEFAULTS".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    f.send("first").await;
    f.core()
        .address_chat_agent("addressed", &f.chat, &reviewer)
        .unwrap();
    let file = ChatAttachmentContent::from_data_url(
        "saved.txt",
        "data:text/plain;base64,c25hcHNob3Q=",
        100,
    )
    .unwrap();
    f.host
        .send_identified(
            &f.chat,
            "addressed",
            "for the reviewer",
            SendMode::Queue,
            vec![file],
            Vec::new(),
        )
        .await
        .unwrap();
    let edited = f
        .host
        .send(&f.chat, None, "being edited", SendMode::Queue)
        .await
        .unwrap();
    f.host
        .prepare_queue_edit(&f.chat, &edited.id)
        .await
        .unwrap();
    f.host
        .confirm_queue_edit(&f.chat, &edited.id, "edit")
        .await
        .unwrap();
    let handover = f.begin().await;
    f.end_turn().await;

    f.cancel(&handover).await;
    assert!(f.message(&edited.id).editing);
    f.resume_queue().await;

    let last = f
        .fake
        .written()
        .into_iter()
        .filter_map(|written| match written {
            Written::Submit(submission) => Some(submission),
            _ => None,
        })
        .next_back()
        .unwrap();
    assert_eq!(last.text, "for the reviewer");
    assert!(last.context.concat().contains("REVIEWER-DEFAULTS"));
    assert_eq!(last.attachments.len(), 1);
    assert!(f.message(&edited.id).editing);
}

#[tokio::test(start_paused = true)]
async fn a_wake_up_refused_by_the_hold_still_tells_the_agent_later() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        parent: None,
        tool: None,
        started_by_person: false,
        background: true,
        native: serde_json::json!({"description": "Worker"}),
    }))
    .await;
    f.end_turn().await;
    let (boundary, release) = f.fake.hold_next_submit_write();
    f.emit(EventKind::SubAgentEnded {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        outcome: SubAgentOutcome::Completed,
        detail: None,
    })
    .await;
    boundary.await.unwrap();

    let handover = f.begin().await;
    release.send(()).unwrap();
    settle(&f.host).await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    f.assert_waits_quietly(&["first"], &[]).await;

    f.cancel(&handover).await;
    f.send("go on").await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    settle(&f.host).await;

    let sent = f.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[1].contains("Worker"), "{sent:?}");
}

#[tokio::test(start_paused = true)]
async fn a_permission_reopen_waits_for_the_hold_to_end() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.end_turn().await;
    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat, SettingKey::Permission, "ask")
        .await
        .unwrap();
    let handover = f.begin().await;

    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 1, "nothing opens while held");

    // The idle program was closed for the handoff, so the next message is what opens
    // one, with the choice that was waiting.
    f.cancel(&handover).await;
    f.send("go on").await;
    let opens = f.fake.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
}

#[tokio::test(start_paused = true)]
async fn two_requests_at_once_hold_the_chat_once() {
    let f = Fixture::new(FakeAdapter::codex());

    let (first, repeat, other) = tokio::join!(
        f.host
            .send_handover(sent_with(request("one", &f.chat), "Carry on.")),
        f.host
            .send_handover(sent_with(request("one", &f.chat), "Carry on.")),
        f.host
            .send_handover(sent_with(request("two", &f.chat), "Carry on.")),
    );

    let (first, repeat) = (first.unwrap(), repeat.unwrap());
    assert_eq!(first.id, repeat.id);
    assert!(held_error(other));
    // The refused request left the saved one holding.
    f.send("after").await;
    f.assert_waits_quietly(&[], &["after"]).await;
}

#[tokio::test(start_paused = true)]
async fn a_request_that_cannot_be_saved_leaves_the_chat_free() {
    let f = Fixture::new(FakeAdapter::codex());
    let mut same = request("same", &f.chat);
    same.to.harness = Some("codex".into());

    assert!(
        f.host
            .send_handover(sent_with(same, "Carry on."))
            .await
            .is_err()
    );
    f.send("after").await;

    assert_eq!(f.sent(), ["after"]);
}

#[tokio::test(start_paused = true)]
async fn a_chat_restored_from_the_trash_is_not_held() {
    let f = Fixture::new(FakeAdapter::codex());
    f.begin().await;

    f.host.trash(&f.chat).await.unwrap();
    f.core().set_chat_trashed(&f.chat, false).unwrap();
    f.host.notify_changed(&f.chat).await.unwrap();
    settle(&f.host).await;
    f.resume_queue().await;
    f.send("back").await;

    assert_eq!(f.sent(), ["back"]);
}

#[tokio::test(start_paused = true)]
async fn resuming_advice_is_refused_before_anything_is_saved() {
    let f = Fixture::new(FakeAdapter::codex());
    f.begin().await;
    let coordinator = AdviceCoordinator::new(f.host.clone(), opener(&f.path), Arc::new(|| 0));

    assert!(held_error(coordinator.resume(&f.chat).await));
}
