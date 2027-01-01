//! An Agent on another Harness than their own, through the window's own commands: what
//! is offered, and every place that says who is responsible.

use ticketd_core::{
    AgentChanges, AgentHarness, ChatListFilter, HandoverPhase, HandoverTiming, RunsWith,
};

use std::sync::atomic::Ordering;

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

#[tokio::test(start_paused = true)]
async fn until_the_destination_has_the_message_the_chat_shows_who_works_in_it() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let ticket = f.core().create_ticket("Fix the retry").unwrap();
    let id = f.linked_chat(&ticket.id).await;
    f.end_turn().await;
    // A sign-in and settings of the source's, which the move takes off the Chat.
    rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE chats SET codex_account = ?1, effective_settings = ?2 WHERE id = ?3",
            [
                r#"{"id":"0b0f5c2e-9d0a-4a47-9a43-2a6f0f3c7d11","name":"Work"}"#,
                r#"{"model":"codex-model"}"#,
                id.as_str(),
            ],
        )
        .unwrap();
    // Who the open Chat and its list row name, and the row's model.
    let shown = async || {
        let (opened, _) = f.open(&id).await;
        let state = opened.snapshot.chat;
        let rows = f.chats.list(ChatListFilter::Active).unwrap();
        let row = rows.into_iter().find(|row| row.id == id).unwrap();
        assert_eq!(row.harness_id, state.harness.id);
        assert_eq!(row.harness_name, state.harness.name);
        let account = state.codex_account.map(|account| account.name);
        (state.harness.id, account, row.model)
    };
    let source = (
        "codex".to_owned(),
        Some("Work".to_owned()),
        Some("codex-model".to_owned()),
    );
    let phase = |handover: &str| f.core().chat_handover(handover).unwrap().phase;

    // The destination's program opens slowly, then never says it took the message.
    let opens = claude.hold_next_open();
    let reply = claude.hold_next_submit();
    let first = switch(&f, &id, "first").await;
    assert_eq!(phase(&first), HandoverPhase::Starting);
    assert_eq!(shown().await, source);
    opens.send(()).unwrap();
    wait_until("the message is written", || {
        phase(&first) == HandoverPhase::Sending
    })
    .await;
    assert_eq!(shown().await, source);
    drop(reply);
    tokio::time::sleep(std::time::Duration::from_secs(600)).await;
    settle().await;
    assert_eq!(phase(&first), HandoverPhase::Unknown);
    assert_eq!(shown().await, source);

    f.chats.set_aside_handover(&first).await.unwrap();
    wait_until("the source has the Chat again", || {
        f.core().open_chat_handover(&id).unwrap().is_none()
    })
    .await;
    // No program runs now, and then no Chat names a model.
    let (harness, account, _) = source;
    assert_eq!(shown().await, (harness, account, None));

    let second = switch(&f, &id, "second").await;
    wait_until("the message reaches Claude Code", || {
        phase(&second) == HandoverPhase::Sending
    })
    .await;
    let submission = claude
        .written()
        .into_iter()
        .rev()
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
    let (harness, account, _) = shown().await;
    assert_eq!((harness.as_str(), account), ("claude-code", None));
}

/// Switches the Chat to Claude Code, up to the Continue that sends the message.
async fn switch(f: &Fixture, chat: &str, request: &str) -> String {
    let (handover, go_on) = reviewed(f, chat, request).await;
    f.chats
        .continue_handover(go_on(), Vec::new())
        .await
        .unwrap();
    settle().await;
    handover
}

/// A switch to Claude Code that waits for the person, and the Continue they would send.
async fn reviewed(
    f: &Fixture,
    chat: &str,
    request: &str,
) -> (String, impl Fn() -> ContinueHandoverInput + use<>) {
    let handover = f
        .chats
        .begin_handover(BeginHandoverInput {
            cancel_restart: None,
            request_id: request.into(),
            chat_id: chat.into(),
            to: HandoverToInput {
                harness: Some("claude-code".into()),
                ..HandoverToInput::default()
            },
            timing: HandoverTiming::Now,
        })
        .await
        .unwrap();
    wait_until("the review is ready", || {
        f.core().chat_handover(&handover).unwrap().phase == HandoverPhase::Review
    })
    .await;
    f.chats
        .save_handover_draft(handover.clone(), "Take over.".into())
        .await
        .unwrap();
    let review = f.chats.handover_review(handover.clone()).await.unwrap();
    let (id, request) = (handover.clone(), format!("continue-{request}"));
    let go_on = move || ContinueHandoverInput {
        request_id: request.clone(),
        handover_id: id.clone(),
        text: "Take over.".into(),
        draft_revision: review.draft_revision,
        left_out: Vec::new(),
        seen: review.review.parts.clone(),
        access: Vec::new(),
    };
    (handover, go_on)
}

/// By the wall clock: a planning Turn runs on the app's own runtime, which has no other.
#[tokio::test]
async fn the_planning_turn_of_a_handoff_is_followed_through_a_busy_workspace() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let planning = || {
        let core = f.core();
        let day = core.today_day(chrono::Local::now()).unwrap();
        core.latest_planning_turn(day).unwrap().unwrap()
    };
    f.chats
        .start_today_planning(
            Some(ticketd_core::today::PlanningHelper::App { id: "codex".into() }),
            false,
        )
        .await
        .unwrap();
    let id = planning().chat_id;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.end_turn().await;
    wait_until("the first plan is made", || planning().state == "finished").await;

    let (_, go_on) = reviewed(&f, &id, "plan").await;
    f.chats
        .continue_handover(go_on(), Vec::new())
        .await
        .unwrap();
    wait_until("the message is written", || {
        claude
            .written()
            .iter()
            .any(|written| matches!(written, Written::Submit(_)))
    })
    .await;
    // Longer than it takes whoever follows the Turn to look again.
    f.storage_locked.store(true, Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    f.storage_locked.store(false, Ordering::SeqCst);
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
            evidence: DeliveryEvidence::Processing { turn: turn.clone() },
        },
    ] {
        assert!(claude.emit(kind).await);
        settle().await;
    }
    // The same press again, answered again.
    f.chats
        .continue_handover(go_on(), Vec::new())
        .await
        .unwrap();
    assert_eq!(planning().state, "working");
    assert!(
        claude
            .emit(EventKind::TurnEnded {
                turn,
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await
    );
    settle().await;
    wait_until("the new plan is made", || planning().state == "finished").await;
}
