#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Continuing a handover: who is responsible, what is sent, and what each piece of
//! delivery evidence does to the Chat.

use rusqlite::{Connection, params};
use ticketd_core::{
    AddressedInput, Addressing, AgentChanges, AgentHarness, BeginHandover, BriefEdit, ChatCatchUp,
    ChatDispatch, ChatItem, ChatLink, ChatLinkKind, ChatObservation, ChatOwner, ChatRecord,
    ChatSessionOrigin, ChatSubmissionIntent, ChatTurnState, ContinueHandover, DocumentPatch, Error,
    HandoverBlockerCode, HandoverPhase, HandoverTiming, HandoverTo, HandoverWait, NewAdvice,
    NewBranchChat, NewChat, RunsWith, TicketPatch, TicketWorkAction, Workspace, WriteRequest,
};

pub(crate) struct Fixture {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) workspace: Workspace,
    pub(crate) chat: String,
    pub(crate) reviewer: String,
    pub(crate) security: String,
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

pub(crate) fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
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
    pub(crate) fn observe(&mut self, observations: Vec<ChatObservation>) {
        self.workspace
            .record_chat_observations(&self.chat, observations)
            .unwrap();
    }

    /// A finished exchange with whoever the words are for, in a session of `session`.
    pub(crate) fn said(&mut self, to: Option<&str>, question: &str, session: &str) {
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
            Ok(Addressing::Addressed(input)) => input.participant,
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

    pub(crate) fn begin(&mut self) -> String {
        self.begin_to(self.reviewer.clone())
    }

    fn begin_to(&mut self, agent: String) -> String {
        let id = self
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: self.workspace.chat(&self.chat).unwrap().continue_at,
                request_id: format!("handover-{}-{agent}", self.turns),
                chat_id: self.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(agent),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::Now,
            })
            .unwrap()
            .id;
        self.release(&id);
        id
    }

    /// The source's program is proven gone, which is the host's to find out.
    /// The release a host records once the outgoing side has nothing left.
    fn release(&mut self, handover: &str) {
        self.workspace.record_chat_release(handover).unwrap();
    }

    /// For tests of what arrives late: it moves past records that a real release would
    /// refuse, or would close itself.
    pub(crate) fn released(&self, handover: &str) {
        self.database()
            .execute(
                "UPDATE chat_handovers SET released_at = '2027-01-01T00:00:00Z',
                     phase = CASE phase WHEN 'waiting' THEN 'review' ELSE phase END
                 WHERE id = ?1",
                params![handover],
            )
            .unwrap();
    }

    pub(crate) fn database(&self) -> Connection {
        Connection::open(self.dir.path().join("workspace.sqlite3")).unwrap()
    }

    /// The ticketd command, as the Chat's program runs it.
    fn command(&self) -> Workspace {
        let mut workspace = Workspace::open(self.dir.path().join("workspace.sqlite3")).unwrap();
        workspace.act_for_chat(&self.chat).unwrap();
        workspace
    }

    pub(crate) fn request(
        &mut self,
        handover: &str,
        request: &str,
        text: &str,
    ) -> ContinueHandover {
        let database = self.database();
        claim_of(&mut self.workspace, &database, handover, request, text)
    }

    /// Claimed and recorded as possibly sent, under the attempt `opening`.
    pub(crate) fn sent(&mut self) -> (String, String) {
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

    pub(crate) fn phase(&self, handover: &str) -> HandoverPhase {
        self.workspace.chat_handover(handover).unwrap().phase
    }

    pub(crate) fn owner(&self) -> Option<String> {
        self.workspace
            .chat_owner(&self.chat)
            .unwrap()
            .agent
            .map(|agent| agent.name)
    }

    pub(crate) fn addressed(&mut self, request: &str, text: &str) -> Option<AddressedInput> {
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

    pub(crate) fn history(&self) -> Vec<String> {
        self.workspace
            .chat_snapshot(&self.chat, 100)
            .unwrap()
            .items
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Message(message) => Some(message.text),
                _ => None,
            })
            .collect()
    }
}

/// The claim the host makes of a message with these words: saved as one sent with the
/// hold, agreed to as things are now.
pub(crate) fn claim_of(
    workspace: &mut Workspace,
    database: &Connection,
    handover: &str,
    request: &str,
    text: &str,
) -> ContinueHandover {
    write(database, handover, text);
    workspace
        .hold_chat_handover(handover, HandoverWait::Refused, None)
        .unwrap();
    let shown = workspace.chat_handover(handover).unwrap();
    workspace
        .start_chat_handover_with_access(
            handover,
            shown.wait_revision.as_deref(),
            Default::default(),
        )
        .unwrap();
    let claim = workspace.chat_handover_to_claim(handover).unwrap();
    ContinueHandover {
        handover_id: handover.to_owned(),
        request_id: request.to_owned(),
        text: text.to_owned(),
        ..claim.unwrap_or_default()
    }
}

/// The message saved with a handover, for one that was only held.
pub(crate) fn write(database: &Connection, handover: &str, text: &str) {
    database
        .execute(
            "UPDATE chat_handovers SET draft = ?2 WHERE id = ?1",
            params![handover, text],
        )
        .unwrap();
}

pub(crate) fn identified(session: &str) -> ChatObservation {
    ChatObservation::SessionIdentified {
        native_session_id: session.into(),
        origin: ChatSessionOrigin::New,
        harness: None,
        turns: Vec::new(),
    }
}

pub(crate) fn started(turn: &str) -> ChatObservation {
    ChatObservation::TurnStarted {
        turn_id: turn.into(),
        native_turn_id: None,
        origin: None,
        harness: None,
        native_session_id: None,
    }
}

pub(crate) fn ended(turn: &str) -> ChatObservation {
    ChatObservation::TurnEnded {
        turn_id: turn.into(),
        state: ChatTurnState::Completed,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: None,
    }
}

pub(crate) fn acknowledged(attempt: &str) -> ChatObservation {
    ChatObservation::SubmissionAcknowledged {
        attempt_id: attempt.into(),
    }
}

#[test]
fn the_message_that_opened_a_handoff_cannot_be_edited_into_a_new_chat() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let (_, opening) = f.sent();
    f.observe(vec![
        identified("taken-over"),
        started("opening-turn"),
        ChatObservation::SubmissionProcessing {
            attempt_id: "opening".into(),
            turn_id: "opening-turn".into(),
        },
        ChatObservation::TurnBranchPoint {
            turn_id: "opening-turn".into(),
            branch_point_id: "chain".into(),
        },
        ended("opening-turn"),
    ]);
    f.said(None, "And the tests?", "taken-over");

    let targets = f.workspace.chat_branch_targets(&f.chat).unwrap();
    let editable: Vec<String> = f
        .workspace
        .chat_history(&f.chat, i64::MAX, 100)
        .unwrap()
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) if targets.contains_key(&message.id) => {
                Some(message.text.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(editable, ["Fix the retry", "And the tests?"]);

    let chat = f.chat.clone();
    let refused = f
        .workspace
        .create_chat_for_branch(
            "branch",
            NewBranchChat {
                chat: NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
                source_chat_id: &chat,
                source_message_id: &opening,
                forked_native_session_id: None,
                codex_account: None,
                effective_settings: None,
                worktree_id: None,
            },
        )
        .unwrap_err()
        .to_string();
    assert!(refused.contains("edited into a new Chat"), "{refused}");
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

    let before = f.workspace.chat_snapshot(&f.chat, 1).unwrap().sequence;
    f.observe(vec![acknowledged("opening")]);

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
    // The Chat's row names them too.
    let row = f.workspace.started_chat_agent_name(&f.chat).unwrap();
    assert_eq!(row.as_deref(), Some("Reviewer"));
    // The message and its divider arrive together, for a view that follows the Chat
    // and in the history.
    let ChatCatchUp::Changes { changes, .. } =
        f.workspace.chat_changes(&f.chat, before, 100).unwrap()
    else {
        panic!("expected changes");
    };
    let arrived = changes
        .into_iter()
        .find_map(|change| match change.record {
            ChatRecord::Item(ChatItem::Message(message)) => message.handover,
            _ => None,
        })
        .expect("the message arrives with its divider");
    let snapshot = f.workspace.chat_snapshot(&f.chat, 100).unwrap();
    let divider = snapshot
        .items
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.text == "Check duplicate charges." => {
                message.handover
            }
            _ => None,
        })
        .expect("the history keeps the divider");
    assert_eq!(divider, arrived);
    assert_eq!(divider.from.agent_name, None);
    assert_eq!(divider.to.agent_name.as_deref(), Some("Reviewer"));
    assert!(divider.sections > 0);
    let next = f.addressed("next", "And refunds?").unwrap();
    assert_eq!(next.participant.as_ref(), Some(&f.reviewer));

    let security = f.security.clone();
    f.said(Some(&security), "Any leaks?", "security");
    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
    f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
    let after = f.addressed("after", "Go on").unwrap();
    assert_eq!(after.participant.as_ref(), Some(&f.reviewer));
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
        Err(Error::HandoverWaits {
            why: HandoverWait::Refused,
            ..
        })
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
    assert_eq!(input.participant.as_ref(), Some(&f.reviewer));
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
            cancel_restart: None,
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
    f.release(&id);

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
    let elsewhere = tempfile::tempdir().unwrap();
    f.workspace
        .set_chat_execution_folder(&f.chat, &elsewhere.path().to_string_lossy(), false)
        .unwrap();
    assert!(matches!(
        f.workspace.claim_chat_handover(&stale),
        Err(Error::HandoverWaits {
            why: HandoverWait::Folder,
            ..
        })
    ));

    assert_eq!(f.phase(&id), HandoverPhase::Review);
    assert_eq!(f.workspace.chat_binding(&f.chat).unwrap(), binding);
    assert_eq!(f.history(), history);

    // The host saves the folder wait and choosing the new folder confirms it.
    f.workspace
        .hold_chat_handover(&id, HandoverWait::Folder, None)
        .unwrap();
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
            f.workspace
                .return_chat_handover(&id, HandoverWait::Refused, Some("Too long")),
            Err(Error::Chat(_))
        ),
        "the destination has to be proven gone first"
    );
    f.release(&id);
    let returned = f
        .workspace
        .return_chat_handover(&id, HandoverWait::Refused, Some("Too long"))
        .unwrap();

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
fn accepted_handoffs_retire_older_unbound_sessions_without_closing_the_destination() {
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
    assert_eq!(session(&mut f, Some(&security)), None);
    assert_eq!(session(&mut f, None), None);

    // Handed on again, the Agent that leaves is asked back as a guest.
    f.turns += 1;
    let next = f.begin_to(security.clone());
    let request = f.request(&next, "continue-again", "Take over.");
    let claimed = f.workspace.claim_chat_handover(&request).unwrap();
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &claimed.message_id.unwrap(),
            "second-opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![
        identified("security-new"),
        acknowledged("second-opening"),
    ]);
    assert_eq!(session(&mut f, Some(&reviewer)), None);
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
    assert_eq!(blocker(&f, &to), None, "a Queue can be handed over");
    f.workspace
        .record_chat_submission(&chat, &waiting.id, "a", ChatSubmissionIntent::NewTurn)
        .unwrap();
    f.observe(vec![acknowledged("a"), started("t")]);
    assert_eq!(blocker(&f, &to), None, "it can wait for the Turn");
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
    assert_eq!(blocker(&f, &elsewhere), None);
    f.sent();
    assert_eq!(blocker(&f, &to), Some(HandoverBlockerCode::Pending));
    f.observe(vec![acknowledged("opening")]);
    assert_eq!(blocker(&f, &to), Some(HandoverBlockerCode::SameAgent));
}

/// The restart a handoff keeps, and what a person cancelling it would get back.
#[test]
fn a_restart_is_kept_while_the_message_is_on_its_way_and_dropped_by_acceptance() {
    let restart = (chrono::Utc::now() + chrono::Duration::hours(2))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    for arrives in [false, true] {
        let mut f = fixture();
        f.said(None, "Fix the retry", "ordinary");
        f.workspace
            .set_chat_continue_at(&f.chat, Some(&restart))
            .unwrap();
        let (id, _) = f.sent();
        let kept = f.workspace.chat_handover(&id).unwrap().continue_at;
        assert_eq!(kept.as_deref(), Some(restart.as_str()));

        if arrives {
            f.observe(vec![acknowledged("opening")]);
            assert_eq!(f.workspace.chat_handover(&id).unwrap().continue_at, None);
            assert_eq!(f.workspace.chat(&f.chat).unwrap().continue_at, None);
        } else {
            f.observe(vec![ChatObservation::SubmissionRejected {
                attempt_id: "opening".into(),
                detail: None,
            }]);
            f.release(&id);
            f.workspace
                .return_chat_handover(&id, HandoverWait::Refused, Some("Too long"))
                .unwrap();
            f.workspace.cancel_chat_handover(&id).unwrap();
            let chat = f.workspace.chat(&f.chat).unwrap();
            assert_eq!(chat.continue_at.as_deref(), Some(restart.as_str()));
        }
    }
}

#[test]
fn a_chat_that_cannot_change_hands_says_why() {
    use HandoverBlockerCode as Code;
    let refusal = |f: &Fixture| {
        let to = HandoverTo {
            agent_id: Some(f.reviewer.clone()),
            ..HandoverTo::default()
        };
        let blocker = f.workspace.chat_handover_blocker(&f.chat, &to).unwrap();
        blocker.map(|blocker| (blocker.code, blocker.message.is_empty()))
    };
    let f = fixture();
    f.database()
        .execute(
            "UPDATE chats SET automation_run_id = 'run' WHERE id = ?1",
            [&f.chat],
        )
        .unwrap();
    assert_eq!(refusal(&f), Some((Code::Automation, false)));

    // A scheduled restart is a question the choice asks, not a reason against it.
    let mut f = fixture();
    f.workspace
        .set_chat_continue_at(&f.chat, Some("2099-01-01T00:00:00Z"))
        .unwrap();
    assert_eq!(refusal(&f), None);
}

#[test]
fn a_handoff_leaves_the_work_where_it_is() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let ticket = f.workspace.create_ticket("Retry").unwrap();
    f.workspace
        .assign_agent_to_start(&ticket.reference, &f.security, None)
        .unwrap();
    f.database()
        .execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO chat_links (chat_id, kind, target_id) VALUES ('{0}', 'ticket', '{1}');
             INSERT INTO chat_worktrees (chat_id, worktree_id)
                 VALUES ('{0}', '00000000-0000-4000-8000-000000000001');
             UPDATE chats SET folder_managed = 1, seen_through = 1,
                 read_through_position = 1 WHERE id = '{0}';",
            f.chat, ticket.id
        ))
        .unwrap();
    f.observe(vec![started("working")]);
    f.command()
        .record_ticket_work(
            &ticket.reference,
            TicketWorkAction::Start,
            "Fix the retry",
            None,
        )
        .unwrap();
    f.observe(vec![ended("working")]);
    let kept = |f: &Fixture| -> Vec<String> {
        let chat = &f.chat;
        let database = f.database();
        [
            format!(
                "SELECT json_array(execution_folder, folder_managed, seen_through,
                     read_through, read_through_position, title, muted, archived)
                 FROM chats WHERE id = '{chat}'"
            ),
            format!(
                "SELECT json_group_array(json_array(kind, target_id))
                 FROM chat_links WHERE chat_id = '{chat}'"
            ),
            format!("SELECT worktree_id FROM chat_worktrees WHERE chat_id = '{chat}'"),
        ]
        .iter()
        .map(|sql| database.query_row(sql, [], |row| row.get(0)).unwrap())
        .collect()
    };
    let worked = |f: &Fixture| f.workspace.ticket_work_attempts(&ticket.reference).unwrap();
    // An Automation starts from a logged event, so without a new one none does.
    let events = |f: &Fixture| f.workspace.workspace_event_head().unwrap();
    let (before, attempts, logged) = (kept(&f), worked(&f), events(&f));
    assert_eq!(attempts.len(), 1);
    let placed = f.workspace.show_ticket(&ticket.reference).unwrap();

    f.sent();
    f.observe(vec![acknowledged("opening")]);

    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
    assert_eq!(kept(&f), before);
    assert_eq!(worked(&f), attempts);
    assert_eq!(events(&f), logged);
    let after = f.workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(
        (after.assigned_agent, after.status),
        (placed.assigned_agent, placed.status)
    );
}

#[test]
fn the_guide_and_each_linked_record_are_sections_of_the_review() {
    let mut f = fixture();
    f.workspace
        .write(Some("guide"), WriteRequest::CreateWorkflowGuide)
        .unwrap();
    let ticket = f.workspace.create_ticket("Retry").unwrap();
    f.database()
        .execute(
            "INSERT INTO chat_links (chat_id, kind, target_id) VALUES (?1, 'ticket', ?2)",
            params![f.chat, ticket.id],
        )
        .unwrap();
    let id = f.begin();

    let review = f.workspace.chat_handover_review(&id).unwrap();
    let parts: Vec<&str> = review
        .sections
        .iter()
        .map(|section| section.id.as_str())
        .collect();

    assert!(
        parts.iter().any(|part| part.starts_with("guide:")),
        "{parts:?}"
    );
    let section = format!("chat:{}:record:ticket:{}", f.chat, ticket.id);
    assert!(parts.contains(&section.as_str()), "{parts:?}");
}

/// Which guide a Chat follows was settled by its first message, for every Agent in it.
#[test]
fn every_handoff_sends_the_guide_the_chat_began_with_or_none() {
    const LATER: &str = "Ask before every commit.";
    for began_with_one in [true, false] {
        let mut f = fixture();
        let guide = |f: &mut Fixture| {
            f.workspace
                .write(Some("guide"), WriteRequest::CreateWorkflowGuide)
                .unwrap();
            f.workspace.active_workflow_guide().unwrap().unwrap()
        };
        let original = began_with_one.then(|| guide(&mut f).body);
        f.said(None, "Fix the retry", "ordinary");
        let current = guide(&mut f);
        f.workspace
            .change_document(
                &current.id,
                DocumentPatch {
                    body: Some(LATER.into()),
                    ..DocumentPatch::default()
                },
            )
            .unwrap();

        for agent in [f.reviewer.clone(), f.security.clone()] {
            let id = f.begin_to(agent);
            let review = f.workspace.chat_handover_review(&id).unwrap();
            let sent: Vec<&str> = review
                .sections
                .iter()
                .filter(|section| section.id.starts_with("guide:"))
                .map(|section| section.body.as_str())
                .collect();
            assert_eq!(sent.len(), usize::from(began_with_one));
            if let (Some(original), Some(sent)) = (&original, sent.first()) {
                assert!(sent.contains(original) && !sent.contains(LATER), "{sent}");
            }

            let request = f.request(&id, &id, "Go on.");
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
                    &id,
                    ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                    None,
                )
                .unwrap();
            f.observe(vec![acknowledged(&id)]);
            assert_eq!(f.phase(&id), HandoverPhase::Accepted);
        }
        // What every later session of the Chat is given too.
        let kept = f.workspace.chat_workflow_guide(&f.chat).unwrap();
        assert_eq!(kept.map(|guide| guide.markdown), original);
    }
}

/// Taking a record off a Chat was the person's decision, for every Agent in it.
#[test]
fn a_record_taken_off_the_chat_does_not_come_back_with_a_handoff() {
    let mut f = fixture();
    let [billing, retry] =
        ["Billing", "Retry"].map(|title| f.workspace.create_ticket(title).unwrap());
    let link = |id: &str| ChatLink {
        kind: ChatLinkKind::Ticket,
        id: id.to_owned(),
    };
    for present in [true, false] {
        f.workspace
            .set_chat_link(&f.chat, link(&billing.id), present)
            .unwrap();
    }
    f.said(None, "Fix the retry", "ordinary");

    let (_, opening) = f.sent();
    let Addressing::Addressed(input) = f.workspace.address_chat_input(&f.chat, &opening).unwrap()
    else {
        panic!("the opening is addressed to the destination");
    };
    assert!(!format!("{input:?}").contains("Billing"), "{input:?}");

    // A ticket the new Agent writes to is attached as ever, but not this one.
    f.observe(vec![acknowledged("opening"), started("taken")]);
    let mut command = f.command();
    for ticket in [&billing, &retry] {
        command
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    body: Some("Seen.".into()),
                    ..TicketPatch::default()
                },
            )
            .unwrap();
    }
    let chat = f.workspace.chat(&f.chat).unwrap();
    assert_eq!(chat.links, [link(&retry.id)]);
    let told = f.workspace.chat_records_to_tell(&chat).unwrap();
    assert_eq!(
        told.into_iter().map(|record| record.id).collect::<Vec<_>>(),
        [retry.id]
    );
}

/// The Chat's linked tickets, one of which the person leaves out of the handoff.
fn handed_over_without_one_record(f: &mut Fixture) -> (ChatLink, ChatLink, String) {
    let mut link = |title: &str| {
        let link = ChatLink {
            kind: ChatLinkKind::Ticket,
            id: f.workspace.create_ticket(title).unwrap().id,
        };
        f.workspace
            .set_chat_link(&f.chat, link.clone(), true)
            .unwrap();
        link
    };
    let (kept, left) = (link("Retry"), link("Billing"));
    let id = f.begin();
    let mut request = f.request(&id, "continue", "Check duplicate charges.");
    request.left_out = vec![format!("chat:{}:record:ticket:{}", f.chat, left.id)];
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
    f.observe(vec![acknowledged("opening")]);
    (kept, left, opening)
}

#[test]
fn a_chat_branched_after_a_handoff_takes_no_record_that_was_left_out() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let before = f
        .workspace
        .chat_history(&f.chat, i64::MAX, 100)
        .unwrap()
        .items
        .iter()
        .find_map(|item| match item {
            ChatItem::Message(message) => Some(message.id.clone()),
            _ => None,
        })
        .unwrap();
    let (kept, left, _) = handed_over_without_one_record(&mut f);
    let after = f
        .workspace
        .save_chat_input(Some("after"), &f.chat, "And the tests?")
        .unwrap()
        .id;
    let source = f.workspace.chat(&f.chat).unwrap();

    let carried = |message: &str| f.workspace.chat_links_to_carry(&source, message).unwrap();

    assert_eq!(carried(&after), std::slice::from_ref(&kept));
    // Before the handoff the earlier Agent's session goes on, with all it had.
    assert_eq!(carried(&before), [kept, left]);
}

#[test]
fn an_adviser_asked_after_a_handoff_takes_no_record_that_was_left_out() {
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
    let (kept, _, _) = handed_over_without_one_record(&mut f);
    let reviewer = f.reviewer.clone();
    f.workspace
        .set_chat_participant(&f.chat, Some(&reviewer))
        .unwrap();
    f.observe(vec![
        identified("taken-over"),
        started("asking-turn"),
        ChatObservation::SubmissionProcessing {
            attempt_id: "opening".into(),
            turn_id: "asking-turn".into(),
        },
    ]);
    f.workspace
        .request_advice(NewAdvice {
            request_id: "advice".into(),
            lead_chat_id: f.chat.clone(),
            adviser: f.security.clone(),
            question: "Can a retry charge twice?".into(),
        })
        .unwrap();

    let attempt = f
        .workspace
        .dispatch_advice(0, 1_000_000, |_| false)
        .unwrap()
        .remove(0);

    assert_eq!(f.workspace.chat(&attempt.chat_id).unwrap().links, [kept]);
}

/// The handoff's message is addressed to who was picked, and words that name nobody
/// were for whoever was responsible then, so no answer carries the Harness's name.
#[test]
fn every_message_of_a_handed_over_chat_keeps_the_agent_it_went_to() {
    let mut f = fixture();
    let (security, reviewer) = (f.security.clone(), f.reviewer.clone());
    f.said(Some(&security), "Fix the retry", "security");
    let before = f.workspace.chat_agents(&f.chat).unwrap();
    assert_eq!((before.inputs.len(), before.unaddressed.len()), (1, 0));

    let (_, handed) = f.sent();
    f.observe(vec![
        acknowledged("opening"),
        started("taken-over"),
        ended("taken-over"),
    ]);
    f.said(None, "And the totals?", "reviewer");

    let agents = f.workspace.chat_agents(&f.chat).unwrap();
    assert_eq!(agents.inputs[0].agent_id, security);
    assert_eq!(agents.inputs[1].message_id, handed);
    assert_eq!(agents.inputs[1].agent_id, reviewer);
    assert_eq!(agents.inputs.len(), 2);
    assert_eq!(agents.unaddressed.len(), 1);
    assert_eq!(agents.unaddressed[0].agent_id, reviewer);
    assert_eq!(agents.unaddressed[0].agent_name, "Reviewer");

    // Both took part, and one of them has the Chat now.
    let listed = f.workspace.agent_chats().unwrap();
    for (agent, responsible) in [(&reviewer, vec![f.chat.clone()]), (&security, Vec::new())] {
        let entry = listed
            .iter()
            .find(|entry| &entry.agent_id == agent)
            .unwrap();
        assert_eq!(entry.chat_ids, [f.chat.clone()]);
        assert_eq!(entry.responsible_for, responsible);
    }
}

#[test]
fn a_former_owner_asked_as_a_guest_does_not_supply_default_handoff_context() {
    let mut f = fixture();
    for (index, to) in [f.reviewer.clone(), f.security.clone(), f.reviewer.clone()]
        .into_iter()
        .enumerate()
    {
        let id = f.begin_to(to);
        let attempt = format!("handoff-{index}");
        let request = f.request(&id, &attempt, "Take over the retry work.");
        let opening = f
            .workspace
            .claim_chat_handover(&request)
            .unwrap()
            .message_id
            .unwrap();
        if index == 2 {
            let Addressing::Addressed(input) =
                f.workspace.address_chat_input(&f.chat, &opening).unwrap()
            else {
                panic!("opening is addressed");
            };
            assert!(
                input
                    .sections
                    .iter()
                    .any(|s| s.body.contains("OWNER-MARKER"))
            );
            assert!(
                input
                    .sections
                    .iter()
                    .all(|s| !s.body.contains("GUEST-MARKER"))
            );
        }
        f.workspace
            .record_chat_dispatch(
                &f.chat,
                &opening,
                &attempt,
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        f.observe(vec![acknowledged(&attempt)]);
        match index {
            0 => f.said(None, "EARLIER-OWNER-MARKER", "reviewer"),
            1 => {
                f.said(None, "OWNER-MARKER", "security");
                let former = f.reviewer.clone();
                f.said(Some(&former), "GUEST-MARKER", "guest");
            }
            _ => {
                let next = f.addressed("next", "And the totals?").unwrap();
                assert!(
                    next.sections
                        .iter()
                        .all(|s| !s.body.contains("GUEST-MARKER"))
                );
            }
        }
    }
}
