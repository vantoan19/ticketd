//! Who is a guest and who was one: a handoff always starts its destination afresh, and
//! an Automation's Chat cannot be handed off by anyone.

use ticketd_chat_host::{EventKind, NativeSessionId, SendMode, SessionStart};
use ticketd_core::{BeginHandover, HandoverPhase, HandoverTiming, HandoverTo, harnesses::CODEX};
use ticketd_test_support::chat::Written;

use super::super::{sent_with, settle, turn};
use super::Handoff;

impl Handoff {
    /// How many messages the source's Harness was given, which numbers its Turns.
    fn submitted(&self) -> usize {
        self.f
            .fake
            .written()
            .iter()
            .filter(|written| matches!(written, Written::Submit(_)))
            .count()
    }

    /// The running program names its session and answers what it was just given.
    async fn answers(&self, session: &str) {
        self.f
            .emit(EventKind::SessionIdentified {
                native_session: NativeSessionId::new(session),
            })
            .await;
        self.f
            .emit(EventKind::TurnEnded {
                turn: turn(&format!("turn-{}", self.submitted())),
                outcome: ticketd_chat_host::TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await;
    }

    /// Asks `agent` into the Chat, on the source's Harness, and returns how the program
    /// they answer in was opened.
    async fn invites(&self, agent: &str, request: &str, text: &str) -> SessionStart {
        self.f
            .core()
            .address_chat_agent(request, &self.f.chat, agent)
            .unwrap();
        let before = self.submitted();
        let opens_before = self.f.fake.opens().len();
        let message = self
            .f
            .host
            .send(&self.f.chat, Some(request), text, SendMode::Auto)
            .await
            .unwrap();
        settle(&self.f.host).await;
        assert_eq!(self.submitted(), before + 1, "{text} was not sent");
        let recipient = self
            .f
            .core()
            .chat_agent_inputs(&self.f.chat)
            .unwrap()
            .into_iter()
            .find(|input| input.message_id == message.id)
            .unwrap_or_else(|| panic!("{text} has no recorded recipient"));
        assert_eq!(recipient.agent_id, agent, "recipient for {text}");
        let mut opens = self.f.fake.opens();
        assert_eq!(
            opens.len(),
            opens_before + 1,
            "opening a session for {text}"
        );
        opens.pop().unwrap().session
    }

    async fn hands_to(&mut self, agent: &str, request: &str, text: &str) -> String {
        agent.clone_into(&mut self.reviewer);
        let id = self.begin(request).await;
        self.continue_with(&id, text).await;
        assert_eq!(self.row(&id).phase, HandoverPhase::Accepted);
        id
    }
}

#[tokio::test(start_paused = true)]
async fn a_handoff_starts_afresh_whoever_answered_here_as_a_guest() {
    let mut h = Handoff::new().await;
    h.as_the_app();
    let builder = h.agent("Builder", CODEX.key.clone());
    let reviewer = h.agent("Second", CODEX.key.clone());
    let keeper = h.agent("Keeper", CODEX.key.clone());
    h.f.send("Build the refund page.").await;
    h.answers("plain-1").await;
    h.hands_to(&builder, "take", "Build it.").await;
    h.answers("builder-1").await;
    assert_eq!(
        h.invites(&keeper, "ask-keeper", "Look at it.").await,
        SessionStart::New
    );
    h.answers("keeper-1").await;
    assert_eq!(
        h.invites(&reviewer, "ask-reviewer", "Check it.").await,
        SessionStart::New
    );
    h.answers("reviewer-1").await;

    let opens_before = h.f.fake.opens().len();
    h.hands_to(&reviewer, "review", "Review it.").await;

    let opens = h.f.fake.opens();
    assert_eq!(opens.len(), opens_before + 1);
    assert_eq!(opens.last().unwrap().session, SessionStart::New);
    h.answers("reviewer-2").await;
    let resumed = |id: &str| {
        let resume = SessionStart::Resume(NativeSessionId::new(id));
        h.f.fake.opens().iter().any(|open| open.session == resume)
    };
    assert!(!resumed("reviewer-1"));

    assert_eq!(
        h.invites(&builder, "ask-builder", "One question.").await,
        SessionStart::New
    );
    let question = h
        .f
        .fake
        .written()
        .into_iter()
        .find_map(|written| match written {
            Written::Submit(submission) if submission.text == "One question." => Some(submission),
            _ => None,
        })
        .unwrap();
    assert!(
        question
            .context
            .iter()
            .any(|section| section.contains("You are Builder."))
    );
    h.answers("builder-2").await;
    assert!(!resumed("builder-1"));

    // The earlier guest session has no durable account binding.
    assert_eq!(
        h.invites(&keeper, "ask-keeper-again", "And you?").await,
        SessionStart::New
    );
    assert!(!resumed("keeper-1"));
}

#[tokio::test(start_paused = true)]
async fn an_automations_chat_is_refused_however_the_handoff_is_asked_for() {
    let h = Handoff::new().await;
    h.f.send("Build the refund page.").await;
    // A run's Chat, as it stays until the person replies in it.
    rusqlite::Connection::open(&h.f.path)
        .unwrap()
        .execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             UPDATE chats SET automation_run_id = 'run' WHERE id = '{}'",
            h.f.chat
        ))
        .unwrap();
    let before = h.f.core().chat(&h.f.chat).unwrap();
    let written = h.f.fake.written();

    // A handoff to an Agent, and a switch of the Harness alone.
    for to in [
        HandoverTo {
            agent_id: Some(h.reviewer.clone()),
            ..HandoverTo::default()
        },
        HandoverTo {
            harness: Some("antigravity".to_owned()),
            ..HandoverTo::default()
        },
    ] {
        let begin = BeginHandover {
            request_id: "handover".to_owned(),
            chat_id: h.f.chat.clone(),
            to,
            timing: HandoverTiming::Now,
            cancel_restart: None,
        };
        let refused =
            h.f.host
                .send_handover(sent_with(begin, "Carry on."))
                .await
                .unwrap_err()
                .to_string();
        settle(&h.f.host).await;
        assert!(refused.contains("belongs to an Automation"), "{refused}");
    }
    assert_eq!(h.f.core().open_chat_handover(&h.f.chat).unwrap(), None);
    assert_eq!(h.f.core().chat(&h.f.chat).unwrap(), before);
    assert!(!h.f.live().await.held);
    assert_eq!(h.f.fake.written(), written);
    assert!(h.f.fake.runtime_is_live());
}
