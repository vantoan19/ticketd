//! Participants' native sessions, context receipts and the settled result of an input.
#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.
use ticketd_core::{
    AddressedInput, ChatMessage, ChatObservation, ChatOwner, ChatSessionOrigin, ChatSettledResult,
    ChatSubmissionIntent, ChatToolState, ChatTurnState, ContextSection, ContextSectionKind,
    NewChat, SessionModel, Workspace,
};

struct Fixture {
    _dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/here".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    Fixture {
        _dir: dir,
        workspace,
        chat,
    }
}

impl Fixture {
    fn observe(&mut self, observations: Vec<ChatObservation>) {
        self.workspace
            .record_chat_observations(&self.chat, observations)
            .unwrap();
    }

    fn native(&self) -> Option<String> {
        self.workspace.chat(&self.chat).unwrap().native_session_id
    }

    fn session(&mut self, native: &str) {
        self.workspace
            .record_chat_session(&self.chat, native, ChatSessionOrigin::New)
            .unwrap();
    }

    fn send(&mut self, text: &str, attempt: &str) -> ChatMessage {
        let message = self
            .workspace
            .save_chat_input(None, &self.chat, text)
            .unwrap();
        self.workspace
            .record_chat_submission(
                &self.chat,
                &message.id,
                attempt,
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap()
    }

    fn settled(&self, message: &ChatMessage) -> ChatSettledResult {
        self.workspace
            .chat_settled_result(&self.chat, &message.id)
            .unwrap()
    }
}

fn started(attempt: &str, turn: &str) -> Vec<ChatObservation> {
    vec![
        ChatObservation::TurnStarted {
            turn_id: turn.into(),
            native_turn_id: None,
            origin: None,
            harness: None,
            native_session_id: None,
        },
        ChatObservation::SubmissionProcessing {
            attempt_id: attempt.into(),
            turn_id: turn.into(),
        },
    ]
}

fn said(turn: &str, id: &str, text: &str) -> ChatObservation {
    ChatObservation::AssistantText {
        message_id: id.into(),
        turn_id: Some(turn.into()),
        owner: ChatOwner::Main,
        text: text.into(),
        complete: true,
    }
}

fn step(turn: &str, id: &str, name: &str) -> ChatObservation {
    ChatObservation::Tool {
        tool_id: id.into(),
        turn_id: Some(turn.into()),
        owner: ChatOwner::Main,
        name: name.into(),
        input: String::new(),
        state: ChatToolState::Completed,
        output: None,
    }
}

fn ended(turn: &str, state: ChatTurnState) -> ChatObservation {
    ChatObservation::TurnEnded {
        turn_id: turn.into(),
        state,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: None,
    }
}

#[test]
fn each_participant_resumes_its_own_session_and_the_ordinary_one_is_kept() {
    let mut f = fixture();
    f.session("ordinary-1");

    assert!(
        f.workspace
            .set_chat_participant(&f.chat, Some("a"))
            .unwrap()
    );
    assert_eq!(f.native(), None);
    f.session("agent-a-1");
    assert_eq!(f.native().as_deref(), Some("agent-a-1"));

    f.workspace
        .set_chat_participant(&f.chat, Some("b"))
        .unwrap();
    assert_eq!(f.native(), None);
    f.workspace.set_chat_participant(&f.chat, None).unwrap();
    assert_eq!(f.native().as_deref(), Some("ordinary-1"));
    f.workspace
        .set_chat_participant(&f.chat, Some("a"))
        .unwrap();
    assert_eq!(f.native().as_deref(), Some("agent-a-1"));
    assert!(
        !f.workspace
            .set_chat_participant(&f.chat, Some("a"))
            .unwrap()
    );
}

#[test]
fn receipts_name_section_versions_without_their_content() {
    let mut f = fixture();
    let message = f.send("Can it charge twice?", "attempt-1");
    let input = AddressedInput {
        retire_session: false,
        model: SessionModel::Chat,
        participant: Some("a".into()),
        sections: vec![ContextSection {
            id: "agent:a:defaults".into(),
            version: "3".into(),
            kind: ContextSectionKind::AgentDefaults,
            body: "secret body".into(),
        }],
    };
    for _ in 0..2 {
        f.workspace
            .record_chat_context_receipt(&f.chat, "attempt-1", Some("native-1"), &input)
            .unwrap();
    }

    let receipts = f.workspace.chat_context_receipts(&f.chat).unwrap();
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    assert_eq!(receipts[0].section_id, "agent:a:defaults");
    assert_eq!(receipts[0].version, "3");
    assert_eq!(receipts[0].native_session_id.as_deref(), Some("native-1"));
    assert!(!format!("{receipts:?}").contains("secret body"));
    let _ = message;
}

#[test]
fn an_answer_is_the_words_after_the_last_step_of_a_completed_turn() {
    let mut f = fixture();
    let message = f.send("question", "attempt-1");
    assert_eq!(f.settled(&message), ChatSettledResult::Waiting);
    f.observe(vec![ChatObservation::SubmissionUncertain {
        attempt_id: "attempt-1".into(),
        detail: None,
    }]);
    assert_eq!(f.settled(&message), ChatSettledResult::Unconfirmed);

    f.observe(started("attempt-1", "turn-1"));
    f.observe(vec![
        said("turn-1", "m-1", "Let me look."),
        step("turn-1", "tool-1", "Read"),
    ]);
    assert_eq!(f.settled(&message), ChatSettledResult::Waiting);
    f.observe(vec![
        said("turn-1", "m-2", "Yes, without an idempotency key."),
        step("turn-1", "files-1", "ticketd files"),
        ended("turn-1", ChatTurnState::Completed),
    ]);

    assert_eq!(
        f.settled(&message),
        ChatSettledResult::Answered {
            turn_id: "turn-1".into(),
            message_id: "m-2".into(),
            text: "Yes, without an idempotency key.".into(),
            inputs: vec![message.id.clone()],
        }
    );
}

#[test]
fn a_turn_that_ends_on_a_step_or_fails_has_no_established_answer() {
    for (state, observations) in [
        (
            ChatTurnState::Completed,
            vec![
                said("turn-1", "m-1", "Checking."),
                step("turn-1", "t", "Bash"),
            ],
        ),
        (
            ChatTurnState::Failed,
            vec![said("turn-1", "m-1", "Partial answer")],
        ),
    ] {
        let mut f = fixture();
        let message = f.send("question", "attempt-1");
        f.observe(started("attempt-1", "turn-1"));
        f.observe(observations);
        f.observe(vec![ended("turn-1", state)]);
        assert_eq!(
            f.settled(&message),
            ChatSettledResult::Unanswered {
                turn_id: "turn-1".into(),
                state,
            }
        );
    }
}
