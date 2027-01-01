//! A private answer that arrives while a Chat changes hands: nothing is written to
//! anybody for it, and it goes once with a later message to whoever may have it.

use std::sync::Arc;

use ticketd_chat_host::{
    AdviceCoordinator, DeliveryEvidence, EventKind, NativeItemId, NativeSessionId, TurnOutcome,
};
use ticketd_core::{
    AdviceState, AgentChanges, BeginHandover, HandoverPhase, HandoverTiming, HandoverTo,
    HandoverWait, NewAdvice, ReplyStanding,
};

use super::to;
use crate::handover::switch::{Three, submissions, words};
use crate::handover::{opener, turn};
use crate::settle::{hold, settle};

const ANSWER: &str = "ANSWER-MARKER: the retry can charge twice";

/// Builder is responsible for a Chat on Codex and may ask Security, who runs elsewhere.
struct Advised {
    h: Three,
    builder: String,
    reviewer: String,
    security: String,
    /// The Harness Security runs on.
    adviser: &'static str,
}

impl Advised {
    async fn new(adviser: &'static str) -> Self {
        let h = Three::new("codex");
        let security = h.agent("Security", adviser, "SECURITY");
        let builder = h.agent("Builder", "codex", "BUILDER");
        let reviewer = h.agent("Reviewer", "antigravity", "REVIEWER");
        for agent in [&builder, &reviewer] {
            h.f.core()
                .update_agent(
                    agent,
                    AgentChanges {
                        advisers: Some(vec![security.clone()]),
                        ..AgentChanges::default()
                    },
                )
                .unwrap();
        }
        h.says("codex", "Build the refund page.").await;
        h.hands("take", to(&builder, None), "codex").await;
        Self {
            h,
            builder,
            reviewer,
            security,
            adviser,
        }
    }

    fn coordinator(&self) -> AdviceCoordinator {
        AdviceCoordinator::new(
            self.h.f.host.clone(),
            opener(&self.h.f.path),
            Arc::new(|| 1_000),
        )
    }

    /// A Turn of Builder's in which Security is asked. Returns the Turn's number.
    async fn asks(&self, id: &str) -> usize {
        self.h.f.send("Fix the retry.").await;
        let number = self.h.takes("codex").await;
        self.ask(id);
        number
    }

    fn ask(&self, id: &str) {
        self.h
            .f
            .core()
            .request_advice(NewAdvice {
                request_id: id.to_owned(),
                lead_chat_id: self.h.f.chat.clone(),
                adviser: self.security.clone(),
                question: "Is the retry safe?".to_owned(),
            })
            .unwrap();
    }

    /// The question reaches Security, who answers it in a Chat of their own.
    async fn answers(&self) {
        let harness = self.adviser;
        self.coordinator().tick().await.unwrap();
        settle(&self.h.f.host).await;
        let sent = submissions(self.h.fake(harness));
        let native = turn(&format!("turn-{}", sent.len()));
        self.h
            .emit(
                harness,
                EventKind::SessionIdentified {
                    native_session: NativeSessionId::new("advice"),
                },
            )
            .await;
        if harness == "claude-code" {
            self.h
                .emit(
                    harness,
                    EventKind::TurnStarted {
                        turn: native.clone(),
                        origin: None,
                    },
                )
                .await;
            self.h
                .emit(
                    harness,
                    EventKind::SubmissionEvidence {
                        submission: sent.last().unwrap().submission.clone(),
                        evidence: DeliveryEvidence::Processing {
                            turn: native.clone(),
                        },
                    },
                )
                .await;
        }
        self.h
            .emit(
                harness,
                EventKind::MessageCompleted {
                    turn: native.clone(),
                    item: NativeItemId::new("advice-answer"),
                    text: ANSWER.to_owned(),
                },
            )
            .await;
        self.h
            .emit(
                harness,
                EventKind::TurnEnded {
                    turn: native,
                    outcome: TurnOutcome::Completed,
                    submissions: Vec::new(),
                },
            )
            .await;
        self.coordinator().tick().await.unwrap();
        settle(&self.h.f.host).await;
    }

    async fn begins(&self, agent: &str, timing: HandoverTiming) -> String {
        let begin = BeginHandover {
            request_id: "review".to_owned(),
            chat_id: self.h.f.chat.clone(),
            to: HandoverTo {
                agent_id: Some(agent.to_owned()),
                ..HandoverTo::default()
            },
            timing,
            cancel_restart: None,
        };
        hold(&self.h.f.host, &self.h.f.path, begin).await.id
    }

    fn waiting(&self) -> Vec<ReplyStanding> {
        self.h
            .f
            .core()
            .chat_waiting_replies(&self.h.f.chat)
            .unwrap()
            .into_iter()
            .map(|reply| reply.standing)
            .collect()
    }
}

/// How many of a program's messages carry the answer.
fn carrying(h: &Three, harness: &str) -> usize {
    submissions(h.fake(harness))
        .iter()
        .filter(|sent| words(sent).contains(ANSWER))
        .count()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Arrives {
    /// While the Turn that asked still runs, which never reads it.
    Asking,
    Waiting,
    Review,
    Starting,
}

#[tokio::test(start_paused = true)]
async fn a_late_reply_reaches_the_next_agent_once_with_their_second_message() {
    for arrives in [
        Arrives::Asking,
        Arrives::Waiting,
        Arrives::Review,
        Arrives::Starting,
    ] {
        let mut a = Advised::new("claude-code").await;
        let number = a.asks("advice").await;
        // Builder did not wait. But for one case, the question's Turn is over by then.
        if arrives != Arrives::Asking {
            a.h.ends("codex", number).await;
        }
        let id = if arrives == Arrives::Asking {
            let id = a.begins(&a.reviewer, HandoverTiming::AfterTurn).await;
            a.answers().await;
            assert!(a.waiting().is_empty(), "still Builder's to read");
            a.h.ends("codex", number).await;
            id
        } else if arrives == Arrives::Waiting {
            a.h.f.send("Carry on with it.").await;
            let number = a.h.takes("codex").await;
            let id = a.begins(&a.reviewer, HandoverTiming::AfterTurn).await;
            a.answers().await;
            assert_eq!(a.h.phase(&id), HandoverPhase::Waiting);
            assert_eq!(a.waiting(), [ReplyStanding::Held]);
            a.h.ends("codex", number).await;
            id
        } else {
            a.begins(&a.reviewer, HandoverTiming::Now).await
        };
        let builders = submissions(&a.h.codex).len();
        if arrives == Arrives::Starting {
            let release = a.h.antigravity.hold_next_open();
            a.h.go_on(&id, "go").await;
            a.h.antigravity.wait_for_open_attempts(1).await;
            a.answers().await;
            assert_eq!(a.h.phase(&id), HandoverPhase::Starting);
            assert!(submissions(&a.h.antigravity).is_empty());
            assert_eq!(a.waiting(), [ReplyStanding::Held]);
            release.send(()).unwrap();
            settle(&a.h.f.host).await;
        } else {
            if arrives == Arrives::Review {
                a.answers().await;
            }
            assert_eq!(a.waiting(), [ReplyStanding::Held], "{arrives:?}");
            assert!(submissions(&a.h.antigravity).is_empty(), "{arrives:?}");
            a.h.go_on(&id, "go").await;
        }
        assert_eq!(submissions(&a.h.codex).len(), builders, "{arrives:?}");
        a.h.works("antigravity", "Done.").await;
        assert_eq!(a.h.phase(&id), HandoverPhase::Accepted, "{arrives:?}");
        assert_eq!(carrying(&a.h, "antigravity"), 0, "not with the opening");

        // Neither a restart nor resuming the Queue wakes Builder or sends anything.
        a.h.restart();
        a.coordinator().resume(&a.h.f.chat).await.unwrap();
        settle(&a.h.f.host).await;
        assert_eq!(submissions(&a.h.antigravity).len(), 1, "{arrives:?}");

        a.h.says("antigravity", "Two.").await;
        assert_eq!(carrying(&a.h, "antigravity"), 1, "{arrives:?}");
        a.h.restart();
        a.h.says("antigravity", "Three.").await;
        assert_eq!(carrying(&a.h, "antigravity"), 1, "{arrives:?}");
        assert_eq!(submissions(&a.h.codex).len(), builders, "{arrives:?}");
        assert!(a.waiting().is_empty(), "{arrives:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_late_reply_follows_the_same_agent_to_another_harness() {
    let a = Advised::new("codex").await;
    let number = a.asks("advice").await;
    a.h.ends("codex", number).await;
    a.h.hands("move", to(&a.builder, Some("claude-code")), "claude-code")
        .await;

    a.answers().await;
    assert_eq!(carrying(&a.h, "claude-code"), 0);
    a.h.says("claude-code", "Two.").await;
    a.h.says("claude-code", "Three.").await;

    let sent = submissions(&a.h.claude);
    let with_it: Vec<&str> = sent
        .iter()
        .filter(|sent| words(sent).contains(ANSWER))
        .map(|sent| sent.text.as_str())
        .collect();
    assert_eq!(with_it, ["Two."]);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_after_a_stop_gives_a_saved_reply_back_to_who_asked() {
    let a = Advised::new("claude-code").await;
    let number = a.asks("answered").await;
    a.h.ends("codex", number).await;
    a.h.f.send("Carry on with it.").await;
    let number = a.h.takes("codex").await;
    let id = a.begins(&a.reviewer, HandoverTiming::AfterTurn).await;
    a.answers().await;
    a.ask("unanswered");

    a.h.f.host.stop(&a.h.f.chat).await.unwrap();
    settle(&a.h.f.host).await;
    a.h.emit(
        "codex",
        EventKind::TurnEnded {
            turn: turn(&format!("turn-{number}")),
            outcome: TurnOutcome::Interrupted,
            submissions: Vec::new(),
        },
    )
    .await;

    // The Stop keeps the message; giving the handoff up is the person's own step.
    assert_eq!(a.h.phase(&id), HandoverPhase::Review);
    assert_eq!(
        a.h.f.core().chat_handover(&id).unwrap().waits,
        Some(HandoverWait::Stopped)
    );
    a.h.f.host.cancel_handover(&id).await.unwrap();
    settle(&a.h.f.host).await;
    let core = a.h.f.core();
    assert_eq!(
        core.advice("unanswered").unwrap().state,
        AdviceState::Cancelled
    );
    assert!(matches!(
        a.waiting().as_slice(),
        [ReplyStanding::NextMessage { agent_id, .. }] if *agent_id == a.builder
    ));
    let before = carrying(&a.h, "codex");
    a.h.says("codex", "Two.").await;
    a.h.says("codex", "Three.").await;
    assert_eq!((before, carrying(&a.h, "codex")), (0, 1));
    assert!(submissions(&a.h.antigravity).is_empty());
}
