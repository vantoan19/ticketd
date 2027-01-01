#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Handing over a Discussion's Chat: an answer reaches the Discussion only under the
//! name of the Agent who was asked, and only once.

use ticketd_core::{
    ADVICE_TIMEOUT_MS, Addressing, AgentChanges, AgentHarness, AgentRequestState, BeginHandover,
    ChatDispatch, ChatObservation, ChatOwner, ChatSubmissionIntent, ChatTurnState,
    DiscussionSource, DocumentPatch, HandoverTiming, HandoverTo, NewAdvice, NewAgentRequest,
    NewChat, ReplyStanding,
};

use crate::chat_handover_continue::{Fixture, ended, fixture, identified, started};

const QUESTION: &str = "Can it charge twice?";

struct Asked {
    f: Fixture,
    document: String,
    discussion: String,
}

/// Reviewer was asked in a Discussion and is answering in Turn `asked`.
fn asked() -> Asked {
    let mut f = fixture();
    let document = f
        .workspace
        .create_document(Some("Spec"), "Payments retry automatically.")
        .unwrap()
        .id;
    let discussion = f
        .workspace
        .start_discussion(
            &DiscussionSource::document(&document),
            None,
            "Is this safe?",
            None,
        )
        .unwrap()
        .id;
    let request = f
        .workspace
        .request_agent(NewAgentRequest {
            request_id: "question".into(),
            discussion_id: discussion.clone(),
            agent_id: f.reviewer.clone(),
            question: QUESTION.into(),
            excluded: Vec::new(),
            chat: NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        })
        .unwrap();
    f.chat = request.chat_id;
    let message = f
        .workspace
        .save_chat_input(Some("question"), &f.chat, QUESTION)
        .unwrap()
        .id;
    let Addressing::Addressed(input) = f.workspace.address_chat_input(&f.chat, &message).unwrap()
    else {
        panic!("the request is addressed");
    };
    f.workspace
        .set_chat_participant(&f.chat, input.participant.as_deref())
        .unwrap();
    f.workspace
        .record_chat_submission(&f.chat, &message, "asking", ChatSubmissionIntent::NewTurn)
        .unwrap();
    f.workspace
        .record_chat_context_receipt(&f.chat, "asking", None, &input)
        .unwrap();
    f.observe(vec![
        identified("first"),
        started("asked"),
        ChatObservation::SubmissionProcessing {
            attempt_id: "asking".into(),
            turn_id: "asked".into(),
        },
    ]);
    Asked {
        f,
        document,
        discussion,
    }
}

fn says(turn: &str, text: &str) -> ChatObservation {
    ChatObservation::AssistantText {
        message_id: format!("words-{turn}"),
        turn_id: Some(turn.into()),
        owner: ChatOwner::Main,
        text: text.into(),
        complete: true,
    }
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
    fn begin(&mut self, to: HandoverTo, timing: HandoverTiming) -> String {
        self.f
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id: uuid::Uuid::new_v4().to_string(),
                chat_id: self.f.chat.clone(),
                to,
                timing,
            })
            .unwrap()
            .id
    }

    fn to_security(&self) -> HandoverTo {
        HandoverTo {
            agent_id: Some(self.f.security.clone()),
            ..HandoverTo::default()
        }
    }

    fn to_codex(&self) -> HandoverTo {
        HandoverTo {
            agent_id: Some(self.f.reviewer.clone()),
            harness: Some(AgentHarness::Codex.as_str().to_owned()),
            ..HandoverTo::default()
        }
    }

    /// Continue, and the destination takes the message in Turn `taken`. Returns the
    /// context it was given.
    fn continued(&mut self, handover: &str) -> String {
        self.f.released(handover);
        let request = self.f.request(handover, "continue", "Go on.");
        let claimed = self.f.workspace.claim_chat_handover(&request).unwrap();
        let (chat, message) = (self.f.chat.clone(), claimed.message_id.unwrap());
        let Addressing::Addressed(input) = self
            .f
            .workspace
            .address_chat_input(&chat, &message)
            .unwrap()
        else {
            panic!("the handover's message is addressed");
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
        self.f
            .workspace
            .record_chat_context_receipt(&chat, "opening", None, &input)
            .unwrap();
        self.f.observe(vec![
            identified("second"),
            started("taken"),
            ChatObservation::SubmissionProcessing {
                attempt_id: "opening".into(),
                turn_id: "taken".into(),
            },
        ]);
        input
            .sections
            .iter()
            .map(|section| section.body.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// What Agents have written in the Discussion.
    fn replies(&mut self) -> Vec<(String, String)> {
        self.f.workspace.publish_agent_answers().unwrap();
        self.f
            .workspace
            .discussion(&self.discussion, 50, 0)
            .unwrap()
            .entries
            .into_iter()
            .filter_map(|entry| entry.editing_agent.map(|agent| (agent, entry.body)))
            .collect()
    }

    fn state(&self) -> AgentRequestState {
        self.f.workspace.agent_requests(&self.discussion).unwrap()[0].state
    }
}

fn reply(agent: &str, text: &str) -> (String, String) {
    (agent.to_owned(), text.to_owned())
}

#[test]
fn the_same_agent_on_another_harness_answers_the_open_question_once() {
    let mut asked = asked();
    // An invited Agent works here, so the Harness is never switched without naming them.
    let alone = ticketd_core::HandoverTo {
        harness: Some("codex".into()),
        ..ticketd_core::HandoverTo::default()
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
    let to = asked.to_codex();
    let id = asked.begin(to.clone(), HandoverTiming::Stop);
    asked.f.observe(vec![stopped("asked")]);
    assert_ne!(asked.state(), AgentRequestState::Stopped);
    assert_eq!(
        asked
            .f
            .workspace
            .chat_handover_notes(&asked.f.chat, &to)
            .unwrap(),
        ["Reviewer's answer to the open question still goes to the Discussion."]
    );

    let given = asked.continued(&id);

    assert!(given.contains(QUESTION), "{given}");
    assert!(given.contains("Document \"Spec\""), "{given}");
    asked
        .f
        .observe(vec![says("taken", "Only once."), ended("taken")]);
    assert_eq!(asked.replies(), [reply("Reviewer", "Only once.")]);
    assert_eq!(asked.replies().len(), 1);
    // What the person writes next is Reviewer's, with the Discussion's sections, and
    // publishes nothing.
    let next = asked.f.addressed("next", "And offline?").unwrap();
    assert!(
        next.sections
            .iter()
            .any(|section| section.id.ends_with(":passage")),
        "{:?}",
        next.sections
    );
}

#[test]
fn another_agent_ends_the_open_question_and_is_never_published_in_its_place() {
    let mut asked = asked();
    let to = asked.to_security();
    let id = asked.begin(to.clone(), HandoverTiming::Stop);
    asked.f.observe(vec![stopped("asked")]);
    assert_eq!(
        asked
            .f
            .workspace
            .chat_handover_notes(&asked.f.chat, &to)
            .unwrap(),
        [
            "Reviewer's open question ends as stopped.",
            "Security's answers stay in this Chat. To have one in the Discussion, ask \
             Security there.",
        ]
    );

    asked.continued(&id);
    asked
        .f
        .observe(vec![says("taken", "No leaks."), ended("taken")]);

    assert_eq!(asked.state(), AgentRequestState::Stopped);
    assert_eq!(asked.replies(), []);
}

#[test]
fn an_answer_the_outgoing_turn_finished_is_published_and_nothing_after_it() {
    let mut asked = asked();
    let to = asked.to_security();
    let id = asked.begin(to, HandoverTiming::AfterTurn);
    asked
        .f
        .observe(vec![says("asked", "It can."), ended("asked")]);

    asked.continued(&id);
    asked
        .f
        .observe(vec![says("taken", "No leaks."), ended("taken")]);

    assert_eq!(asked.replies(), [reply("Reviewer", "It can.")]);
}

#[test]
fn cancel_does_what_the_handoffs_own_stop_put_off() {
    let mut asked = asked();
    let to = asked.to_security();
    let id = asked.begin(to, HandoverTiming::Stop);
    asked.f.observe(vec![stopped("asked")]);
    assert_ne!(asked.state(), AgentRequestState::Stopped);

    asked.f.workspace.cancel_chat_handover(&id).unwrap();

    assert_eq!(asked.state(), AgentRequestState::Stopped);
}

#[test]
fn a_source_that_changed_stops_continue_and_keeps_the_draft() {
    let mut asked = asked();
    let to = asked.to_codex();
    let id = asked.begin(to, HandoverTiming::Stop);
    asked.f.observe(vec![stopped("asked")]);
    asked.f.released(&id);
    let request = asked.f.request(&id, "continue", "Go on.");
    asked
        .f
        .workspace
        .change_document(
            &asked.document,
            DocumentPatch {
                title: Some(Some("Refunds".into())),
                ..DocumentPatch::default()
            },
        )
        .unwrap();

    let refused = asked
        .f
        .workspace
        .claim_chat_handover(&request)
        .unwrap_err()
        .to_string();

    assert!(refused.contains("changed since you sent it"), "{refused}");
    assert_eq!(
        asked.f.workspace.chat_handover(&id).unwrap().draft,
        "Go on."
    );
}

#[test]
fn a_question_stopped_meanwhile_holds_up_nobody_else() {
    let mut asked = asked();
    let to = asked.to_security();
    let id = asked.begin(to, HandoverTiming::Stop);
    asked.f.observe(vec![stopped("asked")]);
    asked.f.released(&id);
    asked.f.workspace.stop_agent_request("question").unwrap();

    asked.continued(&id);
    asked
        .f
        .observe(vec![says("taken", "No leaks."), ended("taken")]);

    assert_eq!(asked.replies(), []);
}

const PRIVATE: &str = "PRIVATE-MARKER-5512";

impl Asked {
    /// A message the person types in the Chat, delivered with what ticketd adds to
    /// it and answered. Returns what was added.
    fn types(&mut self, request: &str, text: &str) -> String {
        let chat = self.f.chat.clone();
        let message = self
            .f
            .workspace
            .save_chat_input(Some(request), &chat, text)
            .unwrap()
            .id;
        let base = self
            .f
            .workspace
            .address_chat_input(&chat, &message)
            .unwrap();
        let Addressing::Addressed(input) = self
            .f
            .workspace
            .extend_lead_addressing(&chat, base)
            .unwrap()
        else {
            panic!("the words are for the one responsible");
        };
        let (attempt, turn) = (format!("attempt-{request}"), format!("turn-{request}"));
        self.f
            .workspace
            .set_chat_participant(&chat, input.participant.as_deref())
            .unwrap();
        self.f
            .workspace
            .record_chat_submission(&chat, &message, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.f
            .workspace
            .record_chat_context_receipt(&chat, &attempt, None, &input)
            .unwrap();
        self.f.observe(vec![
            started(&turn),
            ChatObservation::SubmissionProcessing {
                attempt_id: attempt,
                turn_id: turn.clone(),
            },
            says(&turn, "Noted."),
            ended(&turn),
        ]);
        input
            .sections
            .iter()
            .map(|section| section.body.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The Agent whom the Chat asked for advice answers late.
    fn adviser_answers(&mut self) {
        let attempt = self
            .f
            .workspace
            .dispatch_advice(0, ADVICE_TIMEOUT_MS, |_| false)
            .unwrap()
            .remove(0);
        let chat = attempt.chat_id;
        let message = self
            .f
            .workspace
            .save_chat_input(Some(&attempt.command_id), &chat, &attempt.question)
            .unwrap()
            .id;
        self.f
            .workspace
            .record_chat_submission(&chat, &message, "advising", ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.f
            .workspace
            .record_chat_observations(
                &chat,
                vec![
                    identified("adviser"),
                    started("advice"),
                    ChatObservation::SubmissionProcessing {
                        attempt_id: "advising".into(),
                        turn_id: "advice".into(),
                    },
                    says("advice", PRIVATE),
                    ended("advice"),
                ],
            )
            .unwrap();
        self.f.workspace.settle_advice(1).unwrap();
    }

    fn standing(&self) -> ReplyStanding {
        self.f
            .workspace
            .chat_waiting_replies(&self.f.chat)
            .unwrap()
            .remove(0)
            .standing
    }
}

/// Reviewer asked Ledger for advice on the Discussion's question; the Chat then went
/// to Security, who was not invited, and the reply came late.
fn a_late_reply_is_withheld() -> Asked {
    let mut asked = asked();
    let ledger = asked
        .f
        .workspace
        .create_agent(AgentChanges {
            name: Some("Ledger".into()),
            runs_with: Some(
                asked
                    .f
                    .workspace
                    .agent(&asked.f.reviewer)
                    .unwrap()
                    .runs_with,
            ),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    for agent in [asked.f.reviewer.clone(), asked.f.security.clone()] {
        asked
            .f
            .workspace
            .update_agent(
                &agent,
                AgentChanges {
                    advisers: Some(vec![ledger.clone()]),
                    ..AgentChanges::default()
                },
            )
            .unwrap();
    }
    asked
        .f
        .workspace
        .request_advice(NewAdvice {
            request_id: "advice".into(),
            lead_chat_id: asked.f.chat.clone(),
            adviser: ledger,
            question: "Is the retry safe?".into(),
        })
        .unwrap();
    asked
        .f
        .observe(vec![says("asked", "It can."), ended("asked")]);
    assert_eq!(asked.replies().len(), 1);
    let to = asked.to_security();
    let id = asked.begin(to, HandoverTiming::Now);
    asked.continued(&id);
    asked.f.observe(vec![ended("taken")]);

    asked.adviser_answers();

    let ReplyStanding::Withheld { reason } = asked.standing() else {
        panic!("an Agent who was not invited may not have it");
    };
    assert!(reason.contains("was not invited"), "{reason}");
    asked
}

#[test]
fn a_late_reply_the_new_agent_may_not_have_is_still_the_persons_to_read() {
    let mut asked = a_late_reply_is_withheld();
    let chat = asked.f.chat.clone();

    let read = asked
        .f
        .workspace
        .read_waiting_reply(&chat, "advice")
        .unwrap();

    assert!(read.contains(PRIVATE), "{read}");
    assert!(!asked.types("first", "Go on.").contains(PRIVATE));
}

#[test]
fn a_late_reply_asked_for_the_discussion_goes_only_to_an_agent_invited_to_it() {
    let mut asked = a_late_reply_is_withheld();
    assert!(!asked.types("first", "Go on.").contains(PRIVATE));

    let security = asked.f.security.clone();
    asked
        .f
        .workspace
        .request_agent(NewAgentRequest {
            request_id: "invite".into(),
            discussion_id: asked.discussion.clone(),
            agent_id: security,
            question: "Any leaks?".into(),
            excluded: Vec::new(),
            chat: NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        })
        .unwrap();

    assert!(matches!(
        asked.standing(),
        ReplyStanding::NextMessage { .. }
    ));
    assert!(asked.types("second", "And now?").contains(PRIVATE));
    assert!(!asked.types("third", "Again.").contains(PRIVATE));
    let published = asked.replies();
    assert!(
        published.iter().all(|(_, body)| !body.contains(PRIVATE)),
        "{published:?}"
    );
}

#[test]
fn a_previously_invited_discussion_agent_cannot_recall_memory_left_out_of_the_handoff() {
    use ticketd_core::{MemoryScope, NewAgentMemory, SendHandover};

    let mut a = asked();
    a.f.observe(vec![says("asked", "Answered."), ended("asked")]);
    let to = a.to_codex();
    let f = &mut a.f;
    let saved = f
        .workspace
        .save_agent_memory(
            &f.reviewer,
            NewAgentMemory {
                text: "DISCUSSION-MARKER about whether it can charge twice".into(),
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
                to,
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
    f.workspace.record_chat_release(&id).unwrap();
    let mut request = f.workspace.chat_handover_to_claim(&id).unwrap().unwrap();
    request.request_id = "claim".into();
    let opening = f
        .workspace
        .claim_chat_handover(&request)
        .unwrap()
        .message_id
        .unwrap();
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &opening,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![crate::chat_handover_continue::acknowledged("opening")]);

    let input = f.addressed("later", QUESTION).unwrap();
    assert_eq!(input.participant.as_ref(), Some(&f.reviewer));
    assert!(
        input
            .sections
            .iter()
            .all(|section| !section.body.contains("DISCUSSION-MARKER"))
    );
}
