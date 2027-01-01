//! An Agent on another Harness than their own, through the window's own commands: what
//! is offered, and every place that says who is responsible.

use ticketd_core::{AgentChanges, AgentHarness, ChatListFilter, HandoverTiming, RunsWith};

use super::*;
use crate::chats::{BeginHandoverInput, ContinueHandoverInput, handover::HandoverToInput};

impl Fixture {
    /// Hands the Chat to Builder, on `harness` when one is picked, up to the Continue
    /// that sends the message.
    pub(super) async fn hand_to(
        &self,
        chat: &str,
        agent: &str,
        harness: Option<&str>,
        request: &str,
    ) {
        let handover = self
            .chats
            .begin_handover(BeginHandoverInput {
                cancel_restart: None,
                request_id: request.into(),
                chat_id: chat.into(),
                to: HandoverToInput {
                    agent_id: Some(agent.into()),
                    harness: harness.map(Into::into),
                    ..HandoverToInput::default()
                },
                timing: HandoverTiming::Now,
            })
            .await
            .unwrap();
        wait_until("the review is ready", || {
            self.core().chat_handover(&handover).unwrap().phase
                == ticketd_core::HandoverPhase::Review
        })
        .await;
        self.chats
            .save_handover_draft(handover.clone(), "Take over.".into())
            .await
            .unwrap();
        let review = self.chats.handover_review(handover.clone()).await.unwrap();
        self.chats
            .continue_handover(
                ContinueHandoverInput {
                    request_id: format!("continue-{request}"),
                    handover_id: handover,
                    text: "Take over.".into(),
                    draft_revision: review.draft_revision,
                    left_out: Vec::new(),
                    seen: review.review.parts,
                    access: Vec::new(),
                },
                Vec::new(),
            )
            .await
            .unwrap();
        settle().await;
    }
}

#[tokio::test(start_paused = true)]
async fn every_place_says_the_agent_and_the_harness_of_this_chat_only() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let ticket = f.core().create_ticket("Fix the retry").unwrap();
    let builder = f
        .core()
        .create_agent(AgentChanges {
            name: Some("Builder".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: Some("codex-model".into()),
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let id = f.linked_chat(&ticket.id).await;
    f.end_turn().await;
    f.hand_to(&id, &builder, None, "take").await;
    wait_until("Builder has the Chat", || {
        f.core().chat_owner(&id).unwrap().agent.is_some()
    })
    .await;
    // The opening's Turn on Codex ends before anything else moves.
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;

    // Switch Harness offers Builder there, and nobody else is dropped.
    let offered = f.chats.handover_choices(id.clone()).await.unwrap();
    assert!(!offered.from.for_this_chat_only);
    let there = offered
        .harnesses
        .iter()
        .find(|choice| choice.to.harness.id == "claude-code")
        .unwrap();
    assert!(there.blocker.is_none(), "{:?}", there.blocker);
    assert_eq!(there.to.agent.as_ref().unwrap().name, "Builder");
    assert!(there.to.for_this_chat_only);
    assert_eq!(there.to.model, None);

    f.hand_to(&id, &builder, Some("claude-code"), "move").await;
    wait_until("the message reaches Claude Code", || {
        claude
            .written()
            .iter()
            .any(|written| matches!(written, Written::Submit(_)))
    })
    .await;
    let submission = claude
        .written()
        .into_iter()
        .find_map(|written| match written {
            Written::Submit(submission) => Some(submission.submission),
            _ => None,
        })
        .unwrap();
    let turn = NativeTurnId::new("claude-turn");
    for kind in [
        EventKind::TurnStarted {
            turn: turn.clone(),
            origin: None,
        },
        EventKind::SubmissionEvidence {
            submission,
            evidence: DeliveryEvidence::Processing { turn },
        },
    ] {
        assert!(claude.emit(kind).await);
        settle().await;
    }
    wait_until("the move is accepted", || {
        f.core().open_chat_handover(&id).unwrap().is_none()
    })
    .await;

    let rows = f.chats.list(ChatListFilter::Active).unwrap();
    let row = rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(row.started_agent_name.as_deref(), Some("Builder"));
    assert_eq!(row.harness_name, "Claude Code");
    assert!(row.for_this_chat_only);
    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.agent_name.as_deref(), Some("Builder"));
    assert!(opened.snapshot.chat.for_this_chat_only);
    let at_work = f.agents(&ticket.id);
    let main = at_work.iter().find(|agent| agent.chat_id == id).unwrap();
    assert_eq!(main.agent_name.as_deref(), Some("Builder"));
    assert_eq!(main.harness_name, "Claude Code");
    assert!(main.for_this_chat_only);

    // The profile catches up: the words go away without anything being saved.
    f.core()
        .update_agent(
            &builder,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: AgentHarness::ClaudeCode,
                    model: None,
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    let rows = f.chats.list(ChatListFilter::Active).unwrap();
    assert!(!rows.iter().any(|row| row.for_this_chat_only));
}
