//! Handing over a Discussion's Chat while the host runs it.

use ticketd_core::{
    AgentRequestState, BeginHandover, HandoverPhase, HandoverTiming, HandoverTo, HandoverWait,
};

use super::*;
use crate::settle::{hold, write_message};

impl Fixture {
    /// The handover of the Chat the question was asked in, begun by stopping the
    /// answer under way and waited for until it can be reviewed.
    async fn stops_and_reviews(&self, to: HandoverTo) -> String {
        let begin = BeginHandover {
            cancel_restart: None,
            request_id: "handover".into(),
            chat_id: self.chat.clone(),
            to,
            timing: HandoverTiming::Stop,
        };
        let id = hold(&self.host, &self.path, begin).await.id;
        end(&self.lead, "turn-1", TurnOutcome::Interrupted).await;
        tokio::time::timeout(Duration::from_secs(30), async {
            while self.phase(&id) != HandoverPhase::Review {
                settle().await;
            }
        })
        .await
        .unwrap();
        id
    }

    /// Continue, and the adviser's program takes the message.
    async fn goes_on(&self, id: &str) {
        write_message(&self.path, id, "Carry on.");
        self.host.start_handover(id).await.unwrap();
        tokio::time::timeout(
            Duration::from_secs(30),
            self.adviser.wait_for_submissions(1),
        )
        .await
        .unwrap();
        begin(&self.adviser, "turn-1").await;
    }

    fn phase(&self, id: &str) -> HandoverPhase {
        self.core().chat_handover(id).unwrap().phase
    }

    fn published(&self) -> Vec<String> {
        self.core().publish_agent_answers().unwrap();
        self.replies()
    }

    fn request_state(&self) -> AgentRequestState {
        self.core()
            .agent_requests(self.discussion.as_ref().unwrap())
            .unwrap()[0]
            .state
    }
}

#[tokio::test(start_paused = true)]
async fn the_same_agent_answers_the_discussion_once_from_another_harness() {
    let mut f = Fixture::new();
    f.invite_lead("q1", "turn-1").await;

    let id = f
        .stops_and_reviews(HandoverTo {
            agent_id: Some(f.reviewer.clone()),
            harness: Some("codex".into()),
            ..HandoverTo::default()
        })
        .await;
    // The handoff's own Stop withdraws nothing it is going to carry on with.
    assert_ne!(f.request_state(), AgentRequestState::Stopped);
    f.goes_on(&id).await;
    say(&f.adviser, "turn-1", "Only once.").await;
    end(&f.adviser, "turn-1", TurnOutcome::Completed).await;

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    assert_eq!(f.published(), ["Only once."]);
    let given = submits(&f.adviser).pop().unwrap().context.concat();
    assert!(given.contains("retry automatically"), "{given}");
    f.host.quit().await;
    assert_eq!(f.published(), ["Only once."]);
}

#[tokio::test(start_paused = true)]
async fn another_agent_never_answers_in_the_place_of_the_one_who_was_asked() {
    let mut f = Fixture::new();
    f.invite_lead("q1", "turn-1").await;

    let id = f
        .stops_and_reviews(HandoverTo {
            agent_id: Some(f.payments.clone()),
            ..HandoverTo::default()
        })
        .await;
    f.goes_on(&id).await;
    say(&f.adviser, "turn-1", "The ledger is fine.").await;
    end(&f.adviser, "turn-1", TurnOutcome::Completed).await;

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    assert_eq!(f.request_state(), AgentRequestState::Stopped);
    assert_eq!(f.published(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_separate_stop_still_ends_the_question() {
    let mut f = Fixture::new();
    f.invite_lead("q1", "turn-1").await;
    f.stops_and_reviews(HandoverTo {
        agent_id: Some(f.payments.clone()),
        ..HandoverTo::default()
    })
    .await;
    assert_ne!(f.request_state(), AgentRequestState::Stopped);

    f.host.stop(&f.chat).await.unwrap();
    settle().await;

    assert_eq!(f.request_state(), AgentRequestState::Stopped);
}

impl Fixture {
    /// Reviewer asks Payments, who is answering, and may ask Security too. Returns
    /// Security's ID and the adviser's Chat.
    async fn asks_with_a_second_adviser(&mut self) -> (String, String) {
        let mut core = self.core();
        let security = agent(
            &mut core,
            "Security",
            AgentHarness::Codex,
            "Look for leaks.",
        );
        core.update_agent(
            &self.reviewer,
            AgentChanges {
                advisers: Some(vec![self.payments.clone(), security.clone()]),
                ..AgentChanges::default()
            },
        )
        .unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
            .try_into()
            .unwrap();
        self.now.store(now, Ordering::SeqCst);
        self.ask_lead().await;
        self.request("a1").unwrap();
        self.dispatch("turn-1").await;
        (security, core.advice("a1").unwrap().chat_id.unwrap())
    }

    async fn hands_over(&self, chat: &str, agent: &str, timing: HandoverTiming) -> String {
        let begin = BeginHandover {
            cancel_restart: None,
            request_id: format!("handover-{chat}"),
            chat_id: chat.to_owned(),
            to: HandoverTo {
                agent_id: Some(agent.to_owned()),
                ..HandoverTo::default()
            },
            timing,
        };
        hold(&self.host, &self.path, begin).await.id
    }

    async fn reviewable(&self, id: &str) {
        tokio::time::timeout(Duration::from_secs(30), async {
            while self.phase(id) != HandoverPhase::Review {
                settle().await;
            }
        })
        .await
        .unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn the_agent_who_takes_over_the_advice_answers_the_one_who_asked() {
    let mut f = Fixture::new();
    let (security, exchange) = f.asks_with_a_second_adviser().await;

    let id = f
        .hands_over(&exchange, &security, HandoverTiming::Stop)
        .await;
    end(&f.adviser, "turn-1", TurnOutcome::Interrupted).await;
    f.reviewable(&id).await;
    f.tick().await;
    assert_eq!(f.state("a1"), AdviceState::Asking);

    write_message(&f.path, &id, "Carry on.");
    f.host.start_handover(&id).await.unwrap();
    let arrived = f.adviser.wait_for_submissions(2);
    if tokio::time::timeout(Duration::from_secs(30), arrived)
        .await
        .is_err()
    {
        panic!(
            "nothing reached the new adviser: {:?} {:?}",
            f.core().chat_handover(&id),
            f.adviser.written()
        );
    }
    begin(&f.adviser, "turn-2").await;
    say(&f.adviser, "turn-2", "Use a key.").await;
    end(&f.adviser, "turn-2", TurnOutcome::Completed).await;
    f.tick().await;

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    let advice = f.core().advice("a1").unwrap();
    assert_eq!(advice.state, AdviceState::Answered);
    assert_eq!(advice.answer.as_deref(), Some("Use a key."));
    assert_eq!(advice.adviser_name, "Security");
    let given = submits(&f.adviser).pop().unwrap().context.concat();
    assert!(given.contains("Look for leaks."), "{given}");
    assert!(!given.contains("ticketd advice ask"), "{given}");
}

/// Both Chats change hands: stopping the asking one for its own handover withdraws
/// what it asked.
#[tokio::test(start_paused = true)]
async fn an_advisers_chat_cannot_go_on_once_the_asking_chat_was_stopped_to_hand_over() {
    let mut f = Fixture::new();
    let (security, exchange) = f.asks_with_a_second_adviser().await;
    let id = f
        .hands_over(&exchange, &security, HandoverTiming::AfterTurn)
        .await;

    // The lead's Chat is a plain one for this, so that it may be handed over.
    rusqlite::Connection::open(&f.path)
        .unwrap()
        .execute_batch("DELETE FROM agent_home_chats")
        .unwrap();
    f.hands_over(&f.chat, &security, HandoverTiming::Stop).await;
    end(&f.adviser, "turn-1", TurnOutcome::Interrupted).await;
    f.reviewable(&id).await;

    assert_eq!(f.state("a1"), AdviceState::Cancelled);
    write_message(&f.path, &id, "Carry on.");
    f.host.start_handover(&id).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        while f.core().chat_handover(&id).unwrap().waits != Some(HandoverWait::Gone) {
            settle().await;
        }
    })
    .await
    .unwrap();
    let refused = f.core().chat_handover(&id).unwrap().refusal.unwrap();
    assert!(refused.contains("withdrawn"), "{refused}");
    assert_eq!(f.phase(&id), HandoverPhase::Review);
}

impl Fixture {
    /// ticketd starts again over the same Workspace and the same two programs.
    async fn restart(&mut self) {
        assert!(self.host.quit().await.is_empty());
        let session = WorkspaceSession::for_file(&self.path).unwrap();
        let opener: WorkspaceOpener = Arc::new(move || session.workspace());
        self.host = chat_host_with_memory(
            opener.clone(),
            vec![Arc::new(self.lead.clone()), Arc::new(self.adviser.clone())],
        )
        .unwrap();
        let base: AddressSource = Arc::new(|core, chat, message| {
            core.address_chat_input(chat, message)
                .map_err(|error| error.to_string())
        });
        self.host.set_addressing(with_advice(base));
        let now = self.now.clone();
        self.advice = AdviceCoordinator::new(
            self.host.clone(),
            opener,
            Arc::new(move || now.load(Ordering::SeqCst)),
        );
    }

    /// How many attempts a question has had, and when the last one runs out.
    fn attempts(&self, id: &str) -> (i64, i64) {
        rusqlite::Connection::open(&self.path)
            .unwrap()
            .query_row(
                "SELECT COUNT(*), MAX(deadline_ms) FROM advice_attempts WHERE request_id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    }
}

/// A question given to an adviser stays one question when their Chat changes hands and
/// ticketd restarts: the same deadline, no second Chat, and one answer for whoever asked.
#[tokio::test(start_paused = true)]
async fn an_open_question_keeps_its_limits_through_a_handoff_and_a_restart() {
    let mut f = Fixture::new();
    let (security, exchange) = f.asks_with_a_second_adviser().await;
    let given = f.attempts("a1");
    let id = f
        .hands_over(&exchange, &security, HandoverTiming::Stop)
        .await;
    end(&f.adviser, "turn-1", TurnOutcome::Interrupted).await;
    f.reviewable(&id).await;

    f.restart().await;
    f.tick().await;
    assert_eq!(f.state("a1"), AdviceState::Asking);

    write_message(&f.path, &id, "Carry on.");
    f.host.start_handover(&id).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), f.adviser.wait_for_submissions(2))
        .await
        .unwrap();
    begin(&f.adviser, "turn-2").await;
    say(&f.adviser, "turn-2", "Use a key.").await;
    end(&f.adviser, "turn-2", TurnOutcome::Completed).await;
    f.tick().await;

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    assert_eq!(f.attempts("a1"), given);
    let advice = f.core().advice("a1").unwrap();
    assert_eq!(advice.state, AdviceState::Answered);
    assert_eq!(advice.answer.as_deref(), Some("Use a key."));
    assert_eq!(advice.lead_chat_id, f.chat);
    assert_eq!(advice.chat_id.as_deref(), Some(exchange.as_str()));
    f.restart().await;
    f.tick().await;
    assert_eq!(f.core().advice("a1").unwrap(), advice);
    assert_eq!(submits(&f.adviser).len(), 2);
}
