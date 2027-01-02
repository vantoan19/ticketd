#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Continuing a Chat with an Agent on another Chat app: a new Chat that names the
//! earlier one, carries only what was visibly said, and leaves the earlier one alone.

use ticketd_core::{
    AddressedInput, Addressing, AgentChanges, AgentHarness, ChatObservation, ChatOwner,
    ChatSubmissionIntent, ChatTurnState, Error, NewChat, RunsWith, Workspace,
};

struct Fixture {
    _dir: tempfile::TempDir,
    workspace: Workspace,
    earlier: String,
    writer: String,
}

fn chat(workspace: &mut Workspace, harness: &str) -> String {
    workspace
        .create_chat(
            None,
            NewChat {
                title: Some(format!("On {harness}")),
                harness: harness.into(),
                execution_folder: "/work/here".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let earlier = chat(&mut workspace, "codex");
    let writer = workspace
        .create_agent(AgentChanges {
            name: Some("Writer".into()),
            instructions: Some("Write plainly.".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::ClaudeCode,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    Fixture {
        _dir: dir,
        workspace,
        earlier,
        writer,
    }
}

impl Fixture {
    /// One finished exchange in the earlier Chat.
    fn said(&mut self, question: &str, answer: &str) {
        let chat = self.earlier.clone();
        let message = self
            .workspace
            .save_chat_input(Some("asked"), &chat, question)
            .unwrap();
        self.workspace
            .record_chat_submission(&chat, &message.id, "attempt", ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.workspace
            .record_chat_observations(
                &chat,
                vec![
                    ChatObservation::TurnStarted {
                        turn_id: "turn".into(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::SubmissionProcessing {
                        attempt_id: "attempt".into(),
                        turn_id: "turn".into(),
                    },
                    ChatObservation::AssistantText {
                        message_id: "answer".into(),
                        turn_id: Some("turn".into()),
                        owner: ChatOwner::Main,
                        text: answer.into(),
                        complete: true,
                    },
                    ChatObservation::TurnEnded {
                        turn_id: "turn".into(),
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

    /// What the desktop does with a message that continues the Chat.
    fn continued(&mut self, text: &str, excluded: &[String]) -> (String, AddressedInput) {
        let new = chat(&mut self.workspace, "claude-code");
        for _retry in 0..2 {
            self.workspace
                .begin_chat_follow_up("first", &new, &self.earlier, Some(&self.writer), excluded)
                .unwrap();
        }
        let input = self.sent(&new, Some("first"), text);
        (new, input)
    }

    fn sent(&mut self, chat: &str, request: Option<&str>, text: &str) -> AddressedInput {
        let message = self.workspace.save_chat_input(request, chat, text).unwrap();
        match self.workspace.address_chat_input(chat, &message.id) {
            Ok(Addressing::Addressed(input)) => input,
            other => panic!("expected an addressed input, got {other:?}"),
        }
    }

    fn preview(&self, text: &str, excluded: &[String]) -> Vec<ticketd_core::ContextSection> {
        self.workspace
            .preview_chat_follow_up(&self.earlier, &self.writer, text, &[], excluded)
            .unwrap()
    }
}

#[test]
fn the_first_message_carries_the_visible_chat_as_previewed_and_later_ones_do_not() {
    let mut f = fixture();
    f.said("Can it charge twice?", "Yes, after a timeout.");
    f.workspace
        .save_chat_input(Some("waiting"), &f.earlier.clone(), "Not sent yet")
        .unwrap();
    let preview = f.preview("Word it for me", &[]);

    let (new, first) = f.continued("Word it for me", &[]);

    assert_eq!(first.sections, preview);
    let carried = &first
        .sections
        .iter()
        .find(|section| section.id == format!("chat:{}:earlier", f.earlier))
        .unwrap()
        .body;
    assert!(carried.contains("The person:\n> Can it charge twice?"));
    assert!(carried.contains("> Yes, after a timeout."));
    assert!(!carried.contains("Not sent yet"));

    // Words with no recipient still go to the Agent the Chat was started for.
    let later = f.sent(&new, None, "Shorter");
    assert_eq!(later.participant, first.participant);
    assert!(
        later
            .sections
            .iter()
            .all(|section| !section.id.starts_with("chat:"))
    );
    assert_eq!(
        f.workspace
            .chat_agents(&new)
            .unwrap()
            .answering
            .unwrap()
            .name,
        "Writer"
    );
}

#[test]
fn the_earlier_chat_can_be_left_out() {
    let mut f = fixture();
    f.said("Can it charge twice?", "Yes, after a timeout.");
    let skipped = [format!("chat:{}:earlier", f.earlier)];
    let preview = f.preview("Start fresh", &skipped);

    let (_, first) = f.continued("Start fresh", &skipped);

    assert_eq!(first.sections, preview);
    assert!(
        first
            .sections
            .iter()
            .all(|section| !section.body.contains("timeout"))
    );
}

#[test]
fn both_chats_name_each_other_and_a_different_follow_up_is_refused() {
    let mut f = fixture();
    let (new, _) = f.continued("Word it for me", &[]);

    let after = f.workspace.chat_agents(&new).unwrap().follows.unwrap();
    assert_eq!(
        (after.chat_id, after.agent_name),
        (f.earlier.clone(), "Writer".into())
    );
    let followed_by = f.workspace.chat_agents(&f.earlier).unwrap().followed_by;
    assert_eq!(followed_by.len(), 1);
    assert_eq!(followed_by[0].chat_id, new);

    assert!(matches!(
        f.workspace
            .begin_chat_follow_up("other", &new, &f.earlier, Some(&f.writer), &[]),
        Err(Error::RequestConflict(_))
    ));
}
