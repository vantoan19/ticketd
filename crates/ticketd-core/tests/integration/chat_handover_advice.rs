#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Handing over an adviser's Chat: the answer still goes to the Agent who asked, from
//! somebody they may ask, and what was approved reaches nobody else.

use ticketd_core::{
    Addressing, AdviceState, AgentChanges, AgentHarness, BeginHandover, ChatDispatch,
    ChatObservation, ChatOwner, ChatSubmissionIntent, ChatTurnState, HandoverTiming, HandoverTo,
    NewAdvice,
};

use crate::chat_handover_continue::{Fixture, ended, fixture, identified, started};

const QUESTION: &str = "Can a retry charge twice?";
const DEADLINE: i64 = i64::MAX / 2;

struct Asked {
    f: Fixture,
    lead_chat: String,
}

/// Reviewer, in the Chat `lead_chat`, asked Security, who is answering in Turn
/// `asked` of the Chat the fixture now names.
fn asked() -> Asked {
    let mut f = fixture();
    f.workspace
        .update_agent(
            &f.reviewer,
            AgentChanges {
                advisers: Some(vec![f.security.clone()]),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    let lead_chat = f.chat.clone();
    let reviewer = f.reviewer.clone();
    f.workspace
        .set_chat_participant(&lead_chat, Some(&reviewer))
        .unwrap();
    let message = f
        .workspace
        .save_chat_input(Some("work"), &lead_chat, "Check retries.")
        .unwrap()
        .id;
    f.workspace
        .record_chat_submission(
            &lead_chat,
            &message,
            "leading",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    f.observe(vec![identified("lead"), started("lead-turn")]);
    f.workspace
        .request_advice(NewAdvice {
            request_id: "advice".into(),
            lead_chat_id: lead_chat.clone(),
            adviser: f.security.clone(),
            question: QUESTION.into(),
        })
        .unwrap();
    let attempt = f
        .workspace
        .dispatch_advice(0, DEADLINE, |_| false)
        .unwrap()
        .remove(0);
    f.chat = attempt.chat_id;
    let chat = f.chat.clone();
    let message = f
        .workspace
        .save_chat_input(Some(&attempt.command_id), &chat, &attempt.question)
        .unwrap()
        .id;
    let Some(Addressing::Addressed(input)) =
        f.workspace.address_advice_input(&chat, &message).unwrap()
    else {
        panic!("the question is addressed to the adviser");
    };
    f.workspace
        .set_chat_participant(&chat, input.participant.as_deref())
        .unwrap();
    f.workspace
        .record_chat_submission(&chat, &message, "asking", ChatSubmissionIntent::NewTurn)
        .unwrap();
    f.observe(vec![
        identified("first"),
        started("asked"),
        ChatObservation::SubmissionProcessing {
            attempt_id: "asking".into(),
            turn_id: "asked".into(),
        },
    ]);
    Asked { f, lead_chat }
}

fn stopped(turn: &str) -> ChatObservation {
    ChatObservation::TurnEnded {
        turn_id: turn.into(),
        state: ChatTurnState::Interrupted,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: Some("stopped_by_person".into()),
    }
}

impl Asked {
    /// Somebody new, and whether Reviewer may ask them.
    fn agent(&mut self, name: &str, harness: AgentHarness, askable: bool) -> String {
        let id = self
            .f
            .workspace
            .create_agent(AgentChanges {
                name: Some(name.into()),
                runs_with: Some(ticketd_core::RunsWith {
                    harness,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id;
        if askable {
            self.f
                .workspace
                .update_agent(
                    &self.f.reviewer,
                    AgentChanges {
                        advisers: Some(vec![self.f.security.clone(), id.clone()]),
                        ..AgentChanges::default()
                    },
                )
                .unwrap();
        }
        id
    }

    fn begin(&mut self, agent: &str, timing: HandoverTiming) -> Result<String, String> {
        self.f
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id: uuid::Uuid::new_v4().to_string(),
                chat_id: self.f.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(agent.to_owned()),
                    ..HandoverTo::default()
                },
                timing,
            })
            .map(|handover| handover.id)
            .map_err(|error| error.to_string())
    }

    /// Continue, and the destination takes the message in Turn `taken`. Returns what
    /// ticketd adds to that message.
    fn continued(&mut self, handover: &str) -> String {
        self.f.released(handover);
        let request = self.f.request(handover, "continue", "Go on.");
        let claimed = self.f.workspace.claim_chat_handover(&request).unwrap();
        let (chat, message) = (self.f.chat.clone(), claimed.message_id.unwrap());
        let Some(Addressing::Addressed(opening)) = self
            .f
            .workspace
            .address_advice_input(&chat, &message)
            .unwrap()
        else {
            panic!("the reviewed message is addressed");
        };
        self.f
            .workspace
            .record_chat_dispatch(
                &chat,
                &message,
                "opening",
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        self.f.observe(vec![
            identified("second"),
            started("taken"),
            ChatObservation::SubmissionProcessing {
                attempt_id: "opening".into(),
                turn_id: "taken".into(),
            },
        ]);
        opening
            .sections
            .iter()
            .map(|section| section.body.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn answers(&mut self, turn: &str, text: &str) {
        self.f.observe(vec![
            ChatObservation::AssistantText {
                message_id: format!("words-{turn}"),
                turn_id: Some(turn.into()),
                owner: ChatOwner::Main,
                text: text.into(),
                complete: true,
            },
            ended(turn),
        ]);
    }

    fn settled(&mut self, now: i64) -> ticketd_core::Advice {
        self.f.workspace.settle_advice(now).unwrap();
        self.f.workspace.advice("advice").unwrap()
    }

    /// Who the adviser's Chat says a later message is for, as the adviser's Chat:
    /// `None` is an ordinary message.
    fn later(&mut self) -> Option<String> {
        let chat = self.f.chat.clone();
        let message = self
            .f
            .workspace
            .save_chat_input(Some("later"), &chat, "And offline?")
            .unwrap()
            .id;
        match self
            .f
            .workspace
            .address_advice_input(&chat, &message)
            .unwrap()
        {
            Some(Addressing::Addressed(input)) => input.participant,
            None => None,
            Some(other) => panic!("a later message is not held: {other:?}"),
        }
    }
}

#[test]
fn only_somebody_the_asking_agent_may_ask_can_take_an_open_question() {
    let mut asked = asked();
    // An adviser works here, so the Harness is never switched without naming them.
    let alone = HandoverTo {
        harness: Some("codex".into()),
        ..HandoverTo::default()
    };
    let blocker = asked
        .f
        .workspace
        .chat_handover_blocker(&asked.f.chat, &alone)
        .unwrap();
    assert_eq!(
        blocker.map(|blocker| blocker.code),
        Some(ticketd_core::HandoverBlockerCode::OtherHarness)
    );
    let stranger = asked.agent("Stranger", AgentHarness::ClaudeCode, false);
    let person_driven = asked.agent("Typed", "antigravity".parse().unwrap(), true);

    let refused = asked
        .begin(&stranger, HandoverTiming::AfterTurn)
        .unwrap_err();
    assert!(refused.contains("may not ask Stranger"), "{refused}");
    let refused = asked
        .begin(&person_driven, HandoverTiming::AfterTurn)
        .unwrap_err();
    assert!(
        refused.contains("only takes messages you send"),
        "{refused}"
    );
}

#[test]
fn whoever_takes_over_answers_the_agent_who_asked() {
    let mut asked = asked();
    let payments = asked.agent("Payments", AgentHarness::Codex, true);
    let id = asked.begin(&payments, HandoverTiming::Stop).unwrap();
    asked.f.observe(vec![stopped("asked")]);
    // The handoff's own Stop says nothing yet.
    assert_eq!(asked.settled(1).state, AdviceState::Asking);

    let opening = asked.continued(&id);
    assert!(opening.contains(QUESTION), "{opening}");
    asked.answers("taken", "Yes, without a key.");

    let advice = asked.settled(2);
    assert_eq!(advice.state, AdviceState::Answered);
    assert_eq!(advice.answer.as_deref(), Some("Yes, without a key."));
    assert_eq!(advice.adviser_name, "Payments");
    assert_eq!(advice.lead_chat_id, asked.lead_chat);
    assert_eq!(asked.later(), Some(payments));
}

#[test]
fn cancel_fails_the_question_the_handoffs_own_stop_ended() {
    let mut asked = asked();
    let payments = asked.agent("Payments", AgentHarness::Codex, true);
    let id = asked.begin(&payments, HandoverTiming::Stop).unwrap();
    asked.f.observe(vec![stopped("asked")]);

    asked.f.workspace.cancel_chat_handover(&id).unwrap();

    assert_eq!(
        asked.f.workspace.advice("advice").unwrap().state,
        AdviceState::Failed
    );
}

#[test]
fn a_question_that_timed_out_during_the_review_stops_continue() {
    let mut asked = asked();
    let payments = asked.agent("Payments", AgentHarness::Codex, true);
    let id = asked.begin(&payments, HandoverTiming::Stop).unwrap();
    asked.f.observe(vec![stopped("asked")]);
    asked.f.released(&id);
    let request = asked.f.request(&id, "continue", "Go on.");
    assert_eq!(asked.settled(DEADLINE + 1).state, AdviceState::TimedOut);

    let review = asked.f.workspace.chat_handover_review(&id).unwrap();
    let blocker = review.blocker.unwrap().message;
    assert_eq!(
        blocker,
        "Reviewer's question timed out. The asking Chat can ask again."
    );
    assert!(
        review.notes.iter().all(|note| !note.contains("timed out")),
        "{:?}",
        review.notes
    );

    let refused = asked
        .f
        .workspace
        .claim_chat_handover(&request)
        .unwrap_err()
        .to_string();

    assert!(refused.contains("timed out"), "{refused}");
    assert_eq!(
        asked.f.workspace.chat_handover(&id).unwrap().draft,
        "Go on."
    );
}

#[test]
fn an_answered_chat_handed_to_a_stranger_says_nothing_of_the_question() {
    let mut asked = asked();
    let stranger = asked.agent("Stranger", AgentHarness::ClaudeCode, false);
    asked.answers("asked", "It can.");
    assert_eq!(asked.settled(1).state, AdviceState::Answered);
    let id = asked.begin(&stranger, HandoverTiming::Now).unwrap();

    let opening = asked.continued(&id);
    assert!(!opening.contains(QUESTION), "{opening}");
    asked.answers("taken", "Hello.");

    assert_eq!(asked.settled(2).answer.as_deref(), Some("It can."));
    assert_eq!(asked.later(), None);
}

#[test]
fn a_waiting_advice_handoff_cannot_be_claimed_past_its_deadline() {
    use ticketd_core::{Error, HandoverWait, SendHandover};

    let mut asked = asked();
    let to = asked.agent("Another adviser", AgentHarness::ClaudeCode, true);
    let f = &mut asked.f;
    let id = f
        .workspace
        .send_chat_handover(&SendHandover {
            begin: BeginHandover {
                cancel_restart: None,
                request_id: "sent".into(),
                chat_id: f.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(to),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::AfterTurn,
            },
            text: "Continue the retry investigation".into(),
            files: Vec::new(),
            links: Vec::new(),
            left_out: Vec::new(),
            edits: Vec::new(),
            account: None,
            desktop_access: Default::default(),
        })
        .unwrap()
        .id;
    f.observe(vec![ended("asked")]);
    f.workspace.record_chat_release(&id).unwrap();
    // The deadline passed before the coordinator recorded the timeout.
    f.database()
        .execute(
            "UPDATE advice_attempts SET deadline_ms = 1 WHERE chat_id = ?1",
            [&f.chat],
        )
        .unwrap();

    let mut request = f.workspace.chat_handover_to_claim(&id).unwrap().unwrap();
    request.request_id = "claim".into();
    assert!(matches!(
        f.workspace.claim_chat_handover(&request),
        Err(Error::HandoverWaits { why: HandoverWait::Gone, message }) if message.contains("timed out")
    ));
    assert_eq!(
        f.workspace.advice("advice").unwrap().state,
        AdviceState::Asking
    );
    assert_eq!(f.workspace.chat_handover(&id).unwrap().draft, request.text);
}

#[test]
fn an_advice_follow_up_keeps_memory_left_out_of_the_handoff_private() {
    use ticketd_core::{MemoryScope, NewAgentMemory, SendHandover};

    let mut asked = asked();
    let next = asked.agent("Another adviser", AgentHarness::ClaudeCode, true);
    let f = &mut asked.f;
    let saved = f
        .workspace
        .save_agent_memory(
            &next,
            NewAgentMemory {
                text: "ADVICE-MARKER about whether a retry can charge twice".into(),
                scope: MemoryScope::AllProjects,
                source: None,
            },
        )
        .unwrap();
    let id = f
        .workspace
        .send_chat_handover(&SendHandover {
            begin: BeginHandover {
                cancel_restart: None,
                request_id: "sent".into(),
                chat_id: f.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(next.clone()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::AfterTurn,
            },
            text: QUESTION.into(),
            files: Vec::new(),
            links: Vec::new(),
            left_out: vec![format!("memory:{}", saved.id)],
            edits: Vec::new(),
            account: None,
            desktop_access: Default::default(),
        })
        .unwrap()
        .id;
    f.observe(vec![ended("asked")]);
    f.workspace.record_chat_release(&id).unwrap();
    let mut request = f.workspace.chat_handover_to_claim(&id).unwrap().unwrap();
    request.request_id = "claim".into();
    let message = f
        .workspace
        .claim_chat_handover(&request)
        .unwrap()
        .message_id
        .unwrap();
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![crate::chat_handover_continue::acknowledged("opening")]);

    let later = f
        .workspace
        .save_chat_input(Some("later"), &f.chat, QUESTION)
        .unwrap();
    let Some(Addressing::Addressed(input)) = f
        .workspace
        .address_advice_input(&f.chat, &later.id)
        .unwrap()
    else {
        panic!("follow-up goes to the new adviser");
    };
    assert_eq!(input.participant, Some(next));
    assert!(
        input
            .sections
            .iter()
            .all(|section| !section.body.contains("ADVICE-MARKER"))
    );
}
