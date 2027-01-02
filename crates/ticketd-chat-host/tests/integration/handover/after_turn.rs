//! A handoff begun while the Chat runs: the Turn goes on to its end, what outlives it
//! is named and can be stopped one by one, and the review then opens by itself.

use std::time::Duration;

use ticketd_chat_host::{
    ApprovalDecision, BackgroundTaskKind, BackgroundTaskStart, EventKind, InteractionAnswer,
    InteractionKind, InteractionRequest, NativeBackgroundTaskId, NativeRequestId, NativeSubAgentId,
    OutstandingKind, Problem, ProblemKind, SendMode, SessionStart, SubAgentStart, TurnOutcome,
};
use ticketd_core::{ChatHandover, HandoverPhase, HandoverWait, OutgoingEnd, SendHandover};
use ticketd_test_support::chat::{FakeAdapter, Written};

use super::{Fixture, held_error, request, settle, start_host, turn, write_message};

impl Fixture {
    fn row(&self, id: &str) -> ChatHandover {
        self.core().chat_handover(id).unwrap()
    }

    fn write_draft(&self, id: &str, text: &str) {
        write_message(&self.path, id, text);
    }

    fn outgoing_end(&self) -> Option<OutgoingEnd> {
        self.core().chat_outgoing_end(&self.chat).unwrap()
    }

    pub(super) fn interrupts(&self) -> usize {
        self.fake
            .written()
            .iter()
            .filter(|written| matches!(written, Written::Interrupt(_)))
            .count()
    }

    pub(super) fn task_stops(&self) -> usize {
        self.fake
            .written()
            .iter()
            .filter(|written| matches!(written, Written::StopTask(_)))
            .count()
    }

    /// A Turn with a sub-agent and a background task of its own.
    async fn working_with_help() -> Self {
        let f = Self::new(FakeAdapter::codex());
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
        f.emit(EventKind::BackgroundTaskStarted(BackgroundTaskStart {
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
        f
    }
}

#[tokio::test(start_paused = true)]
async fn the_turn_goes_on_while_the_handoff_waits_and_the_review_then_opens_by_itself() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.begin().await;
    f.write_draft(&handover.id, "Check duplicate charges.");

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
    f.send("publish the branch").await;

    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Waiting);
    assert_eq!(f.interrupts(), 0);
    f.end_turn().await;

    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Review);
    assert_eq!(f.outgoing_end(), Some(OutgoingEnd::Finished));
    assert_eq!(f.row(&handover.id).draft, "Check duplicate charges.");
    assert_eq!(f.sent(), ["first"], "the draft and the Queue both wait");
    assert_eq!(f.queued(), ["publish the branch"]);
    assert_eq!(f.fake.respond_calls(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_ends_as_the_handoff_begins_still_reaches_review() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    assert!(
        f.fake
            .emit(EventKind::TurnEnded {
                turn: turn("turn-1"),
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await
    );

    let handover = f.begin().await;

    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Review);
    assert_eq!(f.sent(), ["first"]);
}

#[tokio::test(start_paused = true)]
async fn a_message_sent_as_the_handoff_begins_never_goes_out_after_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.end_turn().await;

    let handoff = SendHandover {
        begin: request("handover", &f.chat),
        text: "Carry on.".to_owned(),
        files: Vec::new(),
        left_out: Vec::new(),
        edits: Vec::new(),
        account: None,
        links: Vec::new(),
        desktop_access: Default::default(),
    };
    let (handover, sent) = tokio::join!(
        f.host.send_handover(handoff),
        f.host.send(&f.chat, None, "second", SendMode::Auto)
    );
    let handover = handover.unwrap();
    sent.unwrap();
    settle(&f.host).await;

    // Whichever was first: the message is with the source's Turn, or it waits.
    assert_eq!(f.sent().len() + f.queued().len(), 2, "{:?}", f.sent());
    if f.sent().len() == 2 {
        assert_eq!(f.row(&handover.id).phase, HandoverPhase::Waiting);
    } else {
        assert_eq!(f.queued(), ["second"]);
    }
}

#[tokio::test(start_paused = true)]
async fn what_outlives_the_turn_is_named_and_stopped_one_at_a_time() {
    let f = Fixture::working_with_help().await;
    let handover = f.begin().await;
    f.end_turn().await;
    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Waiting);

    let left = f.host.stop_handover_work(&f.chat, "child").await.unwrap();
    settle(&f.host).await;

    assert_eq!(f.fake.stopped_sub_agents(), ["child"]);
    assert_eq!(f.interrupts(), 0);
    assert_eq!(left.outstanding.len(), 2, "until the Harness says it ended");
    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Waiting);

    f.emit(EventKind::SubAgentEnded {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        outcome: ticketd_chat_host::SubAgentOutcome::Completed,
        detail: None,
    })
    .await;
    let tasks_before = f.task_stops();
    f.host.stop_handover_work(&f.chat, "sh").await.unwrap();
    settle(&f.host).await;
    assert_eq!(f.task_stops(), tasks_before + 1);

    // Something that has ended meanwhile is no error.
    let left = f.host.stop_handover_work(&f.chat, "child").await.unwrap();
    assert!(left.outstanding.iter().all(|work| work.id != "child"));
    assert_eq!(
        f.core().open_chat_handover(&f.chat).unwrap().unwrap().id,
        handover.id
    );
}

#[tokio::test(start_paused = true)]
async fn stopping_only_the_turn_leaves_its_helpers_and_the_handoff() {
    let f = Fixture::working_with_help().await;
    let handover = f.begin().await;
    let listed = f.release_listed().await;
    let running = listed
        .iter()
        .find(|work| work.0 == OutstandingKind::Turn)
        .unwrap()
        .1
        .clone();

    f.host.stop_handover_work(&f.chat, &running).await.unwrap();
    settle(&f.host).await;

    assert_eq!(f.interrupts(), 1);
    assert_eq!(f.task_stops(), 0);
    assert!(f.fake.stopped_sub_agents().is_empty());
    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Waiting);
}

impl Fixture {
    async fn release_listed(&self) -> Vec<(OutstandingKind, String)> {
        self.host
            .release(&self.chat)
            .await
            .unwrap()
            .outstanding
            .into_iter()
            .map(|work| (work.kind, work.id))
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_fails_at_a_limit_still_reaches_review_and_schedules_nothing() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.begin().await;

    f.emit(EventKind::TurnEnded {
        turn: turn("turn-1"),
        outcome: TurnOutcome::Failed(Problem {
            kind: ProblemKind::QuotaExhausted,
            message: "out of quota".into(),
            detail: None,
            resets_at: None,
        }),
        submissions: Vec::new(),
    })
    .await;

    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Review);
    assert_eq!(f.outgoing_end(), Some(OutgoingEnd::Limit));
    assert!(held_error(
        f.host
            .continue_after_limit(&f.chat, std::time::SystemTime::now())
            .await,
    ));
    assert_eq!(f.core().chat(&f.chat).unwrap().continue_at, None);
    assert_eq!(f.sent(), ["first"]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_handoff_waits_keeps_it_waiting_and_the_queue_paused() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.begin().await;
    f.write_draft(&handover.id, "Check duplicate charges.");

    f.host.stop(&f.chat).await.unwrap();
    settle(&f.host).await;

    let row = f.row(&handover.id);
    assert_eq!(row.phase, HandoverPhase::Waiting);
    assert_eq!(row.waits, Some(HandoverWait::Stopped));
    assert_eq!(row.draft, "Check duplicate charges.");
    assert!(f.live().await.held);
    assert!(f.core().chat(&f.chat).unwrap().queue_paused);
    assert_eq!(f.interrupts(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_in_review_leaves_the_review() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.end_turn().await;
    let handover = f.begin().await;

    f.host.stop(&f.chat).await.unwrap();
    settle(&f.host).await;

    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Review);
    assert_eq!(f.row(&handover.id).waits, Some(HandoverWait::Stopped));

    // Stop pressed twice, with the first one's save still on its way.
    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    // SQLite waits by the wall clock, so this part does too.
    tokio::time::resume();
    let stop = || {
        let (host, chat) = (f.host.clone(), f.chat.clone());
        tokio::spawn(async move { host.stop(&chat).await })
    };
    let first = stop();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(f.live().await.saving);
    let second = stop();
    tokio::time::sleep(Duration::from_millis(100)).await;
    writer.execute_batch("ROLLBACK").unwrap();
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    tokio::time::pause();
    settle(&f.host).await;

    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Review);
}

#[tokio::test(start_paused = true)]
async fn cancel_while_waiting_leaves_the_turn_and_its_helpers_running() {
    let f = Fixture::working_with_help().await;
    let handover = f.begin().await;

    f.cancel(&handover).await;

    assert_eq!(f.interrupts(), 0);
    assert_eq!(f.task_stops(), 0);
    assert_eq!(f.closes(), 0);
    assert!(f.core().chat(&f.chat).unwrap().queue_paused);
}

#[tokio::test(start_paused = true)]
async fn finishing_here_in_review_resumes_the_same_session_for_the_next_message() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: ticketd_chat_host::NativeSessionId::new("thread"),
    })
    .await;
    f.end_turn().await;
    let handover = f.begin().await;

    f.cancel(&handover).await;
    f.resume_queue().await;
    f.send("one more").await;

    assert_eq!(f.sent(), ["first", "one more"]);
    assert!(
        matches!(
            f.fake.opens().last().unwrap().session,
            SessionStart::Resume(_)
        ),
        "{:?}",
        f.fake.opens().last().unwrap().session
    );
}

#[tokio::test(start_paused = true)]
async fn after_a_restart_the_review_says_the_turn_was_lost_and_sends_nothing() {
    let mut f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.begin().await;
    f.write_draft(&handover.id, "Check duplicate charges.");

    f.host.quit().await;
    f.host = start_host(&f.path, &f.fake);
    f.host.check_handover(&f.chat).await.unwrap();
    settle(&f.host).await;

    assert_eq!(f.row(&handover.id).phase, HandoverPhase::Review);
    assert_eq!(f.row(&handover.id).draft, "Check duplicate charges.");
    assert!(matches!(
        f.outgoing_end(),
        Some(OutgoingEnd::Lost | OutgoingEnd::Stopped)
    ));
    assert_eq!(f.sent(), ["first"]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_a_message_waits_for_a_busy_workspace_still_holds_the_handoff() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let handover = f.begin().await;
    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();

    // SQLite waits by the wall clock, so this part does too.
    tokio::time::resume();
    let after = |wait| tokio::time::sleep(Duration::from_millis(wait));
    let (_, stopped, ()) = tokio::join!(
        // It may be given up: a message waits only briefly for a busy Workspace.
        f.host.send(&f.chat, None, "publish", SendMode::Auto),
        async {
            after(50).await;
            f.host.stop(&f.chat).await
        },
        async {
            after(150).await;
            writer.execute_batch("ROLLBACK").unwrap();
        },
    );
    tokio::time::pause();
    stopped.unwrap();
    settle(&f.host).await;

    assert_eq!(f.row(&handover.id).waits, Some(HandoverWait::Stopped));
    assert!(f.core().chat(&f.chat).unwrap().queue_paused);
    assert_eq!(f.interrupts(), 1);
}
