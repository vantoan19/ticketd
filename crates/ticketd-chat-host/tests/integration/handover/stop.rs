//! Stop and review: the handoff stops what the Harness can stop, and opens the review
//! only once the work has really ended.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::time::Duration;

use ticketd_chat_host::{
    ApprovalDecision, BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome,
    BackgroundTaskStart, BackgroundTaskStopper, EventKind, InteractionKind, InteractionRequest,
    NativeBackgroundTaskId, NativeRequestId, NativeSubAgentId, OutstandingKind, SubAgentOutcome,
    SubAgentStart, SubAgentStopper, TurnOutcome,
};
use ticketd_core::connector_calls::ChangeEnd;
use ticketd_core::{
    BeginHandover, ChatHandover, HandoverPhase, HandoverTiming, HandoverTo, OutgoingEnd,
};
use ticketd_test_support::chat::FakeAdapter;

use super::r#continue::antigravity;
use super::{Fixture, request, settle, turn};

impl Fixture {
    async fn stop_and_review(&self) -> ChatHandover {
        self.stop_and_review_to("antigravity").await
    }

    async fn stop_and_review_to(&self, harness: &str) -> ChatHandover {
        let handover = self
            .host
            .begin_handover(BeginHandover {
                timing: HandoverTiming::Stop,
                cancel_restart: None,
                to: HandoverTo {
                    harness: Some(harness.to_owned()),
                    ..HandoverTo::default()
                },
                ..request("handover", &self.chat)
            })
            .await
            .unwrap();
        settle(&self.host).await;
        handover
    }

    fn row_phase(&self, handover: &ChatHandover) -> HandoverPhase {
        self.core().chat_handover(&handover.id).unwrap().phase
    }

    fn ended(&self) -> Option<OutgoingEnd> {
        self.core().chat_outgoing_end(&self.chat).unwrap()
    }

    async fn interrupted(&self) {
        self.emit(EventKind::TurnEnded {
            turn: turn("turn-1"),
            outcome: TurnOutcome::Interrupted,
            submissions: Vec::new(),
        })
        .await;
    }

    /// What the handoff still waits for, and whether each can be stopped by itself.
    async fn waits_for(&self) -> Vec<(OutstandingKind, bool)> {
        let left = self.host.check_handover(&self.chat).await.unwrap();
        settle(&self.host).await;
        left.outstanding
            .into_iter()
            .map(|work| (work.kind, work.stoppable))
            .collect()
    }

    /// A sub-agent and a background task that both run past their Turn.
    async fn start_help(&self) {
        self.emit(EventKind::SubAgentStarted(SubAgentStart {
            sub_agent: NativeSubAgentId::new("child"),
            run: Some("run".into()),
            parent: None,
            tool: None,
            started_by_person: false,
            background: true,
            native: serde_json::json!({"description": "Worker"}),
        }))
        .await;
        self.emit(EventKind::BackgroundTaskStarted(BackgroundTaskStart {
            task: NativeBackgroundTaskId::new("sh"),
            run: None,
            kind: BackgroundTaskKind::Command,
            owner: None,
            tool: None,
            title: Some("Watch the log".into()),
            command: None,
            output_file: None,
        }))
        .await;
    }

    async fn end_sub_agent(&self) {
        self.emit(EventKind::SubAgentEnded {
            sub_agent: NativeSubAgentId::new("child"),
            run: Some("run".into()),
            outcome: SubAgentOutcome::Stopped(SubAgentStopper::Person),
            detail: None,
        })
        .await;
    }

    async fn end_task(&self) {
        self.emit(EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
            task: NativeBackgroundTaskId::new("sh"),
            run: None,
            outcome: BackgroundTaskOutcome::Stopped(BackgroundTaskStopper::Person),
            summary: None,
            output_file: None,
            exit_code: None,
            detail: None,
        }))
        .await;
    }
}

#[tokio::test(start_paused = true)]
async fn stop_and_review_stops_the_turn_and_reviews_once_what_it_started_ended() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.start_help().await;

    let handover = f.stop_and_review().await;

    assert_eq!(f.interrupts(), 1);
    assert_eq!(f.task_stops(), 1);
    // An accepted Stop is not an end.
    assert_eq!(f.row_phase(&handover), HandoverPhase::Waiting);
    assert!(f.core().chat(&f.chat).unwrap().queue_paused);

    // The sub-agent ends with the Turn; the task only when the Harness says so.
    f.interrupted().await;
    assert_eq!(
        f.waits_for().await,
        [(OutstandingKind::BackgroundTask, true)]
    );
    assert_eq!(f.closes(), 0);

    f.end_task().await;

    assert_eq!(f.row_phase(&handover), HandoverPhase::Review);
    assert_eq!(f.ended(), Some(OutgoingEnd::Stopped));
    assert_eq!(f.closes(), 1);
    assert_eq!(f.sent(), ["first"]);

    // Cancelling the handoff never undoes its Stop: nothing starts again by itself.
    f.cancel(&handover).await;
    assert_eq!(f.sent(), ["first"]);
    assert_eq!(f.task_stops(), 1);
    assert!(f.core().chat(&f.chat).unwrap().queue_paused);
}

#[tokio::test(start_paused = true)]
async fn with_no_turn_running_each_thing_that_runs_is_asked_to_stop() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.start_help().await;
    f.end_turn().await;

    let handover = f.stop_and_review().await;

    assert_eq!(f.interrupts(), 0);
    assert_eq!(f.fake.stopped_sub_agents(), ["child"]);
    assert_eq!(f.task_stops(), 1);
    assert_eq!(
        f.waits_for().await,
        [
            (OutstandingKind::SubAgent, true),
            (OutstandingKind::BackgroundTask, true)
        ]
    );
    assert_eq!(f.closes(), 0);

    f.end_sub_agent().await;
    f.end_task().await;
    // The main agent gets a moment to go on by itself.
    tokio::time::sleep(Duration::from_secs(60)).await;

    assert_eq!(f.waits_for().await, []);
    assert_eq!(f.row_phase(&handover), HandoverPhase::Review);
    assert_eq!(f.closes(), 1);
}

#[tokio::test(start_paused = true)]
async fn asking_just_before_and_just_after_the_turn_ends_reaches_the_same_review() {
    // After: there is nothing left to stop.
    let after = Fixture::new(FakeAdapter::codex());
    after.send("first").await;
    after.end_turn().await;
    let handover = after.stop_and_review().await;
    assert_eq!(after.row_phase(&handover), HandoverPhase::Review);
    assert_eq!(after.interrupts(), 0);
    assert_eq!(after.closes(), 1);

    // Before: the Stop is sent, and the Turn ends by itself all the same.
    let before = Fixture::new(FakeAdapter::codex());
    before.send("first").await;
    let handover = before.stop_and_review().await;
    assert_eq!(before.row_phase(&handover), HandoverPhase::Waiting);
    before.end_turn().await;
    assert_eq!(before.row_phase(&handover), HandoverPhase::Review);
    assert_eq!(before.closes(), 1);

    // At once: the end is on its way as the person asks.
    let at = Fixture::new(FakeAdapter::codex());
    at.send("first").await;
    assert!(
        at.fake
            .emit(EventKind::TurnEnded {
                turn: turn("turn-1"),
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await
    );
    let handover = at.stop_and_review().await;
    assert_eq!(at.row_phase(&handover), HandoverPhase::Review);
    assert_eq!(at.closes(), 1);
    assert_eq!(at.sent(), ["first"]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_that_is_accepted_and_never_ends_keeps_the_handoff_waiting() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.stop_and_review().await;

    tokio::time::advance(Duration::from_secs(600)).await;
    settle(&f.host).await;

    assert_eq!(f.waits_for().await, [(OutstandingKind::Turn, true)]);
    assert_eq!(f.row_phase(&handover), HandoverPhase::Waiting);
    assert_eq!(f.closes(), 0);

    f.interrupted().await;
    assert_eq!(f.row_phase(&handover), HandoverPhase::Review);
}

#[tokio::test(start_paused = true)]
async fn an_approval_still_open_at_stop_is_never_answered() {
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
            decisions: vec![ApprovalDecision::Allow],
        },
        detail: None,
    }))
    .await;

    let handover = f.stop_and_review().await;
    f.interrupted().await;

    assert_eq!(f.row_phase(&handover), HandoverPhase::Review);
    assert!(f.live().await.interactions.is_empty());
    assert_eq!(f.fake.respond_calls(), 0);
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_stopped_alone_stays_named_until_stop_everything() {
    let f = Fixture::new(antigravity());
    f.send("first").await;
    f.start_help().await;

    let handover = f.stop_and_review_to("codex").await;
    f.interrupted().await;

    assert_eq!(f.interrupts(), 1);
    assert!(f.fake.stopped_sub_agents().is_empty());
    assert_eq!(f.task_stops(), 0);
    assert_eq!(
        f.waits_for().await,
        [
            (OutstandingKind::SubAgent, false),
            (OutstandingKind::BackgroundTask, false)
        ]
    );
    assert!(f.host.stop_handover_work(&f.chat, "child").await.is_err());
    assert_eq!(f.closes(), 0);

    let left = f.host.stop_handover_work(&f.chat, "all").await.unwrap();
    settle(&f.host).await;

    assert_eq!(left.outstanding, []);
    assert_eq!(f.closes(), 1);
    assert_eq!(f.row_phase(&handover), HandoverPhase::Review);
    let tasks = f.core().chat_background_tasks(&f.chat).unwrap();
    assert!(tasks.iter().all(|task| !task.state.is_live()), "{tasks:?}");
}

#[tokio::test(start_paused = true)]
async fn a_change_being_sent_is_waited_for_and_never_stopped() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let change = f.open_change();
    f.mark_sending(&change);

    let handover = f.stop_and_review().await;
    f.interrupted().await;

    // It has left this computer: not even closing the program takes it back.
    f.host.stop_handover_work(&f.chat, "all").await.unwrap();
    settle(&f.host).await;
    assert_eq!(
        f.waits_for().await,
        [(OutstandingKind::ServiceChange, false)]
    );
    assert_eq!(f.row_phase(&handover), HandoverPhase::Waiting);

    f.core()
        .finish_connector_change(
            change.id,
            &change.owner,
            ChangeEnd::NotConfirmed {
                why: "The service did not answer.".into(),
            },
        )
        .unwrap();

    // Nothing tells the Chat: it looks again by itself.
    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    settle(&f.host).await;
    assert_eq!(f.row_phase(&handover), HandoverPhase::Review);
}

#[tokio::test(start_paused = true)]
async fn a_separate_stop_cancels_the_handoff_and_a_new_message_goes_to_the_source() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.stop_and_review().await;
    assert_eq!(
        f.row_phase(&handover),
        HandoverPhase::Waiting,
        "the handoff's own Stop is not the person's"
    );

    f.host.stop(&f.chat).await.unwrap();
    settle(&f.host).await;

    assert_eq!(f.row_phase(&handover), HandoverPhase::Cancelled);
    assert!(f.core().chat(&f.chat).unwrap().queue_paused);
    f.interrupted().await;
    assert_eq!(f.sent(), ["first"], "nothing starts again by itself");

    f.send("second").await;
    assert_eq!(f.sent(), ["first", "second"]);
}

#[tokio::test(start_paused = true)]
async fn a_sub_agent_that_is_still_starting_cannot_be_stopped_by_itself() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.accept_sub_agent_input();
    f.send("first").await;
    f.start_help().await;
    f.end_sub_agent().await;
    f.emit(EventKind::SubAgentDirectInput {
        sub_agent: NativeSubAgentId::new("child"),
        available: true,
    })
    .await;
    f.host
        .send_sub_agent(&f.chat, "child", "Check again")
        .await
        .unwrap();
    settle(&f.host).await;

    f.stop_and_review().await;

    assert!(
        f.waits_for()
            .await
            .contains(&(OutstandingKind::SubAgent, false))
    );
}

#[tokio::test(start_paused = true)]
async fn a_handoff_left_waiting_by_a_cancelled_quit_goes_on() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.begin().await;

    f.host.quit().await;
    f.host.cancel_quit();
    settle(&f.host).await;

    assert_eq!(f.row_phase(&handover), HandoverPhase::Review);
}
