#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! A private reply that arrives around a handover: who gets it, what the person is told,
//! and where its words may never turn up.

use rusqlite::params;
use ticketd_core::connector_calls::{
    ChangeEnd, ChangeOwner, DEVELOPMENT_CONNECTOR, NewChange, ReviewedConnectorTool,
};
use ticketd_core::{
    ADVICE_TIMEOUT_MS, Addressing, AgentChanges, BeginHandover, ChatDispatch, ChatObservation,
    ChatOwner, ChatSubmissionIntent, ChatTurnState, ContextSection, Error, HandoverTiming,
    HandoverTo, NewAdvice, ReplyStanding, WaitingReply, Workspace,
};

use crate::chat_handover_continue::{Fixture, acknowledged, ended, fixture, identified, started};

const MARKER: &str = "PRIVATE-MARKER-7731";

/// A Chat that Builder is responsible for, and Security whom Builder may ask.
struct Chat {
    f: Fixture,
    builder: String,
    step: u32,
}

/// A Turn that is running, waiting to be ended.
struct Running {
    turn: String,
}

fn chat() -> Chat {
    let mut f = fixture();
    let builder = f
        .workspace
        .create_agent(AgentChanges {
            name: Some("Builder".into()),
            runs_with: f.workspace.agent(&f.reviewer).unwrap().runs_with.into(),
            advisers: Some(vec![f.security.clone()]),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let mut chat = Chat {
        f,
        builder: builder.clone(),
        step: 0,
    };
    chat.hand_over(&builder);
    chat
}

impl Chat {
    fn next(&mut self, what: &str) -> String {
        self.step += 1;
        format!("{what}-r{}", self.step)
    }

    fn reviewer_may_ask_security(&mut self) {
        let (reviewer, security) = (self.f.reviewer.clone(), self.f.security.clone());
        self.f
            .workspace
            .update_agent(
                &reviewer,
                AgentChanges {
                    advisers: Some(vec![security]),
                    ..AgentChanges::default()
                },
            )
            .unwrap();
    }

    fn begin_to(&mut self, agent: &str) -> String {
        let id = self.propose(agent);
        self.f.released(&id);
        id
    }

    /// Begun, with the outgoing side not released yet.
    fn propose(&mut self, agent: &str) -> String {
        let request_id = self.next("handover");
        self.f
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id,
                chat_id: self.f.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(agent.to_owned()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::Now,
            })
            .unwrap()
            .id
    }

    /// Builder asks Security, and the answer arrives while Builder is still working. The
    /// handoff to `agent` waits for that Turn.
    fn answered_while_asking(&mut self, agent: &str) -> (Running, String, String) {
        let (running, _) = self.start(None, "Fix the retry");
        let advice = self.ask();
        let request_id = self.next("handover");
        let handover = self
            .f
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id,
                chat_id: self.f.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(agent.to_owned()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::AfterTurn,
            })
            .unwrap()
            .id;
        self.security_answers(&advice, MARKER);
        (running, advice, handover)
    }

    fn read_as_asker(&mut self, chat: &str, advice: &str) {
        self.f.workspace.read_advice_as_asker(chat, advice).unwrap();
    }

    /// Continues a pending handover and lets the new Agent finish its first Turn.
    fn accept(&mut self, handover: &str) -> Vec<ContextSection> {
        let (request_id, attempt, turn) = (
            self.next("continue"),
            self.next("opening"),
            self.next("turn"),
        );
        let request = self.f.request(handover, &request_id, "Take it from here.");
        let claimed = self.f.workspace.claim_chat_handover(&request).unwrap();
        let message = claimed.message_id.unwrap();
        let chat = self.f.chat.clone();
        let sections = self.sections(&message);
        self.f
            .workspace
            .record_chat_dispatch(
                &chat,
                &message,
                &attempt,
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        self.f.observe(vec![
            identified(&format!("session-{turn}")),
            started(&turn),
            acknowledged(&attempt),
            ended(&turn),
        ]);
        sections
    }

    fn hand_over(&mut self, agent: &str) -> Vec<ContextSection> {
        let id = self.begin_to(agent);
        self.accept(&id)
    }

    fn sections(&mut self, message: &str) -> Vec<ContextSection> {
        let chat = self.f.chat.clone();
        let base = self.f.workspace.address_chat_input(&chat, message).unwrap();
        match self
            .f
            .workspace
            .extend_lead_addressing(&chat, base)
            .unwrap()
        {
            Addressing::Addressed(input) => input.sections,
            Addressing::Ordinary => Vec::new(),
            Addressing::Held { reason } => panic!("held: {reason}"),
        }
    }

    /// Sends a message, delivered with what ticketd adds to it, and leaves its Turn
    /// running. `to` is a guest; without it the words are for whoever is responsible.
    fn start(&mut self, to: Option<&str>, text: &str) -> (Running, Vec<ContextSection>) {
        let (request, attempt, turn) = (
            self.next("request"),
            self.next("attempt"),
            self.next("turn"),
        );
        let chat = self.f.chat.clone();
        self.f
            .workspace
            .prepare_chat_input(&request, &chat, to, &[])
            .unwrap();
        let message = self
            .f
            .workspace
            .save_chat_input(Some(&request), &chat, text)
            .unwrap()
            .id;
        let base = self
            .f
            .workspace
            .address_chat_input(&chat, &message)
            .unwrap();
        let addressing = self
            .f
            .workspace
            .extend_lead_addressing(&chat, base)
            .unwrap();
        let input = match addressing {
            Addressing::Addressed(input) => Some(input),
            Addressing::Ordinary => None,
            Addressing::Held { reason } => panic!("held: {reason}"),
        };
        self.f
            .workspace
            .set_chat_participant(
                &chat,
                input
                    .as_ref()
                    .and_then(|input| input.participant.as_deref()),
            )
            .unwrap();
        self.f
            .workspace
            .record_chat_submission(&chat, &message, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        if let Some(input) = &input {
            self.f
                .workspace
                .record_chat_context_receipt(&chat, &attempt, None, input)
                .unwrap();
        }
        self.f.observe(vec![
            identified(&format!("session-{turn}")),
            started(&turn),
            ChatObservation::SubmissionProcessing {
                attempt_id: attempt,
                turn_id: turn.clone(),
            },
        ]);
        (
            Running { turn },
            input.map(|input| input.sections).unwrap_or_default(),
        )
    }

    fn end(&mut self, running: Running) {
        self.f.observe(vec![
            ChatObservation::AssistantText {
                message_id: format!("answer-{}", running.turn),
                turn_id: Some(running.turn.clone()),
                owner: ChatOwner::Main,
                text: "Done.".into(),
                complete: true,
            },
            ended(&running.turn),
        ]);
    }

    /// A whole exchange; returns what ticketd added to the message.
    fn send(&mut self, to: Option<&str>, text: &str) -> String {
        let (running, sections) = self.start(to, text);
        self.end(running);
        sections
            .iter()
            .map(|section| section.body.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn ask(&mut self) -> String {
        let id = self.next("advice");
        self.f
            .workspace
            .request_advice(NewAdvice {
                request_id: id.clone(),
                lead_chat_id: self.f.chat.clone(),
                adviser: self.f.security.clone(),
                question: "Is the retry safe?".into(),
            })
            .unwrap();
        id
    }

    /// Builder asks Security and finishes without waiting.
    fn builder_asks(&mut self) -> String {
        let (running, _) = self.start(None, "Fix the retry");
        let id = self.ask();
        self.end(running);
        id
    }

    fn security_answers(&mut self, advice: &str, text: &str) {
        let dispatched = self
            .f
            .workspace
            .dispatch_advice(0, ADVICE_TIMEOUT_MS, |_| false)
            .unwrap()
            .into_iter()
            .find(|dispatch| dispatch.advice_id == advice)
            .unwrap();
        let (attempt, turn) = (self.next("advice-attempt"), self.next("advice-turn"));
        let chat = dispatched.chat_id;
        let workspace = &mut self.f.workspace;
        let message = workspace
            .save_chat_input(Some(&dispatched.command_id), &chat, &dispatched.question)
            .unwrap()
            .id;
        workspace
            .record_chat_submission(&chat, &message, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        workspace
            .record_chat_observations(
                &chat,
                vec![
                    identified(&format!("session-{turn}")),
                    started(&turn),
                    ChatObservation::SubmissionProcessing {
                        attempt_id: attempt,
                        turn_id: turn.clone(),
                    },
                    ChatObservation::AssistantText {
                        message_id: format!("reply-{turn}"),
                        turn_id: Some(turn.clone()),
                        owner: ChatOwner::Main,
                        text: text.into(),
                        complete: true,
                    },
                    ended(&turn),
                ],
            )
            .unwrap();
        workspace.settle_advice(1).unwrap();
    }

    fn waiting(&self) -> Vec<WaitingReply> {
        self.f.workspace.chat_waiting_replies(&self.f.chat).unwrap()
    }

    fn standings(&self) -> Vec<ReplyStanding> {
        self.waiting()
            .into_iter()
            .map(|reply| reply.standing)
            .collect()
    }

    fn reopen(&mut self) {
        self.f.workspace = Workspace::open(self.f.dir.path().join("workspace.sqlite3")).unwrap();
    }

    fn next_to(&self, id: &str, name: &str) -> ReplyStanding {
        ReplyStanding::NextMessage {
            agent_id: id.to_owned(),
            agent_name: name.to_owned(),
        }
    }
}

fn withheld(standings: &[ReplyStanding]) -> bool {
    matches!(standings, [ReplyStanding::Withheld { .. }])
}

#[test]
fn the_new_agent_gets_a_late_reply_once_with_the_second_message() {
    for answered_during_review in [false, true] {
        let mut c = chat();
        c.reviewer_may_ask_security();
        let advice = c.builder_asks();
        let reviewer = c.f.reviewer.clone();
        let handover = c.begin_to(&reviewer);
        if answered_during_review {
            c.security_answers(&advice, MARKER);
            assert_eq!(c.standings(), [ReplyStanding::Held]);
            assert!(c.f.workspace.advice(&advice).unwrap().answer.is_none());
        }
        let opening = c.accept(&handover);
        assert!(
            opening.iter().all(|section| !section.body.contains(MARKER)),
            "nothing goes with the opening"
        );
        if !answered_during_review {
            c.security_answers(&advice, MARKER);
        }
        let waiting = c.waiting();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].asked_by, "Builder");
        assert_eq!(waiting[0].adviser_name, "Security");
        assert_eq!(waiting[0].standing, c.next_to(&reviewer, "Reviewer"));
        assert!(c.f.workspace.advice(&advice).unwrap().with_next_message);

        let second = c.send(None, "And refunds?");
        assert!(
            second.contains("Advice from Security that Builder asked for before the handoff"),
            "{second}"
        );
        assert!(second.contains(MARKER), "{second}");
        assert!(c.waiting().is_empty());
        assert!(!c.f.workspace.advice(&advice).unwrap().with_next_message);
        assert!(!c.send(None, "Go on").contains(MARKER));
        c.reopen();
        assert!(!c.send(None, "And now?").contains(MARKER));
    }
}

#[test]
fn a_reply_the_new_agent_may_not_have_is_withheld_from_everything() {
    let mut c = chat();
    let advice = c.builder_asks();
    let reviewer = c.f.reviewer.clone();
    c.security_answers(&advice, MARKER);
    c.hand_over(&reviewer);

    assert!(withheld(&c.standings()), "{:?}", c.standings());
    let listed = serde_json::to_string(&c.waiting()).unwrap();
    assert!(!listed.contains(MARKER));
    let shown = c.f.workspace.advice(&advice).unwrap();
    assert!(shown.answer.is_none() && !shown.with_next_message);
    let asked = c.f.workspace.advice_asked_in(&c.f.chat).unwrap();
    assert!(asked.iter().all(|advice| advice.answer.is_none()));

    assert!(!c.send(None, "And refunds?").contains(MARKER));
    let security = c.f.security.clone();
    assert!(!c.send(Some(&security), "Any leaks?").contains(MARKER));
    let builder = c.builder.clone();
    assert!(!c.send(Some(&builder), "Where were you?").contains(MARKER));
    let followed =
        c.f.workspace
            .preview_chat_follow_up(&c.f.chat, &reviewer, "Go on", &[], &[])
            .unwrap();
    assert!(
        followed
            .iter()
            .all(|section| !section.body.contains(MARKER))
    );
    let handover = c.begin_to(&builder);
    let review = c.f.workspace.chat_handover_review(&handover).unwrap();
    assert!(
        review
            .sections
            .iter()
            .all(|section| !section.body.contains(MARKER))
    );
}

#[test]
fn a_reply_from_an_adviser_who_is_gone_is_withheld() {
    let mut c = chat();
    c.reviewer_may_ask_security();
    let advice = c.builder_asks();
    let (reviewer, security) = (c.f.reviewer.clone(), c.f.security.clone());
    c.security_answers(&advice, MARKER);
    c.hand_over(&reviewer);
    assert!(!withheld(&c.standings()), "{:?}", c.standings());

    c.f.workspace.delete_automation_agent(&security).unwrap();

    assert!(withheld(&c.standings()), "{:?}", c.standings());
    assert!(!c.send(None, "And refunds?").contains(MARKER));
}

#[test]
fn after_a_cancel_the_one_who_asked_gets_it_once() {
    let mut c = chat();
    let advice = c.builder_asks();
    let reviewer = c.f.reviewer.clone();
    let handover = c.begin_to(&reviewer);
    c.security_answers(&advice, MARKER);
    c.f.workspace.cancel_chat_handover(&handover).unwrap();
    let builder = c.builder.clone();
    assert_eq!(c.standings(), [c.next_to(&builder, "Builder")]);

    let next = c.send(None, "Go on");
    assert!(next.contains("arrived after you had replied"), "{next}");
    assert!(next.contains(MARKER));
    assert!(!c.send(None, "And then?").contains(MARKER));
}

#[test]
fn handing_back_delivers_once_in_total_what_the_other_agent_was_refused() {
    let mut c = chat();
    let advice = c.builder_asks();
    let (reviewer, builder) = (c.f.reviewer.clone(), c.builder.clone());
    c.hand_over(&reviewer);
    c.security_answers(&advice, MARKER);
    assert!(!c.send(None, "Look at it").contains(MARKER));

    c.hand_over(&builder);
    let back = c.send(None, "Go on");
    assert!(back.contains(MARKER), "{back}");
    c.hand_over(&reviewer);
    c.hand_over(&builder);
    assert!(!c.send(None, "Once more").contains(MARKER));
}

#[test]
fn a_guest_never_gets_it_and_keeps_their_own() {
    let mut c = chat();
    let advice = c.builder_asks();
    let (reviewer, builder, security) = (
        c.f.reviewer.clone(),
        c.builder.clone(),
        c.f.security.clone(),
    );
    c.reviewer_may_ask_security();
    c.security_answers(&advice, MARKER);
    let handover = c.begin_to(&security);
    c.accept(&handover);
    assert!(
        !c.send(Some(&reviewer), "You could ask them")
            .contains(MARKER),
        "a guest who may ask that adviser doesn't get it"
    );
    assert!(!c.send(Some(&builder), "Back for a moment").contains(MARKER));

    let (running, _) = c.start(Some(&builder), "Check this one");
    let own = c.ask();
    c.end(running);
    c.hand_over(&reviewer);
    c.security_answers(&own, "GUEST-OWN-REPLY");
    let again = c.send(Some(&builder), "And?");
    assert!(again.contains("GUEST-OWN-REPLY"), "{again}");
    assert!(!again.contains(MARKER), "{again}");
}

#[test]
fn the_same_agent_on_another_harness_gets_it_once() {
    let mut c = chat();
    let advice = c.builder_asks();
    c.security_answers(&advice, MARKER);
    let builder = c.builder.clone();
    c.f.database()
        .execute(
            "INSERT INTO chat_handovers (id, chat_id, request_id, generation, phase, timing,
                 from_agent_id, from_agent_name, from_harness, to_agent_id, to_agent_name,
                 to_harness, position, settled_at)
             SELECT 'switch', chat_id, 'switch', generation, 'accepted', 'now',
                 ?1, 'Builder', 'claude-code', ?1, 'Builder', 'codex',
                 (SELECT MAX(position) + 1 FROM chat_messages), strftime('%Y-%m-%dT%H:%M:%fZ','now')
             FROM chat_handovers LIMIT 1",
            params![builder],
        )
        .unwrap();
    assert_eq!(c.standings(), [c.next_to(&builder, "Builder")]);
    let next = c.send(None, "Go on");
    assert!(
        next.contains("that Builder asked for before the handoff"),
        "{next}"
    );
    assert!(next.contains(MARKER));
    assert!(!c.send(None, "And?").contains(MARKER));
}

#[test]
fn an_answer_the_asking_turn_never_read_reaches_the_next_agent_once() {
    let mut c = chat();
    c.reviewer_may_ask_security();
    let reviewer = c.f.reviewer.clone();
    let (running, advice, handover) = c.answered_while_asking(&reviewer);
    assert!(c.waiting().is_empty(), "still the asker's to read");
    let shown = c.f.workspace.advice(&advice).unwrap();
    assert_eq!(shown.answer.as_deref(), Some(MARKER));

    c.end(running);
    assert_eq!(c.standings(), [ReplyStanding::Held]);
    c.f.released(&handover);
    let opening = c.accept(&handover);
    assert!(opening.iter().all(|section| !section.body.contains(MARKER)));
    assert_eq!(c.standings(), [c.next_to(&reviewer, "Reviewer")]);
    assert!(c.send(None, "Go on").contains(MARKER));
    assert!(!c.send(None, "And?").contains(MARKER));
}

#[test]
fn only_the_asking_turn_reading_an_answer_counts() {
    for read_by_asking_turn in [true, false] {
        let mut c = chat();
        c.reviewer_may_ask_security();
        let (reviewer, chat) = (c.f.reviewer.clone(), c.f.chat.clone());
        let (running, advice, handover) = c.answered_while_asking(&reviewer);
        let from = if read_by_asking_turn {
            chat.as_str()
        } else {
            "another chat"
        };
        c.read_as_asker(from, &advice);
        c.end(running);
        // A later Turn, or a terminal afterwards, marks nothing either.
        c.read_as_asker(&chat, &advice);
        c.f.released(&handover);
        c.accept(&handover);
        assert_eq!(c.waiting().is_empty(), read_by_asking_turn);
        let next = c.send(None, "Go on");
        assert_eq!(next.contains(MARKER), !read_by_asking_turn, "{next}");
    }
}

#[test]
fn an_unread_answer_returns_to_the_asker_after_a_cancel() {
    let mut c = chat();
    let (reviewer, builder) = (c.f.reviewer.clone(), c.builder.clone());
    let (running, _, handover) = c.answered_while_asking(&reviewer);
    c.end(running);
    c.f.workspace.cancel_chat_handover(&handover).unwrap();
    assert_eq!(c.standings(), [c.next_to(&builder, "Builder")]);

    let next = c.send(None, "Go on");
    assert!(next.contains("that you had not read"), "{next}");
    assert!(next.contains(MARKER));
    assert!(!c.send(None, "And then?").contains(MARKER));
}

#[test]
fn an_unread_answer_of_an_interrupted_turn_still_comes_after_a_resume() {
    let mut f = chat_without_handover();
    let (builder, chat) = (f.builder.clone(), f.f.chat.clone());
    let (running, _) = f.start(Some(&builder), "Fix the retry");
    let advice = f.ask();
    f.security_answers(&advice, MARKER);
    f.f.observe(vec![ChatObservation::TurnEnded {
        turn_id: running.turn,
        state: ChatTurnState::Interrupted,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: None,
    }]);
    f.f.workspace.interrupt_advice().unwrap();
    f.f.workspace.set_chat_queue_paused(&chat, false).unwrap();
    f.f.workspace.resume_advice(&chat).unwrap();

    let next = f.send(Some(&builder), "Go on");
    assert!(next.contains("before the interruption"), "{next}");
    assert!(next.contains(MARKER));
    assert!(!f.send(Some(&builder), "And?").contains(MARKER));
}

#[test]
fn a_reply_the_person_read_is_never_sent() {
    let mut c = chat();
    let advice = c.builder_asks();
    let (reviewer, builder) = (c.f.reviewer.clone(), c.builder.clone());
    c.hand_over(&reviewer);
    c.security_answers(&advice, MARKER);

    let chat = c.f.chat.clone();
    assert_eq!(
        c.f.workspace.read_waiting_reply(&chat, &advice).unwrap(),
        MARKER
    );
    assert!(c.waiting().is_empty());
    assert!(c.f.workspace.advice(&advice).unwrap().answer.is_none());
    c.hand_over(&builder);
    assert!(!c.send(None, "Go on").contains(MARKER));
    assert!(c.waiting().is_empty());
    assert!(matches!(
        c.f.workspace.read_waiting_reply("another chat", &advice),
        Err(Error::Advice(_))
    ));
}

#[test]
fn resume_after_a_handover_asks_nothing_of_the_earlier_agent_and_still_works_for_the_new_one() {
    let mut c = chat();
    let (reviewer, chat) = (c.f.reviewer.clone(), c.f.chat.clone());
    c.reviewer_may_ask_security();
    let earlier = c.builder_asks();
    c.f.workspace.interrupt_advice().unwrap();
    c.f.workspace.set_chat_queue_paused(&chat, false).unwrap();
    c.hand_over(&reviewer);

    assert!(c.f.workspace.resume_advice(&chat).unwrap().is_empty());
    let asked = c.f.workspace.advice(&earlier).unwrap();
    assert_eq!(asked.state, ticketd_core::AdviceState::Interrupted);
    assert_eq!(asked.attempt, 1);

    let (running, _) = c.start(None, "Now you ask");
    let own = c.ask();
    c.end(running);
    c.f.workspace.interrupt_advice().unwrap();
    c.f.workspace.resume_advice(&chat).unwrap();
    let asked = c.f.workspace.advice(&own).unwrap();
    assert_eq!(asked.attempt, 2);
    assert_eq!(asked.state, ticketd_core::AdviceState::Waiting);
}

#[test]
fn without_a_handover_only_a_reply_asked_for_again_is_late() {
    let mut f = chat_without_handover();
    let builder = f.builder.clone();
    let (running, _) = f.start(Some(&builder), "Fix the retry");
    let first = f.ask();
    f.end(running);
    f.security_answers(&first, MARKER);
    assert!(f.waiting().is_empty());
    assert!(!f.send(Some(&builder), "Go on").contains(MARKER));
    assert_eq!(
        f.f.workspace.advice(&first).unwrap().answer.as_deref(),
        Some(MARKER)
    );

    let (running, _) = f.start(Some(&builder), "Ask again");
    let second = f.ask();
    f.end(running);
    f.f.workspace
        .dispatch_advice(0, ADVICE_TIMEOUT_MS, |_| false)
        .unwrap();
    f.f.workspace.settle_advice(ADVICE_TIMEOUT_MS + 1).unwrap();
    f.f.workspace.retry_advice(&second).unwrap();
    f.security_answers(&second, "RETRIED-REPLY");
    assert_eq!(f.standings(), [f.next_to(&builder, "Builder")]);
    assert!(f.send(Some(&builder), "Well?").contains("RETRIED-REPLY"));
}

/// Builder answers as a Chat's invited Agent; nothing was ever handed over.
fn chat_without_handover() -> Chat {
    let mut f = fixture();
    let builder = f
        .workspace
        .create_agent(AgentChanges {
            name: Some("Builder".into()),
            runs_with: f.workspace.agent(&f.reviewer).unwrap().runs_with.into(),
            advisers: Some(vec![f.security.clone()]),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    Chat {
        f,
        builder,
        step: 0,
    }
}

impl Chat {
    /// A change of a note that the running Turn asked for, approved and on its way.
    fn change_on_its_way(&mut self) -> NewChange {
        let tool = ReviewedConnectorTool::new(
            DEVELOPMENT_CONNECTOR,
            "update_note",
            "Update note",
            ticketd_core::connector_setup::ToolKind::Change,
            &serde_json::json!({}),
        );
        let core = &mut self.f.workspace;
        let review = core
            .review_connector_tools(DEVELOPMENT_CONNECTOR, &[tool])
            .unwrap()
            .remove(0)
            .key;
        let change = NewChange {
            id: uuid::Uuid::new_v4(),
            owner: ChangeOwner {
                chat_id: self.f.chat.clone(),
                run_id: None,
                generation: core.chat_change_cursor().unwrap().0,
            },
            turn_id: core.chat(&self.f.chat).unwrap().active_turn.unwrap().id,
            participant_id: Some(self.builder.clone()),
            agent_id: Some(self.builder.clone()),
            advice_lead_chat_id: None,
            connector: DEVELOPMENT_CONNECTOR.into(),
            tool: "update_note".into(),
            review,
            fingerprint: [1; 32],
            place: "note-1".into(),
            target: "The example note".into(),
            again: false,
        };
        core.open_connector_change(&change, false, || true).unwrap();
        self.f
            .database()
            .execute(
                "UPDATE connector_calls SET state = 'sending', sent_at = '2027-01-01T00:00:00Z'
                 WHERE id = ?1",
                params![change.id.to_string()],
            )
            .unwrap();
        change
    }

    fn settle_change(&mut self, change: &NewChange) {
        self.f
            .workspace
            .finish_connector_change(
                change.id,
                &change.owner,
                ChangeEnd::NotMade {
                    why: "The service refused it.".into(),
                    next: "Try again.",
                },
            )
            .unwrap();
    }
}

#[test]
fn a_service_change_is_finished_before_the_handover_and_told_only_if_it_is_cancelled() {
    for accepted in [true, false] {
        let mut c = chat();
        let reviewer = c.f.reviewer.clone();
        let (running, _) = c.start(None, "Update the note");
        let change = c.change_on_its_way();
        c.end(running);
        let handover = c.propose(&reviewer);
        assert!(
            c.f.workspace.record_chat_release(&handover).is_err(),
            "nobody takes over while a change is being sent"
        );
        c.settle_change(&change);
        c.f.workspace.record_chat_release(&handover).unwrap();
        if accepted {
            c.accept(&handover);
        } else {
            c.f.workspace.cancel_chat_handover(&handover).unwrap();
        }
        assert_eq!(
            c.f.workspace
                .pending_connector_change_notes(&c.f.chat)
                .unwrap()
                .len(),
            usize::from(!accepted),
        );
    }
}

/// With the Agent who took over gone, nothing says they may have the reply.
#[test]
fn a_reply_is_withheld_when_nothing_says_who_may_read_it() {
    let mut c = chat();
    c.reviewer_may_ask_security();
    let advice = c.builder_asks();
    let reviewer = c.f.reviewer.clone();
    c.security_answers(&advice, MARKER);
    c.hand_over(&reviewer);
    assert!(!withheld(&c.standings()), "{:?}", c.standings());

    c.f.workspace.delete_automation_agent(&reviewer).unwrap();

    assert!(withheld(&c.standings()), "{:?}", c.standings());
    let builder = c.builder.clone();
    assert!(!c.send(Some(&builder), "Where were you?").contains(MARKER));
}
