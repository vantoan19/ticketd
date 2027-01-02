//! What was waiting when a Chat was handed over never reaches a Harness by itself, and
//! goes like a message from the composer once the person sends it.

use std::time::Duration;

use ticketd_chat_host::{EventKind, NativeSubAgentId, SendMode, SubAgentOutcome, SubAgentStart};
use ticketd_core::{
    BeginHandover, HandoverPhase, HandoverTiming, HandoverTo, HeldChatMessage, harnesses::CODEX,
};

use super::super::{hold, settle, turn};
use super::Handoff;

const MARKER: &str = "HELD-MARKER publish the branch";

impl Handoff {
    /// A Chat handed over with one message that was waiting before the handoff.
    async fn holding() -> (Self, String) {
        let h = Self::new().await;
        h.f.send("Build the refund page.").await;
        h.f.host
            .send(&h.f.chat, None, MARKER, SendMode::Queue)
            .await
            .unwrap();
        let id = h.begin_when("handover", HandoverTiming::AfterTurn).await;
        h.f.end_turn().await;
        h.continue_with(&id, "Check duplicate charges.").await;
        assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
        let held = h.held();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].message.text, MARKER);
        (h, id)
    }

    fn held(&self) -> Vec<HeldChatMessage> {
        self.f.core().chat_held_messages(&self.f.chat).unwrap()
    }

    /// Whether either program was given the waiting words, as text or as context.
    fn marker_reached_a_program(&self) -> bool {
        format!("{:?}{:?}", self.f.fake.written(), self.to.written()).contains("HELD-MARKER")
    }

    /// Nothing the last step did sent the message or took it out of waiting.
    async fn assert_still_held(&self, way: &str) {
        settle(&self.f.host).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        settle(&self.f.host).await;
        assert!(!self.marker_reached_a_program(), "{way} sent it");
        assert_eq!(self.held().len(), 1, "{way} moved it");
    }

    async fn begin_to(&self, request: &str, agent_id: String) -> String {
        let begin = BeginHandover {
            cancel_restart: None,
            request_id: request.to_owned(),
            chat_id: self.f.chat.clone(),
            to: HandoverTo {
                agent_id: Some(agent_id),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::AfterTurn,
        };
        hold(&self.f.host, &self.f.path, begin).await.id
    }

    async fn send_held(&self, command: &str) {
        let message = self.held()[0].message.id.clone();
        self.f
            .host
            .send_held(&self.f.chat, &message, command, None)
            .await
            .unwrap();
        settle(&self.f.host).await;
    }

    async fn pause_queue(&self) {
        self.f
            .core()
            .set_chat_queue_paused(&self.f.chat, true)
            .unwrap();
        self.f.host.notify_changed(&self.f.chat).await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_but_the_person_sends_a_held_message() {
    let (mut h, _) = Handoff::holding().await;
    let message = h.held()[0].message.id.clone();
    let chat = h.f.chat.clone();

    h.end_destination_turn().await;
    h.assert_still_held("the end of a Turn").await;

    h.f.send("Next.").await;
    h.assert_still_held("Send").await;

    // Also what Steer from the keyboard does with the top of the Queue.
    assert!(h.f.host.send_queued_now(&chat, &message).await.is_err());
    h.assert_still_held("Send now and Steer during a Turn")
        .await;
    h.end_destination_turn().await;
    assert!(h.f.host.send_queued_now(&chat, &message).await.is_err());
    h.assert_still_held("Send now").await;

    h.pause_queue().await;
    h.f.resume_queue().await;
    h.assert_still_held("Resume").await;

    // Resend is for a delivery nothing confirmed; asked of a held message it says
    // where to send it from, and changes nothing.
    h.f.resume_queue().await;
    let refused = h.f.host.resend(&chat, &message).await.unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("Send it from the held messages."),
        "{refused}"
    );
    assert!(!h.f.core().chat(&chat).unwrap().queue_paused);
    h.assert_still_held("Resend").await;

    ticketd_chat_host::test_hooks::restart_after_limit(&h.f.host, &chat)
        .await
        .unwrap();
    h.assert_still_held("a usage-limit restart").await;
    h.end_destination_turn().await;

    drop(h.f.live().await);
    h.assert_still_held("reopening the Chat").await;

    // Back to the Harness it came from: it still waits, for the one it was written for.
    let builder = h.agent("Builder", CODEX.key.clone());
    let back = h.begin_to("back", builder).await;
    h.assert_still_held("beginning a handoff back").await;
    h.continue_with(&back, "Back to you.").await;
    assert_eq!(h.row(&back).phase, HandoverPhase::Accepted);
    h.assert_still_held("handing back").await;
    assert_eq!(h.held()[0].to.agent_id, None);

    h.restart();
    h.f.resume_queue().await;
    h.assert_still_held("a restart of ticketd").await;
}

#[tokio::test(start_paused = true)]
async fn a_finished_sub_agent_wakes_the_new_agent_without_the_held_message() {
    let h = Handoff::new().await;
    h.f.send("Build the refund page.").await;
    h.f.host
        .send(&h.f.chat, None, MARKER, SendMode::Queue)
        .await
        .unwrap();
    let second = h.agent("Second", CODEX.key.clone());
    let id = h.begin_to("to-second", second).await;
    h.f.end_turn().await;
    h.continue_with(&id, "Check duplicate charges.").await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
    let woken_after = h.f.sent().len();

    h.f.emit(EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        parent: None,
        tool: None,
        started_by_person: false,
        background: true,
        native: serde_json::json!({"description": "Worker"}),
    }))
    .await;
    h.f.emit(EventKind::TurnEnded {
        turn: turn(&format!("turn-{woken_after}")),
        outcome: ticketd_chat_host::TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    h.f.emit(EventKind::SubAgentEnded {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        outcome: SubAgentOutcome::Completed,
        detail: None,
    })
    .await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    settle(&h.f.host).await;

    assert_eq!(h.f.sent().len(), woken_after + 1, "the wake-up went");
    assert!(!h.marker_reached_a_program());
    assert_eq!(h.held().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_held_message_the_person_sends_goes_at_once_also_from_a_paused_queue_and_only_once() {
    let (h, _) = Handoff::holding().await;
    h.end_destination_turn().await;
    h.pause_queue().await;
    let message = h.held()[0].message.id.clone();

    h.send_held("click").await;
    h.f.host
        .send_held(&h.f.chat, &message, "click", None)
        .await
        .unwrap();
    settle(&h.f.host).await;

    assert_eq!(h.received_text().last().unwrap(), MARKER);
    assert_eq!(h.received().len(), 2);
    assert!(h.held().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_held_message_sent_during_a_turn_goes_like_one_from_the_composer() {
    let (h, _) = Handoff::holding().await;
    h.end_destination_turn().await;
    h.f.send("Next.").await;

    h.send_held("click").await;
    assert!(h.held().is_empty());
    // It steers the Turn, or waits for its end; it never needs another click.
    h.end_destination_turn().await;

    assert!(h.marker_reached_a_program());
    assert!(h.f.queued().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_held_message_is_not_sent_while_a_handoff_is_open() {
    let (h, _) = Handoff::holding().await;
    h.end_destination_turn().await;
    let builder = h.agent("Builder", CODEX.key.clone());
    h.begin_to("back", builder).await;
    let message = h.held()[0].message.id.clone();

    assert!(
        h.f.host
            .send_held(&h.f.chat, &message, "click", None)
            .await
            .is_err()
    );
    h.assert_still_held("a refused send").await;
}

#[tokio::test(start_paused = true)]
async fn a_held_message_can_be_taken_back_to_the_composer_and_sent_as_new_words() {
    let (h, _) = Handoff::holding().await;
    h.end_destination_turn().await;
    let message = h.held()[0].message.id.clone();

    let (text, _) =
        h.f.host
            .prepare_queue_edit(&h.f.chat, &message)
            .await
            .unwrap();
    assert_eq!(text, MARKER);
    assert!(
        h.f.host
            .confirm_queue_edit(&h.f.chat, &message, "transfer")
            .await
            .unwrap()
    );
    h.f.host
        .send_replacing(
            &h.f.chat,
            Some("rewritten"),
            "Publish it to staging.",
            SendMode::Auto,
            Vec::new(),
            vec![message],
        )
        .await
        .unwrap();
    settle(&h.f.host).await;

    assert_eq!(h.received_text().last().unwrap(), "Publish it to staging.");
    assert!(h.held().is_empty());
}

#[tokio::test(start_paused = true)]
async fn words_written_for_the_destination_never_reach_the_source_after_a_stop() {
    let (h, id) = Handoff::reviewing().await;
    let open = h.to.hold_next_open();
    h.continue_with(&id, "Check duplicate charges.").await;
    h.f.send(MARKER).await;

    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let stopped = tokio::spawn(async move { host.stop(&chat).await });
    settle(&h.f.host).await;
    let _ = open.send(());
    stopped.await.unwrap().unwrap();
    settle(&h.f.host).await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Review);
    // The handoff is still open: the message goes on waiting behind it.
    assert!(
        !h.marker_reached_a_program(),
        "giving the Chat back sent it"
    );

    h.f.host.cancel_handover(&id).await.unwrap();
    h.f.resume_queue().await;
    h.assert_still_held("cancel and Resume").await;
}
