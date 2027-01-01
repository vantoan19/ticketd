//! The draft for the next Agent, from a running Turn to one send, and another
//! destination picked on the way.

use ticketd_core::{
    ChatAttachmentContent, Error, HandoverPhase, HandoverTiming, HandoverTo, harnesses::ANTIGRAVITY,
};

use ticketd_test_support::chat::Written;

use super::super::{HostError, settle};
use super::Handoff;

fn file() -> ChatAttachmentContent {
    ChatAttachmentContent::from_data_url("notes.txt", "data:text/plain;base64,c25hcHNob3Q=", 100)
        .unwrap()
}

impl Handoff {
    fn to(&self, agent: &str) -> HandoverTo {
        HandoverTo {
            agent_id: Some(agent.to_owned()),
            ..HandoverTo::default()
        }
    }

    async fn change_to(&self, id: &str, request: &str, agent: &str) -> Result<(), HostError> {
        self.f
            .host
            .change_handover_destination(id, request, self.to(agent))
            .await
            .map(|_| ())?;
        settle(&self.f.host).await;
        Ok(())
    }

    fn destination(&self, id: &str) -> Option<String> {
        self.row(id).to.agent_name
    }
}

#[tokio::test(start_paused = true)]
async fn the_draft_written_while_the_turn_runs_goes_once_with_its_files_on_continue() {
    let h = Handoff::new().await;
    h.f.send("Build the refund page.").await;
    let id = h.begin_when("handover", HandoverTiming::AfterTurn).await;
    h.f.core()
        .save_chat_handover_draft(&id, "Check duplicate charges.")
        .unwrap();
    h.f.core()
        .add_chat_handover_draft_files(&id, &[file()])
        .unwrap();

    h.f.end_turn().await;
    settle(&h.f.host).await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Review);
    assert!(h.received().is_empty(), "the end of the Turn sends nothing");

    let request = h.request(&id, "continue", "Check duplicate charges.");
    h.go_on(request).await;

    let received = h.received();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].text, "Check duplicate charges.");
    assert_eq!(received[0].attachments, [file()]);
}

#[tokio::test(start_paused = true)]
async fn another_destination_is_reviewed_again_and_only_the_last_is_told() {
    let (h, id) = Handoff::reviewing().await;
    let security = h.agent("Security", ANTIGRAVITY.key.clone());
    let read = h.request(&id, "continue", "Check duplicate charges.");

    h.change_to(&id, "security", &security).await.unwrap();
    assert_eq!(h.destination(&id).as_deref(), Some("Security"));
    let refused = h.f.host.continue_handover(read).await;
    assert!(
        matches!(refused, Err(HostError::Core(Error::HandoverChanged { .. }))),
        "{refused:?}"
    );
    assert!(h.received().is_empty());

    h.continue_with(&id, "Check duplicate charges.").await;
    assert_eq!(h.received_text(), ["Check duplicate charges."]);
    assert_eq!(h.row(&id).to.agent_id.as_deref(), Some(security.as_str()));
}

#[tokio::test(start_paused = true)]
async fn a_change_of_destination_and_continue_at_once_never_send_to_the_unseen_one() {
    let (h, id) = Handoff::reviewing().await;
    let security = h.agent("Security", ANTIGRAVITY.key.clone());
    let read = h.request(&id, "continue", "Check duplicate charges.");

    let (continued, changed) = tokio::join!(
        h.f.host.continue_handover(read),
        h.f.host
            .change_handover_destination(&id, "security", h.to(&security))
    );
    settle(&h.f.host).await;

    assert!(continued.is_ok() != changed.is_ok());
    if continued.is_ok() {
        assert_eq!(h.destination(&id).as_deref(), Some("Reviewer"));
        assert_eq!(h.received().len(), 1);
    } else {
        assert!(h.received().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn the_destination_can_change_while_the_turn_still_runs() {
    let h = Handoff::new().await;
    let security = h.agent("Security", ANTIGRAVITY.key.clone());
    h.f.send("Build the refund page.").await;
    let id = h.begin_when("handover", HandoverTiming::AfterTurn).await;

    h.change_to(&id, "security", &security).await.unwrap();

    assert_eq!(h.row(&id).phase, HandoverPhase::Waiting);
    h.f.end_turn().await;
    settle(&h.f.host).await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Review);
    assert_eq!(h.destination(&id).as_deref(), Some("Security"));
    assert!(h.received().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stop_cancels_a_second_handoff_of_a_chat_that_was_handed_off() {
    let (mut h, id) = Handoff::reviewing().await;
    h.continue_with(&id, "Check duplicate charges.").await;
    h.reviewer = h.agent("Builder", ticketd_core::harnesses::CODEX.key.clone());
    let back = h.begin_when("back", HandoverTiming::AfterTurn).await;

    h.f.host.stop(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    assert_eq!(h.row(&back).phase, HandoverPhase::Cancelled);
    assert!(h.f.core().chat(&h.f.chat).unwrap().queue_paused);
    let interrupts =
        h.to.written()
            .iter()
            .filter(|written| matches!(written, Written::Interrupt(_)))
            .count();
    assert_eq!(interrupts, 1);
}
