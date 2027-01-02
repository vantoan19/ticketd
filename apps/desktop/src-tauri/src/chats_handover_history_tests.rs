//! What a fresh session is given of a Chat that was handed off: nothing from before.

use ticketd_core::{AgentChanges, AgentHarness, RunsWith};

use super::*;

#[tokio::test(start_paused = true)]
async fn a_fresh_session_takes_up_no_history_from_before_the_handoff() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "SAID-BEFORE-THE-HANDOFF".to_owned(),
    })
    .await;
    f.end_turn().await;
    let reviewer = f
        .core()
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    f.hand_to(&id, &reviewer, None, "take").await;
    wait_until("Reviewer has the Chat", || {
        f.core().open_chat_handover(&id).unwrap().is_none()
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;

    f.chats.resume(&id, HistorySelection::All).await.unwrap();
    f.chats.send(&id, "continue", SendMode::Auto).await.unwrap();
    wait_until("the fresh session receives the follow-up", || {
        f.submitted().len() >= 3
    })
    .await;

    // The message goes to Reviewer, so the history is in its context, not its words.
    let sent = f
        .fake
        .written()
        .into_iter()
        .rev()
        .find_map(|written| match written {
            Written::Submit(submission) => Some(format!(
                "{}\n{}",
                submission.context.concat(),
                submission.text
            )),
            _ => None,
        })
        .unwrap();
    assert!(sent.contains("Take over."), "{sent}");
    assert!(!sent.contains("SAID-BEFORE-THE-HANDOFF"), "{sent}");
    assert!(!sent.contains("User:\nfirst"), "{sent}");
}
