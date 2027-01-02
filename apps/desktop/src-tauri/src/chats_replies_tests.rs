//! A private reply that waits, through the window's own state and command.

use ticketd_chat_host::AdviceCoordinator;
use ticketd_core::{
    ADVICE_TIMEOUT_MS, AgentChanges, AgentHarness, ChatObservation, ChatOwner, ChatSessionOrigin,
    ChatSubmissionIntent, HandoverTiming, NewAdvice, RunsWith,
};

use super::*;
use crate::chats::{BeginHandoverInput, handover::HandoverToInput, replies::ReplyStandingView};

const ANSWER: &str = "ANSWER-MARKER: the retry can charge twice";

impl Fixture {
    fn saved_agent(&self, name: &str, advisers: &[&str]) -> String {
        self.core()
            .create_agent(AgentChanges {
                name: Some(name.into()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: None,
                }),
                advisers: Some(advisers.iter().map(|id| (*id).to_owned()).collect()),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id
    }

    async fn turn_ends(&self, turn: &str) {
        self.emit(EventKind::TurnEnded {
            turn: NativeTurnId::new(turn),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await;
    }

    /// A handoff that waits for the Turn that is running.
    async fn waits_for_the_turn(&self, chat_id: &str, agent: &str, request: &str) -> String {
        self.emit(EventKind::TurnStarted {
            turn: NativeTurnId::new("turn-3"),
            origin: None,
        })
        .await;
        wait_until("the Turn is running", || {
            self.core()
                .chat_latest_turn(chat_id)
                .unwrap()
                .is_some_and(|turn| turn.state == ChatTurnState::Active)
        })
        .await;
        self.chats
            .send_handoff(
                BeginHandoverInput {
                    request_id: request.into(),
                    chat_id: chat_id.into(),
                    to: HandoverToInput {
                        agent_id: Some(agent.into()),
                        ..HandoverToInput::default()
                    },
                    timing: HandoverTiming::AfterTurn,
                    cancel_restart: None,
                },
                "Review it.",
            )
            .await
            .unwrap()
    }

    /// The adviser's answer, as their own Chat records it.
    fn answers(&self) {
        let mut core = self.core();
        let asked = core
            .dispatch_advice(0, ADVICE_TIMEOUT_MS, |_| false)
            .unwrap()
            .remove(0);
        let chat = asked.chat_id;
        let message = core
            .save_chat_input(Some(&asked.command_id), &chat, &asked.question)
            .unwrap()
            .id;
        core.record_chat_submission(&chat, &message, "advice", ChatSubmissionIntent::NewTurn)
            .unwrap();
        core.record_chat_observations(
            &chat,
            vec![
                ChatObservation::SessionIdentified {
                    native_session_id: "advice".into(),
                    origin: ChatSessionOrigin::New,
                    harness: None,
                    turns: Vec::new(),
                },
                ChatObservation::TurnStarted {
                    turn_id: "advice".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "advice".into(),
                    turn_id: "advice".into(),
                },
                ChatObservation::AssistantText {
                    message_id: "advice-answer".into(),
                    turn_id: Some("advice".into()),
                    owner: ChatOwner::Main,
                    text: ANSWER.into(),
                    complete: true,
                },
                ChatObservation::TurnEnded {
                    turn_id: "advice".into(),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                },
            ],
        )
        .unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn an_open_chat_announces_a_late_private_reply_without_its_text() {
    let f = Fixture::new().await;
    let security = f.saved_agent("Security", &[]);
    let builder = f.saved_agent("Builder", &[&security]);
    let reviewer = f.saved_agent("Reviewer", &[]);
    let id = f.chat().await;
    f.turn_ends("turn-1").await;
    let first = f
        .chats
        .send_handoff(
            BeginHandoverInput {
                request_id: "take".into(),
                chat_id: id.clone(),
                to: HandoverToInput {
                    agent_id: Some(builder.clone()),
                    ..HandoverToInput::default()
                },
                timing: HandoverTiming::Now,
                cancel_restart: None,
            },
            "Take over.",
        )
        .await
        .unwrap();
    wait_until("the handoff is accepted", || {
        f.core().chat_handover(&first).unwrap().phase == ticketd_core::HandoverPhase::Accepted
    })
    .await;
    f.core()
        .request_advice(NewAdvice {
            request_id: "question".into(),
            lead_chat_id: id.clone(),
            adviser: security,
            question: "Is the retry safe?".into(),
        })
        .unwrap();
    f.turn_ends("turn-2").await;

    let second = f.waits_for_the_turn(&id, &reviewer, "review").await;
    // Opening should not itself wake the lead's feed with a read-position write.
    f.core().mark_chat_seen(&id).unwrap();
    let (opened, seen) = f.open(&id).await;
    let chat = &opened.snapshot.chat;
    assert!(chat.waiting_replies.is_empty());
    assert!(chat.handover.as_ref().unwrap().replies.is_empty());

    let submissions = f.submitted();
    // The lead's current Turn stays quiet while the adviser answers its earlier Turn.
    f.answers();
    let host = f.chats.host_async().await.unwrap();
    AdviceCoordinator::new(host, f.chats.open_workspace.clone(), Arc::new(|| 1))
        .tick()
        .await
        .unwrap();
    let waiting = f.core().chat_waiting_replies(&id).unwrap();
    let [reply] = waiting.as_slice() else {
        panic!("{waiting:?}");
    };
    assert_eq!(reply.standing, ticketd_core::ReplyStanding::Held);
    wait_until("the open Chat announces the held reply", || {
        seen.lock().unwrap().iter().any(|change| {
            change["kind"] == "chat"
                && change["chat"]["handover"]["replies"][0]["standing"]["kind"] == "held"
        })
    })
    .await;
    assert_eq!(f.submitted(), submissions);

    // After a Cancel it is Builder's again.
    f.chats.cancel_handover(&second).await.unwrap();
    let (cancelled, _) = f.open(&id).await;
    let [reply] = cancelled.snapshot.chat.waiting_replies.as_slice() else {
        panic!("{:?}", cancelled.snapshot.chat.waiting_replies);
    };
    assert_eq!(
        reply.standing,
        ReplyStandingView::NextMessage {
            agent_id: builder,
            agent_name: "Builder".into()
        }
    );

    let text = f
        .chats
        .read_waiting_reply(id.clone(), reply.advice_id.clone())
        .await
        .unwrap();
    assert_eq!(text, ANSWER);
    let (read, _) = f.open(&id).await;
    assert!(read.snapshot.chat.waiting_replies.is_empty());
    let told = serde_json::to_string(&*seen.lock().unwrap()).unwrap();
    assert!(!told.contains("ANSWER-MARKER"), "{told}");
}
