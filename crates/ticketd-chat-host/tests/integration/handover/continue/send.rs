//! Sending is the approval: a saved message goes by itself once, and after anything
//! that says to wait it goes only on the person's click.

use ticketd_chat_host::{
    BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskStart, EventKind,
    NativeBackgroundTaskId, NativeItemId, Problem, ProblemKind, SendMode, StopReason, TurnEnding,
    TurnOutcome,
};
use ticketd_core::{
    BeginHandover, ChatTurnState, HandoverPhase, HandoverTiming, HandoverTo, HandoverWait,
};
use ticketd_test_support::chat::Written;

use super::super::{sent_with, settle, sign_out, turn};
use super::Handoff;

const TEXT: &str = "Check duplicate charges.";

impl Handoff {
    /// The composer's Send.
    async fn send_to_reviewer(&self) -> String {
        let begin = BeginHandover {
            cancel_restart: None,
            request_id: "send".to_owned(),
            chat_id: self.f.chat.clone(),
            to: HandoverTo {
                agent_id: Some(self.reviewer.clone()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::AfterTurn,
        };
        let sent = self.f.host.send_handover(sent_with(begin, TEXT)).await;
        settle(&self.f.host).await;
        sent.unwrap().id
    }

    /// A Turn of the source runs.
    async fn building() -> Self {
        let h = Self::new().await;
        h.f.send("Build the refund page.").await;
        h
    }

    /// Nothing reached the destination, and the message waits for this.
    fn assert_waits(&self, id: &str, why: HandoverWait) {
        assert_eq!(self.row(id).waits, Some(why), "{:?}", self.row(id));
        assert!(self.received().is_empty());
    }

    async fn click(&self, id: &str) {
        self.go_on(id).await;
        self.arrives(id).await;
        assert_eq!(self.received_text(), [TEXT]);
    }

    async fn ends(&self, outcome: TurnOutcome) {
        self.f
            .emit(EventKind::TurnEnded {
                turn: turn("turn-1"),
                outcome,
                submissions: Vec::new(),
            })
            .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_sent_while_a_turn_runs_goes_once_with_the_final_answer() {
    let h = Handoff::building().await;
    let id = h.send_to_reviewer().await;
    assert!(h.received().is_empty());

    h.f.emit(EventKind::TextDelta {
        turn: turn("turn-1"),
        item: NativeItemId::new("answer"),
        text: "FINAL-ANSWER".to_owned(),
    })
    .await;
    h.f.end_turn().await;
    h.arrives(&id).await;
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    let received = h.received();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].text, TEXT);
    let context = received[0].context.concat();
    assert!(context.contains("FINAL-ANSWER"), "{context}");
    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
}

#[tokio::test(start_paused = true)]
async fn a_message_sent_in_an_idle_chat_goes_at_once() {
    let h = Handoff::building().await;
    h.f.end_turn().await;

    let id = h.send_to_reviewer().await;
    h.arrives(&id).await;

    assert_eq!(h.received_text(), [TEXT]);
}

#[tokio::test(start_paused = true)]
async fn a_background_task_keeps_the_message_and_its_end_lets_it_go() {
    let h = Handoff::building().await;
    h.f.emit(EventKind::BackgroundTaskStarted(BackgroundTaskStart {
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
    h.f.end_turn().await;
    let id = h.send_to_reviewer().await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Waiting);
    assert!(h.received().is_empty());

    h.f.emit(EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
        task: NativeBackgroundTaskId::new("sh"),
        run: None,
        outcome: BackgroundTaskOutcome::Completed,
        summary: None,
        output_file: None,
        exit_code: Some(0),
        detail: None,
    }))
    .await;
    h.arrives(&id).await;

    assert_eq!(h.received_text(), [TEXT]);
}

#[tokio::test(start_paused = true)]
async fn taking_over_now_stops_the_turn_and_sends() {
    let h = Handoff::building().await;
    let id = h.send_to_reviewer().await;

    h.f.host.take_over_now(&id).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(h.f.interrupts(), 1);
    h.ends(TurnOutcome::Interrupted).await;
    h.arrives(&id).await;

    assert_eq!(h.received_text(), [TEXT]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_message_waits_for_the_turn_keeps_it_until_a_click() {
    let h = Handoff::building().await;
    let id = h.send_to_reviewer().await;

    h.f.host.stop(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    h.ends(TurnOutcome::Interrupted).await;

    h.assert_waits(&id, HandoverWait::Stopped);
    h.click(&id).await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_source_closes_keeps_the_message_until_a_click() {
    let h = Handoff::building().await;
    h.f.end_turn().await;
    let close = h.f.fake.hold_next_close();
    let id = h.send_to_reviewer().await;

    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let stopped = tokio::spawn(async move { host.stop(&chat).await });
    settle(&h.f.host).await;
    let _ = close.send(());
    stopped.await.unwrap().unwrap();
    settle(&h.f.host).await;

    h.assert_waits(&id, HandoverWait::Stopped);
    h.click(&id).await;
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_fails_or_reaches_a_limit_keeps_the_message_until_a_click() {
    for (kind, why) in [
        (ProblemKind::Other, HandoverWait::Failed),
        (ProblemKind::QuotaExhausted, HandoverWait::Limit),
    ] {
        let h = Handoff::building().await;
        let id = h.send_to_reviewer().await;

        h.ends(TurnOutcome::Failed(Problem {
            kind,
            message: "no".to_owned(),
            detail: None,
            resets_at: None,
        }))
        .await;

        h.assert_waits(&id, why);
        h.click(&id).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_restart_keeps_the_message_until_a_click() {
    let mut h = Handoff::building().await;
    let id = h.send_to_reviewer().await;

    h.restart();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    h.assert_waits(&id, HandoverWait::Reopened);
    h.click(&id).await;
}

#[tokio::test(start_paused = true)]
async fn a_graceful_quit_is_reopened_even_when_the_harness_reports_an_interruption() {
    let mut h = Handoff::building().await;
    let id = h.send_to_reviewer().await;
    h.f.fake.report_while_closing([EventKind::TurnEnded {
        turn: turn("turn-1"),
        outcome: TurnOutcome::Interrupted,
        submissions: Vec::new(),
    }]);

    assert!(h.f.host.quit().await.is_empty());
    let core = h.f.core();
    let outgoing = core.chat_latest_turn(&h.f.chat).unwrap().unwrap();
    assert_eq!(outgoing.state, ChatTurnState::Interrupted);
    assert_eq!(
        TurnEnding::of(&outgoing),
        Some(TurnEnding::StoppedByTicketd(StopReason::Quit))
    );
    drop(core);

    h.restart();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    h.assert_waits(&id, HandoverWait::Reopened);
    h.click(&id).await;
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(h.received_text(), [TEXT]);
}

#[tokio::test(start_paused = true)]
async fn a_restart_after_a_stop_still_keeps_the_message_until_a_click() {
    let mut h = Handoff::building().await;
    h.f.end_turn().await;
    let close = h.f.fake.hold_next_close();
    let id = h.send_to_reviewer().await;
    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let stopped = tokio::spawn(async move { host.stop(&chat).await });
    settle(&h.f.host).await;
    let _ = close.send(());
    stopped.await.unwrap().unwrap();
    settle(&h.f.host).await;
    h.assert_waits(&id, HandoverWait::Stopped);

    assert!(h.f.host.quit().await.is_empty());
    h.restart();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    h.assert_waits(&id, HandoverWait::Stopped);
    h.click(&id).await;
}

#[tokio::test(start_paused = true)]
async fn an_older_queued_message_being_edited_keeps_the_handoff_waiting_and_says_why() {
    let h = Handoff::building().await;
    let older =
        h.f.host
            .send(&h.f.chat, None, "Older.", SendMode::Queue)
            .await
            .unwrap();
    let id = h.send_to_reviewer().await;
    h.f.host
        .prepare_queue_edit(&h.f.chat, &older.id)
        .await
        .unwrap();

    h.f.end_turn().await;

    h.assert_waits(&id, HandoverWait::Refused);
    assert!(
        h.row(&id)
            .refusal
            .is_some_and(|sentence| sentence.contains("being edited"))
    );
}

#[tokio::test(start_paused = true)]
async fn a_signed_out_destination_is_not_opened() {
    let h = Handoff::building().await;
    h.f.end_turn().await;
    sign_out(&h.to).await;

    let id = h.send_to_reviewer().await;

    h.assert_waits(&id, HandoverWait::SignIn);
    assert!(h.to.opens().is_empty());
}

#[tokio::test(start_paused = true)]
async fn messages_written_after_sending_follow_in_order() {
    let h = Handoff::building().await;
    let id = h.send_to_reviewer().await;
    for text in ["Then the totals.", "Then the logs."] {
        h.f.host
            .send(&h.f.chat, None, text, SendMode::Auto)
            .await
            .unwrap();
        settle(&h.f.host).await;
    }

    h.f.end_turn().await;
    h.arrives(&id).await;
    h.end_destination_turn().await;
    h.end_destination_turn().await;

    assert_eq!(
        h.received_text(),
        [TEXT, "Then the totals.", "Then the logs."]
    );
}

#[tokio::test(start_paused = true)]
async fn a_message_taken_back_while_it_waits_is_never_sent() {
    let h = Handoff::building().await;
    let id = h.send_to_reviewer().await;

    let taken = h.f.host.take_back_handover(&id).await.unwrap();
    h.f.end_turn().await;

    assert_eq!(taken.text, TEXT);
    assert!(h.received().is_empty());
    assert!(!h.f.live().await.held);
    assert!(h.f.host.start_handover(&id).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_busy_workspace_still_sends_once() {
    let h = Handoff::building().await;
    let id = h.send_to_reviewer().await;
    let writer = rusqlite::Connection::open(&h.f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();

    // Not `settle`: nothing can be saved until the writer is done.
    assert!(
        h.f.fake
            .emit(EventKind::TurnEnded {
                turn: turn("turn-1"),
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await
    );
    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    writer.execute_batch("ROLLBACK").unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    h.arrives(&id).await;

    assert_eq!(h.received_text(), [TEXT]);
    assert!(
        !h.f.fake
            .written()
            .iter()
            .any(|written| matches!(written, Written::Interrupt(_)))
    );
}
