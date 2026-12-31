#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Continuing a handover: who is responsible, what is sent, and what each piece of
//! delivery evidence does to the Chat.

use rusqlite::{Connection, params};
use ticketd_core::{
    AddressedInput, Addressing, AgentChanges, AgentHarness, BeginHandover, BriefEdit, ChatDispatch,
    ChatObservation, ChatOwner, ChatSessionOrigin, ChatSubmissionIntent, ChatTurnState,
    ContinueHandover, Error, HandoverBlockerCode, HandoverPhase, HandoverTiming, HandoverTo,
    NewChat, RunsWith, Workspace,
};

struct Fixture {
    dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
    reviewer: String,
    security: String,
    turns: u32,
}

fn agent(workspace: &mut Workspace, name: &str, instructions: &str) -> String {
    workspace
        .create_agent(AgentChanges {
            name: Some(name.into()),
            instructions: Some(instructions.into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::ClaudeCode,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let reviewer = agent(&mut workspace, "Reviewer", "Report only.");
    let security = agent(&mut workspace, "Security", "Look for leaks.");
    Fixture {
        dir,
        workspace,
        chat,
        reviewer,
        security,
        turns: 0,
    }
}

impl Fixture {
    fn observe(&mut self, observations: Vec<ChatObservation>) {
        self.workspace
            .record_chat_observations(&self.chat, observations)
            .unwrap();
    }

    /// A finished exchange with whoever the words are for, in a session of `session`.
    fn said(&mut self, to: Option<&str>, question: &str, session: &str) {
        self.turns += 1;
        let (request, turn, attempt) = (
            format!("request-{}", self.turns),
            format!("turn-{}", self.turns),
            format!("attempt-{}", self.turns),
        );
        let chat = self.chat.clone();
        self.workspace
            .prepare_chat_input(&request, &chat, to, &[])
            .unwrap();
        let message = self
            .workspace
            .save_chat_input(Some(&request), &chat, question)
            .unwrap();
        let participant = match self.workspace.address_chat_input(&chat, &message.id) {
            Ok(Addressing::Addressed(input)) => Some(input.participant),
            _ => None,
        };
        self.workspace
            .set_chat_participant(&chat, participant.as_deref())
            .unwrap();
        self.workspace
            .record_chat_submission(&chat, &message.id, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.observe(vec![
            identified(session),
            started(&turn),
            ChatObservation::SubmissionProcessing {
                attempt_id: attempt,
                turn_id: turn.clone(),
            },
            ChatObservation::AssistantText {
                message_id: format!("answer-{}", self.turns),
                turn_id: Some(turn.clone()),
                owner: ChatOwner::Main,
                text: format!("Answer to {question}"),
                complete: true,
            },
            ended(&turn),
        ]);
    }

    fn begin(&mut self) -> String {
        let id = self
            .workspace
            .begin_chat_handover(&BeginHandover {
                request_id: format!("handover-{}", self.turns),
                chat_id: self.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(self.reviewer.clone()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::Now,
            })
            .unwrap()
            .id;
        self.released(&id);
        id
    }

    /// The source's program is proven gone, which is the host's to find out.
    fn released(&self, handover: &str) {
        self.database()
            .execute(
                "UPDATE chat_handovers SET released_at = '2027-01-01T00:00:00Z',
                     phase = CASE phase WHEN 'waiting' THEN 'review' ELSE phase END
                 WHERE id = ?1",
                params![handover],
            )
            .unwrap();
    }

    fn database(&self) -> Connection {
        Connection::open(self.dir.path().join("workspace.sqlite3")).unwrap()
    }

    fn request(&mut self, handover: &str, request: &str, text: &str) -> ContinueHandover {
        self.workspace
            .save_chat_handover_draft(handover, text)
            .unwrap();
        ContinueHandover {
            handover_id: handover.to_owned(),
            request_id: request.to_owned(),
            text: text.to_owned(),
            seen: self.workspace.chat_handover_review(handover).unwrap().parts,
            ..ContinueHandover::default()
        }
    }

    /// Claimed and recorded as possibly sent, under the attempt `opening`.
    fn sent(&mut self) -> (String, String) {
        let id = self.begin();
        let request = self.request(&id, "continue", "Check duplicate charges.");
        let claimed = self.workspace.claim_chat_handover(&request).unwrap();
        let message = claimed.message_id.unwrap();
        self.workspace
            .record_chat_dispatch(
                &self.chat,
                &message,
                "opening",
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        (id, message)
    }

    fn phase(&self, handover: &str) -> HandoverPhase {
        self.workspace.chat_handover(handover).unwrap().phase
    }

    fn owner(&self) -> Option<String> {
        self.workspace
            .chat_owner(&self.chat)
            .unwrap()
            .agent
            .map(|agent| agent.name)
    }

    fn addressed(&mut self, request: &str, text: &str) -> Option<AddressedInput> {
        let chat = self.chat.clone();
        let message = self
            .workspace
            .save_chat_input(Some(request), &chat, text)
            .unwrap();
        match self
            .workspace
            .address_chat_input(&chat, &message.id)
            .unwrap()
        {
            Addressing::Addressed(input) => Some(input),
            Addressing::Ordinary => None,
            Addressing::Held { reason } => panic!("held: {reason}"),
        }
    }

    fn history(&self) -> Vec<String> {
        self.workspace
            .chat_snapshot(&self.chat, 100)
            .unwrap()
            .items
            .into_iter()
            .filter_map(|item| match item {
                ticketd_core::ChatItem::Message(message) => Some(message.text),
                _ => None,
            })
            .collect()
    }
}

fn identified(session: &str) -> ChatObservation {
    ChatObservation::SessionIdentified {
        native_session_id: session.into(),
        origin: ChatSessionOrigin::New,
        harness: None,
        turns: Vec::new(),
    }
}

fn started(turn: &str) -> ChatObservation {
    ChatObservation::TurnStarted {
        turn_id: turn.into(),
        native_turn_id: None,
        origin: None,
        harness: None,
        native_session_id: None,
    }
}

fn ended(turn: &str) -> ChatObservation {
    ChatObservation::TurnEnded {
        turn_id: turn.into(),
        state: ChatTurnState::Completed,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: None,
    }
}

fn acknowledged(attempt: &str) -> ChatObservation {
    ChatObservation::SubmissionAcknowledged {
        attempt_id: attempt.into(),
    }
}

#[test]
fn the_new_agent_is_responsible_from_acceptance_also_after_a_guest_and_a_restart() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    assert_eq!(f.owner(), None);

    let (id, _) = f.sent();
    assert_eq!(f.owner(), None, "not before the message is accepted");
    assert_eq!(f.phase(&id), HandoverPhase::Sending);
    assert!(!f.history().contains(&"Check duplicate charges.".to_owned()));
    assert!(f.workspace.chat_queue(&f.chat).unwrap().is_empty());

    f.observe(vec![acknowledged("opening")]);

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
    let snapshot = f.workspace.chat_snapshot(&f.chat, 100).unwrap();
    let [divider] = snapshot.handovers.as_slice() else {
        panic!("expected one divider, got {:?}", snapshot.handovers);
    };
    assert_eq!(divider.from.agent_name, None);
    assert_eq!(divider.to.agent_name.as_deref(), Some("Reviewer"));
    assert!(divider.sections > 0);
    assert!(f.history().contains(&"Check duplicate charges.".to_owned()));
    let next = f.addressed("next", "And refunds?").unwrap();
    assert_eq!(next.participant, f.reviewer);

    let security = f.security.clone();
    f.said(Some(&security), "Any leaks?", "security");
    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
    f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
    let after = f.addressed("after", "Go on").unwrap();
    assert_eq!(after.participant, f.reviewer);
}

#[test]
fn the_message_carries_exactly_the_reviewed_sections_and_is_sent_once() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let id = f.begin();
    let mut request = f.request(&id, "continue", "Check duplicate charges.");
    let review = f.workspace.chat_handover_review(&id).unwrap();
    let titles: Vec<&str> = review.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Reviewer's role and instructions",
            "Your request",
            "Claude Code's answer"
        ]
    );
    assert!(review.sections[1].body.contains("Fix the retry"));
    // An excerpt is left out through the brief, never beside it.
    request.left_out = vec![review.sections[2].id.clone()];
    assert!(matches!(
        f.workspace.claim_chat_handover(&request),
        Err(Error::Chat(_))
    ));
    let answer = review.sections[2]
        .id
        .strip_prefix(&format!("handover:{id}:"))
        .unwrap()
        .to_owned();
    f.workspace
        .edit_chat_handover_brief(&id, &[BriefEdit::Remove { id: answer }])
        .unwrap();
    let request = f.request(&id, "continue", "Check duplicate charges.");
    let review = f.workspace.chat_handover_review(&id).unwrap();
    let claimed = f.workspace.claim_chat_handover(&request).unwrap();
    let message = claimed.message_id.clone().unwrap();
    let Addressing::Addressed(input) = f.workspace.address_chat_input(&f.chat, &message).unwrap()
    else {
        panic!("the opening is addressed to the destination");
    };
    assert_eq!(input.participant, f.reviewer);
    let sent: Vec<(&str, &str)> = input
        .sections
        .iter()
        .map(|section| (section.id.as_str(), section.body.as_str()))
        .collect();
    let read: Vec<(&str, &str)> = review
        .sections
        .iter()
        .map(|section| (section.id.as_str(), section.body.as_str()))
        .collect();
    assert_eq!(sent, read);
    assert_eq!(sent.len(), 2);

    // Another window's Continue with the same request changes nothing.
    assert_eq!(
        f.workspace
            .claim_chat_handover(&request)
            .unwrap()
            .message_id,
        claimed.message_id
    );
    let dispatch = || ChatDispatch::Direct(ChatSubmissionIntent::NewTurn);
    f.workspace
        .record_chat_dispatch(&f.chat, &message, "opening", dispatch(), None)
        .unwrap();
    assert!(matches!(
        f.workspace
            .record_chat_dispatch(&f.chat, &message, "again", dispatch(), None),
        Err(Error::ChatHandoverPending(_))
    ));
}

#[test]
fn continue_is_refused_with_nothing_written() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let id = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            request_id: "begin".into(),
            chat_id: f.chat.clone(),
            to: HandoverTo {
                agent_id: Some(f.reviewer.clone()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    let early = f.request(&id, "early", "Check it.");
    let binding = f.workspace.chat_binding(&f.chat).unwrap();
    let history = f.history();
    assert!(matches!(
        f.workspace.claim_chat_handover(&early),
        Err(Error::Chat(_))
    ));
    f.released(&id);

    for text in ["/compact", "!rm -rf build", "   "] {
        let request = f.request(&id, "command", text);
        assert!(
            matches!(
                f.workspace.claim_chat_handover(&request),
                Err(Error::Chat(_))
            ),
            "{text:?}"
        );
    }
    let stale = f.request(&id, "stale", "Check it.");
    f.workspace
        .update_agent(
            &f.reviewer,
            AgentChanges {
                instructions: Some("Report and fix.".into()),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    assert!(matches!(
        f.workspace.claim_chat_handover(&stale),
        Err(Error::HandoverChanged { .. })
    ));

    assert_eq!(f.phase(&id), HandoverPhase::Review);
    assert_eq!(f.workspace.chat_binding(&f.chat).unwrap(), binding);
    assert_eq!(f.history(), history);

    let first = f.request(&id, "first", "Check it.");
    let second = ContinueHandover {
        request_id: "second".into(),
        ..first.clone()
    };
    f.workspace.claim_chat_handover(&first).unwrap();
    assert!(matches!(
        f.workspace.claim_chat_handover(&second),
        Err(Error::Chat(_))
    ));
}

#[test]
fn a_message_that_did_not_arrive_gives_the_chat_back_with_the_draft() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let (id, _) = f.sent();

    f.observe(vec![ChatObservation::SubmissionRejected {
        attempt_id: "opening".into(),
        detail: Some("Too long".into()),
    }]);
    assert_eq!(f.phase(&id), HandoverPhase::Starting);
    assert!(
        matches!(
            f.workspace.return_chat_handover(&id, "Too long"),
            Err(Error::Chat(_))
        ),
        "the destination has to be proven gone first"
    );
    f.released(&id);
    let returned = f.workspace.return_chat_handover(&id, "Too long").unwrap();

    assert_eq!(returned.phase, HandoverPhase::Review);
    assert_eq!(returned.refusal.as_deref(), Some("Too long"));
    assert_eq!(returned.draft, "Check duplicate charges.");
    assert_eq!(returned.message_id, None);
    let chat = f.workspace.chat(&f.chat).unwrap();
    assert_eq!(chat.native_session_id.as_deref(), Some("ordinary"));
    assert_eq!(f.workspace.chat_participant(&f.chat).unwrap(), None);
    assert!(!f.history().contains(&"Check duplicate charges.".to_owned()));

    let again = f.request(&id, "again", "Check duplicate charges.");
    f.workspace.claim_chat_handover(&again).unwrap();
    assert_eq!(f.phase(&id), HandoverPhase::Starting);
}

#[test]
fn a_turn_that_began_for_the_destination_accepts_and_a_late_receipt_changes_nothing() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let (id, _) = f.sent();

    // News of the source's own, earlier attempt says nothing about this one.
    f.observe(vec![ChatObservation::SubmissionProcessing {
        attempt_id: "attempt-1".into(),
        turn_id: "turn-1".into(),
    }]);
    assert_eq!(f.phase(&id), HandoverPhase::Sending);

    f.observe(vec![started("taken")]);
    let accepted = f.workspace.chat_handover(&id).unwrap();
    assert_eq!(accepted.phase, HandoverPhase::Accepted);
    assert_eq!(accepted.accepted_turn_id.as_deref(), Some("taken"));

    f.observe(vec![acknowledged("opening")]);
    assert_eq!(f.workspace.chat_handover(&id).unwrap(), accepted);
}

#[test]
fn lost_contact_leaves_the_delivery_unknown_until_a_receipt_says_more() {
    let mut f = fixture();
    let (id, _) = f.sent();

    f.observe(vec![ChatObservation::SubmissionUncertain {
        attempt_id: "opening".into(),
        detail: None,
    }]);
    assert_eq!(f.phase(&id), HandoverPhase::Unknown);
    assert_eq!(f.owner(), None);
    assert!(f.workspace.open_chat_handover(&f.chat).unwrap().is_some());

    f.observe(vec![acknowledged("opening")]);
    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
}

#[test]
fn a_handover_that_cannot_be_written_does_not_lose_the_evidence() {
    let mut f = fixture();
    let (id, message) = f.sent();
    f.database()
        .execute_batch(
            "CREATE TRIGGER no_accept BEFORE UPDATE ON chat_handovers
             WHEN NEW.phase = 'accepted' BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .unwrap();

    f.observe(vec![acknowledged("opening")]);

    assert_eq!(f.phase(&id), HandoverPhase::Sending);
    let saved = f.workspace.chat_handover_message(&id).unwrap().unwrap();
    assert_eq!(saved.id, message);
    assert_eq!(
        saved.attempts[0].delivery,
        ticketd_core::ChatDelivery::Acknowledged
    );
}

#[test]
fn both_agents_start_without_their_old_sessions_and_other_guests_keep_theirs() {
    let mut f = fixture();
    let (reviewer, security) = (f.reviewer.clone(), f.security.clone());
    f.said(None, "Fix the retry", "ordinary");
    f.said(Some(&reviewer), "Second opinion?", "reviewer-as-guest");
    f.said(Some(&security), "Any leaks?", "security");

    let id = f.begin();
    let request = f.request(&id, "continue", "Take over.");
    let claimed = f.workspace.claim_chat_handover(&request).unwrap();
    let message = claimed.message_id.unwrap();
    assert_eq!(
        f.workspace.chat(&f.chat).unwrap().native_session_id,
        None,
        "the destination opens a session of its own"
    );
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![identified("reviewer-new"), acknowledged("opening")]);

    let session = |f: &mut Fixture, participant: Option<&str>| {
        f.workspace
            .set_chat_participant(&f.chat, participant)
            .unwrap();
        f.workspace.chat(&f.chat).unwrap().native_session_id
    };
    assert_eq!(
        session(&mut f, Some(&reviewer)).as_deref(),
        Some("reviewer-new")
    );
    assert_eq!(
        session(&mut f, Some(&security)).as_deref(),
        Some("security")
    );
    assert_eq!(session(&mut f, None), None);
}

#[test]
fn the_queue_stays_paused_only_while_something_waits_in_it() {
    for waiting in [false, true] {
        let mut f = fixture();
        let chat = f.chat.clone();
        if waiting {
            f.workspace
                .save_chat_input(Some("later"), &chat, "publish")
                .unwrap();
        }
        let (id, _) = f.sent();

        f.observe(vec![acknowledged("opening")]);

        assert_eq!(f.phase(&id), HandoverPhase::Accepted);
        assert_eq!(f.workspace.chat(&chat).unwrap().queue_paused, waiting);
    }
}

#[test]
fn trash_and_restore_give_a_claimed_chat_back_to_its_source() {
    for dispatched in [false, true] {
        let mut f = fixture();
        f.said(None, "Fix the retry", "ordinary");
        let id = f.begin();
        let request = f.request(&id, "continue", "Take over.");
        let message = f
            .workspace
            .claim_chat_handover(&request)
            .unwrap()
            .message_id
            .unwrap();
        if dispatched {
            f.workspace
                .record_chat_dispatch(
                    &f.chat,
                    &message,
                    "opening",
                    ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                    None,
                )
                .unwrap();
        }
        let backup = f.dir.path().join("backup.sqlite3");
        f.workspace.backup(&backup).unwrap();
        let target = f.dir.path().join("restored.sqlite3");
        Workspace::restore(&target, &backup).unwrap();
        let restored = Workspace::open(&target).unwrap();

        f.workspace.set_chat_trashed(&f.chat, true).unwrap();

        for workspace in [&restored, &f.workspace] {
            assert_eq!(workspace.open_chat_handover(&f.chat).unwrap(), None);
            assert_eq!(workspace.chat_participant(&f.chat).unwrap(), None);
            let chat = workspace.chat(&f.chat).unwrap();
            assert_eq!(chat.native_session_id.as_deref(), Some("ordinary"));
            assert!(
                workspace.chat_queue(&f.chat).unwrap().is_empty(),
                "words meant for the destination are never sent to the source"
            );
        }
    }
}

#[test]
fn a_handoff_is_blocked_while_something_is_still_open() {
    let mut f = fixture();
    let to = HandoverTo {
        agent_id: Some(f.reviewer.clone()),
        ..HandoverTo::default()
    };
    let blocker = |f: &Fixture, to: &HandoverTo| {
        f.workspace
            .chat_handover_blocker(&f.chat, to)
            .unwrap()
            .map(|blocker| blocker.code)
    };
    assert_eq!(blocker(&f, &to), None);

    let chat = f.chat.clone();
    let waiting = f
        .workspace
        .save_chat_input(Some("later"), &chat, "publish")
        .unwrap();
    assert_eq!(blocker(&f, &to), Some(HandoverBlockerCode::QueuedMessages));
    f.workspace
        .record_chat_submission(&chat, &waiting.id, "a", ChatSubmissionIntent::NewTurn)
        .unwrap();
    assert_eq!(blocker(&f, &to), Some(HandoverBlockerCode::TurnRunning));
    f.observe(vec![acknowledged("a"), started("t")]);
    assert_eq!(blocker(&f, &to), Some(HandoverBlockerCode::TurnRunning));
    f.observe(vec![ended("t")]);

    let gone = HandoverTo {
        agent_id: Some("missing".into()),
        ..HandoverTo::default()
    };
    assert_eq!(
        blocker(&f, &gone),
        Some(HandoverBlockerCode::AgentUnavailable)
    );
    let elsewhere = HandoverTo {
        harness: Some("codex".into()),
        ..to.clone()
    };
    assert_eq!(
        blocker(&f, &elsewhere),
        Some(HandoverBlockerCode::OtherHarness)
    );
    f.sent();
    assert_eq!(blocker(&f, &to), Some(HandoverBlockerCode::Pending));
    f.observe(vec![acknowledged("opening")]);
    assert_eq!(blocker(&f, &to), Some(HandoverBlockerCode::SameAgent));
}
