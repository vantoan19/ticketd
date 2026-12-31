//! Whether a command belongs to a Turn that a person started and that is still running.
#![allow(clippy::unwrap_used)] // test setup and assertions

use std::sync::Arc;
use std::time::Duration;

use ticketd_chat_host::{
    CallerAdmission, CallerError, Capabilities, Capability, ChatHost, DeliveryEvidence, EventKind,
    HarnessAdapter, NativeItemId, NativeSubAgentId, NativeTurnId, Problem, ProblemKind, SendMode,
    SubAgentOutcome, SubAgentStart, SubmissionId, TurnOrigin, TurnOutcome, TurnStarter,
    WorkspaceOpener,
};
use ticketd_core::app_channel::{CallerClaims, SessionSecret};
use ticketd_core::{
    ChatMessage, ChatObservation, ChatTurnState, NewChat, Workspace, WorkspaceSession,
};
use ticketd_test_support::chat::{FakeAdapter, SubmitReply, Written};
use ticketd_test_support::workspace::temp_workspace;

use crate::settle::settle;

struct Fixture {
    dir: tempfile::TempDir,
    path: std::path::PathBuf,
    fake: FakeAdapter,
    host: ChatHost,
    chat: String,
}

fn new_chat(harness: &str, folder: &str) -> NewChat {
    NewChat {
        title: None,
        harness: harness.to_owned(),
        execution_folder: folder.to_owned(),
        folder_managed: false,
        links: Vec::new(),
    }
}

fn host(path: &std::path::Path, fake: &FakeAdapter) -> ChatHost {
    let session = WorkspaceSession::for_file(path).unwrap();
    let opener: WorkspaceOpener = Arc::new(move || session.workspace());
    ChatHost::new(opener, vec![Arc::new(fake.clone())]).unwrap()
}

impl Fixture {
    fn core(&self) -> Workspace {
        Workspace::open(&self.path).unwrap()
    }

    fn new(fake: FakeAdapter) -> Self {
        Self::after(fake, |_, _| {})
    }

    /// Starts the host after `history` was written into the Chat.
    fn after(fake: FakeAdapter, history: impl FnOnce(&mut Workspace, &str)) -> Self {
        ticketd_chat_host::test_hooks::raise_input_checkout_timeout();
        let (dir, path) = temp_workspace().unwrap();
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                new_chat(fake.harness().key.as_str(), &dir.path().to_string_lossy()),
            )
            .unwrap()
            .id;
        history(&mut Workspace::open(&path).unwrap(), &chat);
        let host = host(&path, &fake);
        Self {
            dir,
            path,
            fake,
            host,
            chat,
        }
    }

    /// Sends as the window does when the person presses Enter.
    async fn person_sends(&self, text: &str, mode: SendMode) -> ChatMessage {
        let message = self
            .host
            .from_person()
            .send(&self.chat, None, text, mode)
            .await
            .unwrap();
        settle(&self.host).await;
        message
    }

    /// Sends as ticketd does on its own.
    async fn ticketd_sends(&self, text: &str, mode: SendMode) -> ChatMessage {
        let message = self.host.send(&self.chat, None, text, mode).await.unwrap();
        settle(&self.host).await;
        message
    }

    fn secret(&self) -> SessionSecret {
        self.fake.opens().last().unwrap().secret.unwrap()
    }

    /// A command from the live agent process.
    fn command(&self) -> CallerAdmission {
        self.host
            .admit_caller(Some(self.secret()), &CallerClaims::default())
            .unwrap()
    }

    async fn emit(&self, kind: EventKind) {
        assert!(self.fake.emit(kind).await);
        settle(&self.host).await;
    }

    async fn end(&self, turn: &str) {
        self.emit(ended(turn, TurnOutcome::Completed)).await;
    }

    /// The agent app starts a Turn without a message.
    async fn starts_by_itself(&self, turn: &str) {
        self.emit(EventKind::TurnStarted {
            turn: NativeTurnId::new(turn),
            origin: Some(TurnOrigin {
                by: TurnStarter::Harness,
                sub_agent: None,
            }),
        })
        .await;
    }

    fn submissions(&self) -> Vec<SubmissionId> {
        self.fake
            .written()
            .into_iter()
            .filter_map(|written| match written {
                Written::Submit(submission) => Some(submission.submission),
                _ => None,
            })
            .collect()
    }

    /// The agent app says that `turn` processes the last input.
    async fn takes_up(&self, turn: &str) {
        self.emit(EventKind::SubmissionEvidence {
            submission: self.submissions().pop().unwrap(),
            evidence: DeliveryEvidence::Processing {
                turn: NativeTurnId::new(turn),
            },
        })
        .await;
    }

    async fn submitted(&self, count: usize) {
        tokio::time::timeout(
            Duration::from_secs(5),
            self.fake.wait_for_submissions(count),
        )
        .await
        .unwrap();
        settle(&self.host).await;
    }
}

fn ended(turn: &str, outcome: TurnOutcome) -> EventKind {
    EventKind::TurnEnded {
        turn: NativeTurnId::new(turn),
        outcome,
        submissions: Vec::new(),
    }
}

fn usage_limit() -> TurnOutcome {
    TurnOutcome::Failed(Problem {
        kind: ProblemKind::QuotaExhausted,
        message: "Limit reached.".to_owned(),
        detail: None,
        resets_at: None,
    })
}

async fn refused(command: &CallerAdmission, why: CallerError) {
    assert_eq!(command.person_turn().await, Err(why));
    assert_eq!(command.with_person_turn(|| ()), Err(why));
    command.ended().await;
}

/// Ends the person's Turn with `end` and checks that a waiting `ended()` notices.
async fn finishes_ended<F: Future<Output = ()>>(
    f: &Fixture,
    command: CallerAdmission,
    end: impl FnOnce() -> F,
) {
    command.person_turn().await.unwrap();
    let waiting = tokio::spawn({
        let command = command.clone();
        async move { command.ended().await }
    });
    settle(&f.host).await;
    assert!(!waiting.is_finished());
    end().await;
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    assert!(command.with_person_turn(|| ()).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_persons_message_opens_their_turn_until_it_ends() {
    let f = Fixture::new(FakeAdapter::codex());
    let message = f.person_sends("Look at the page", SendMode::Auto).await;
    let command = f.command();
    let turn = command.person_turn().await.unwrap();
    assert_eq!(turn.message_id.as_deref(), Some(message.id.as_str()));

    // A steer, a person's or not, does not change who started the Turn.
    f.ticketd_sends("Also this", SendMode::Auto).await;
    assert_eq!(command.person_turn().await, Ok(turn.clone()));
    assert_eq!(command.with_person_turn(|| 1), Ok(1));

    finishes_ended(&f, command.clone(), || f.end("turn-1")).await;
    refused(&command, CallerError::TurnOver).await;

    f.starts_by_itself("own").await;
    refused(&f.command(), CallerError::NotPersonTurn).await;

    f.end("own").await;
    f.person_sends("Again", SendMode::Auto).await;
    let next = f.command().person_turn().await.unwrap();
    assert!(next.number > turn.number);
    refused(&command, CallerError::TurnOver).await;
}

#[tokio::test(start_paused = true)]
async fn what_ticketd_sends_itself_opens_no_persons_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.ticketd_sends("Review handoff", SendMode::Auto).await;
    refused(&f.command(), CallerError::NotPersonTurn).await;

    // A person's steer into it changes nothing.
    f.person_sends("Look here", SendMode::Auto).await;
    refused(&f.command(), CallerError::NotPersonTurn).await;
}

#[tokio::test(start_paused = true)]
async fn a_planning_prompt_opens_no_persons_turn() {
    // Only an Antigravity planning Chat takes its prompt as an ordinary message.
    let mut f = Fixture::new(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unsupported {
                reason: "scripted harness".into(),
            },
        },
    ));
    let mut core = f.core();
    let day = core.today_planning_day().unwrap();
    let planning = core
        .planning_chat(
            day,
            &ticketd_core::today::PlanningHelper::App {
                id: "antigravity".to_owned(),
            },
            new_chat("antigravity", &f.dir.path().to_string_lossy()),
        )
        .unwrap();
    f.chat = planning.id;
    let claim = core.begin_planning_turn(&f.chat).unwrap();
    drop(core);
    // Refused at first, it waits in the queue until the person's Resume releases it.
    f.fake
        .script_submit(SubmitReply::Reject("not now".to_owned()));
    f.host
        .send(&f.chat, Some(&claim), "Plan my day", SendMode::Auto)
        .await
        .unwrap();
    f.submitted(1).await;
    f.host.from_person().resume_queue(&f.chat).await.unwrap();
    f.submitted(2).await;
    refused(&f.command(), CallerError::NotPersonTurn).await;
}

#[tokio::test(start_paused = true)]
async fn a_wake_up_after_a_sub_agent_opens_no_persons_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.person_sends("Check in the background", SendMode::Auto)
        .await;
    f.emit(EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new("child"),
        run: None,
        parent: None,
        tool: None,
        started_by_person: false,
        background: true,
        native: serde_json::json!({ "description": "Slow check" }),
    }))
    .await;
    f.end("turn-1").await;
    f.emit(EventKind::SubAgentEnded {
        sub_agent: NativeSubAgentId::new("child"),
        run: None,
        outcome: SubAgentOutcome::Completed,
        detail: None,
    })
    .await;
    f.submitted(2).await;
    refused(&f.command(), CallerError::NotPersonTurn).await;
}

#[tokio::test(start_paused = true)]
async fn a_replaced_process_ends_the_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.person_sends("Work", SendMode::Auto).await;
    let command = f.command();
    finishes_ended(&f, command.clone(), || async {
        f.fake.lose_process().await;
        settle(&f.host).await;
    })
    .await;
    refused(&command, CallerError::Inactive).await;
}

#[tokio::test(start_paused = true)]
async fn a_queued_message_is_the_persons_when_the_running_turn_ends() {
    let f = Fixture::new(FakeAdapter::codex());
    f.ticketd_sends("Running", SendMode::Auto).await;
    let queued = f.person_sends("Then this", SendMode::Queue).await;
    f.end("turn-1").await;
    f.submitted(2).await;
    let turn = f.command().person_turn().await.unwrap();
    assert_eq!(turn.message_id, Some(queued.id));
}

#[tokio::test(start_paused = true)]
async fn a_queue_released_by_a_usage_limit_is_nobodys() {
    let f = Fixture::new(FakeAdapter::codex());
    f.person_sends("First", SendMode::Auto).await;
    f.person_sends("Later", SendMode::Queue).await;
    f.emit(ended("turn-1", usage_limit())).await;
    f.host.continue_after_limit(&f.chat).await.unwrap();
    f.submitted(2).await;
    refused(&f.command(), CallerError::NotPersonTurn).await;
}

#[tokio::test(start_paused = true)]
async fn a_click_releases_a_waiting_message_to_the_person() {
    for resume in [true, false] {
        let f = Fixture::new(FakeAdapter::codex());
        f.ticketd_sends("First", SendMode::Auto).await;
        let queued = f.ticketd_sends("Waiting", SendMode::Queue).await;
        f.emit(ended("turn-1", usage_limit())).await;
        if resume {
            f.host.from_person().resume_queue(&f.chat).await.unwrap();
        } else {
            f.host
                .from_person()
                .send_queued_now(&f.chat, &queued.id)
                .await
                .unwrap();
        }
        f.submitted(2).await;
        let turn = f.command().person_turn().await.unwrap();
        assert_eq!(turn.message_id, Some(queued.id));
    }
}

#[tokio::test(start_paused = true)]
async fn send_again_opens_a_persons_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.script_submit(SubmitReply::LoseProcess);
    let message = f.person_sends("Once", SendMode::Auto).await;
    f.host
        .from_person()
        .resend(&f.chat, &message.id)
        .await
        .unwrap();
    f.submitted(2).await;
    let turn = f.command().person_turn().await.unwrap();
    assert_eq!(turn.message_id, Some(message.id));
}

#[tokio::test(start_paused = true)]
async fn continue_after_an_interruption_opens_a_persons_turn() {
    // What the quit of an earlier run of ticketd leaves behind.
    let f = Fixture::after(FakeAdapter::codex(), |core, chat| {
        core.record_chat_observations(
            chat,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "quit-turn".to_owned(),
                    native_turn_id: None,
                    origin: None,
                },
                ChatObservation::TurnEnded {
                    turn_id: "quit-turn".to_owned(),
                    state: ChatTurnState::Interrupted,
                    detail: None,
                    ending: Some("stopped_by_ticketd:quit".to_owned()),
                    problem: None,
                    problem_resets_at: None,
                },
            ],
        )
        .unwrap();
    });
    f.host
        .from_person()
        .continue_interrupted(&f.chat, "quit-turn")
        .await
        .unwrap();
    f.submitted(1).await;
    let turn = f.command().person_turn().await.unwrap();
    assert_eq!(turn.message_id, None);
}

#[tokio::test(start_paused = true)]
async fn a_refused_steer_that_opens_the_next_turn_is_still_the_persons() {
    let f = Fixture::new(FakeAdapter::codex());
    f.ticketd_sends("Running", SendMode::Auto).await;
    f.fake
        .script_submit(SubmitReply::Reject("the turn is ending".to_owned()));
    let steer = f.person_sends("Too late", SendMode::Auto).await;
    f.end("turn-1").await;
    f.submitted(3).await;
    let turn = f.command().person_turn().await.unwrap();
    assert_eq!(turn.message_id, Some(steer.id));
}

#[tokio::test(start_paused = true)]
async fn a_command_before_the_agent_app_takes_up_the_message_waits() {
    let f = Fixture::new(FakeAdapter::claude());
    f.person_sends("Look", SendMode::Auto).await;
    let command = f.command();
    assert_eq!(
        command.with_person_turn(|| ()),
        Err(CallerError::NotPersonTurn)
    );
    // Without a report the wait ends.
    assert_eq!(command.person_turn().await, Err(CallerError::NotPersonTurn));

    let waiting = tokio::spawn({
        let command = command.clone();
        async move { command.person_turn().await }
    });
    settle(&f.host).await;
    assert!(!waiting.is_finished());
    f.takes_up("turn-1").await;
    assert!(waiting.await.unwrap().is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_turn_the_agent_app_starts_while_the_message_is_written_does_not_take_it() {
    let f = Fixture::new(FakeAdapter::claude());
    let message = f.person_sends("Look", SendMode::Auto).await;
    f.starts_by_itself("own").await;
    refused(&f.command(), CallerError::NotPersonTurn).await;
    f.end("own").await;

    // Claude Code does not mark output that arrives while an input is pending.
    f.emit(EventKind::TextDelta {
        turn: NativeTurnId::new("unmarked"),
        item: NativeItemId::new("text"),
        text: "Done.".to_owned(),
    })
    .await;
    f.end("unmarked").await;

    f.takes_up("real").await;
    let turn = f.command().person_turn().await.unwrap();
    assert_eq!(turn.message_id, Some(message.id));
}

#[tokio::test(start_paused = true)]
async fn ended_finishes_on_stop_trash_quit_and_restore() {
    for how in 0..4 {
        let f = Fixture::new(FakeAdapter::codex());
        f.person_sends("Work", SendMode::Auto).await;
        finishes_ended(&f, f.command(), || async {
            match how {
                0 => f.host.stop(&f.chat).await.unwrap(),
                1 => {
                    f.host.trash(&f.chat).await.unwrap();
                }
                2 => {
                    f.host.quit().await;
                }
                _ => {
                    f.host.begin_restore().await.unwrap();
                }
            }
        })
        .await;
    }
}
