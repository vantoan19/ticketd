#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Addressing a saved Agent from an ordinary Chat: the recipient is fixed with the
//! input, gets only their own context and session, and is never replaced by another.

use ticketd_core::{
    AddressedInput, Addressing, AgentChanges, ChatLink, ChatLinkKind, ChatSubmissionIntent,
    ContextSectionKind, Error, MemoryScope, NewAgentMemory, NewChat, Workspace,
};

struct Fixture {
    _dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
    reviewer: String,
    payments: String,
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
    let mut agent = |name: &str, instructions: &str| {
        workspace
            .create_agent(AgentChanges {
                name: Some(name.into()),
                instructions: Some(instructions.into()),
                runs_with: Some(ticketd_core::RunsWith {
                    harness: ticketd_core::AgentHarness::Codex,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id
    };
    let reviewer = agent("Reviewer", "Find double charges.");
    let payments = agent("Payments", "Know the ledger.");
    Fixture {
        _dir: dir,
        workspace,
        chat,
        reviewer,
        payments,
    }
}

impl Fixture {
    /// What a send does: fix the recipient, then save the input under the same ID.
    fn queue(&mut self, request: &str, agent: Option<&str>, text: &str) -> String {
        if let Some(agent) = agent {
            self.workspace
                .address_chat_agent(request, &self.chat, agent)
                .unwrap();
        }
        self.workspace
            .save_chat_input(Some(request), &self.chat, text)
            .unwrap()
            .id
    }

    fn addressing(&self, message: &str) -> Addressing {
        self.workspace
            .address_chat_input(&self.chat, message)
            .unwrap()
    }

    fn addressed(&self, message: &str) -> AddressedInput {
        match self.addressing(message) {
            Addressing::Addressed(input) => input,
            other => panic!("expected an addressed input, got {other:?}"),
        }
    }

    fn told(&self, message: &str) -> String {
        self.addressed(message)
            .sections
            .iter()
            .map(|section| section.body.as_str())
            .collect()
    }
}

#[test]
fn each_queued_input_keeps_its_own_recipient_and_only_their_defaults() {
    let mut f = fixture();
    let (reviewer, payments) = (f.reviewer.clone(), f.payments.clone());
    let plain = f.queue("one", None, "plain");
    let first = f.queue("two", Some(&reviewer), "check this");
    let second = f.queue("three", Some(&payments), "and this");

    assert_eq!(f.addressing(&plain), Addressing::Ordinary);
    assert_eq!(f.addressed(&first).participant.as_ref(), Some(&reviewer));
    assert!(f.told(&first).contains("Find double charges."));
    assert!(!f.told(&first).contains("ledger"));
    assert_eq!(f.addressed(&second).participant.as_ref(), Some(&payments));
    assert!(!f.told(&second).contains("double"));

    let attributed: Vec<(String, String)> = f
        .workspace
        .chat_agent_inputs(&f.chat)
        .unwrap()
        .into_iter()
        .map(|input| (input.message_id, input.agent_name))
        .collect();
    assert_eq!(
        attributed,
        [(first, "Reviewer".into()), (second, "Payments".into())]
    );
}

#[test]
fn a_replayed_send_keeps_the_first_recipient() {
    let mut f = fixture();
    let (reviewer, payments) = (f.reviewer.clone(), f.payments.clone());
    let message = f.queue("one", Some(&reviewer), "check this");

    f.workspace
        .address_chat_agent("one", &f.chat, &reviewer)
        .unwrap();
    assert!(matches!(
        f.workspace.address_chat_agent("one", &f.chat, &payments),
        Err(Error::RequestConflict(_))
    ));
    assert_eq!(f.addressed(&message).participant.as_ref(), Some(&reviewer));
}

#[test]
fn a_removed_agent_holds_their_input_and_keeps_their_name_on_it() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let message = f.queue("one", Some(&reviewer), "check this");

    f.workspace.delete_automation_agent(&reviewer).unwrap();

    assert!(
        matches!(f.addressing(&message), Addressing::Held { reason } if reason.contains("Reviewer"))
    );
    assert_eq!(
        f.workspace.chat_agent_inputs(&f.chat).unwrap()[0].agent_name,
        "Reviewer"
    );
}

#[test]
fn an_agent_on_another_app_is_refused_rather_than_answered_by_this_one() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let message = f.queue("one", Some(&reviewer), "check this");
    f.workspace
        .update_agent(
            &reviewer,
            AgentChanges {
                runs_with: Some(ticketd_core::RunsWith {
                    harness: ticketd_core::AgentHarness::ClaudeCode,
                    model: None,
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();

    assert!(
        matches!(f.addressing(&message), Addressing::Held { reason } if reason.contains("claude"))
    );
    assert!(
        f.workspace
            .address_chat_agent("two", &f.chat, &reviewer)
            .is_err()
    );
}

#[test]
fn a_session_is_left_when_the_chat_moves_to_another_project_and_resumed_on_return() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let message = f.queue("one", Some(&reviewer), "check this");
    let before = f.addressed(&message).participant.unwrap();

    let project = f
        .workspace
        .create_project("Mori", f._dir.path().to_str().unwrap())
        .unwrap()
        .id;
    f.workspace
        .add_chat_links(
            &f.chat,
            &[ChatLink {
                kind: ChatLinkKind::Project,
                id: project,
            }],
        )
        .unwrap();
    let after = f.addressed(&message).participant.unwrap();

    assert_ne!(after, before, "the earlier session saw another Project");
    assert!(after.starts_with(&reviewer), "{after}");
}

#[test]
fn a_chat_offers_the_agents_that_run_on_its_app() {
    let mut f = fixture();
    let claude = f
        .workspace
        .create_agent(AgentChanges {
            name: Some("Writer".into()),
            runs_with: Some(ticketd_core::RunsWith {
                harness: ticketd_core::AgentHarness::ClaudeCode,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .name;
    f.workspace
        .set_agent_home(&f.payments, &f.chat, None)
        .unwrap();

    let offered: Vec<String> = f
        .workspace
        .chat_agents(&f.chat)
        .unwrap()
        .choices
        .into_iter()
        .map(|choice| choice.name)
        .collect();

    assert_eq!(
        offered,
        ["Reviewer"],
        "not {claude}, nor this Home's own Agent"
    );
}

#[test]
fn a_guest_gets_only_their_own_memories_and_a_new_session_once_one_is_forgotten() {
    let mut f = fixture();
    let (reviewer, payments) = (f.reviewer.clone(), f.payments.clone());
    let mut teach = |agent: &str, text: &str| {
        f.workspace
            .save_agent_memory(
                agent,
                NewAgentMemory {
                    text: text.into(),
                    scope: MemoryScope::AllProjects,
                    source: None,
                },
            )
            .unwrap()
            .id
    };
    let memory = teach(&reviewer, "Refunds need two approvals.");
    teach(&payments, "Refunds settle overnight.");
    let facts = |input: &AddressedInput| -> Vec<String> {
        input
            .sections
            .iter()
            .filter(|section| section.kind == ContextSectionKind::Memory)
            .map(|section| section.body.clone())
            .collect()
    };

    let first = f.queue("one", Some(&reviewer), "How do refunds work?");
    let input = f.addressed(&first);
    assert_eq!(facts(&input), ["Refunds need two approvals."]);
    assert!(!input.retire_session);
    f.workspace
        .record_chat_submission(&f.chat, &first, "a1", ChatSubmissionIntent::NewTurn)
        .unwrap();
    f.workspace
        .record_chat_context_receipt(&f.chat, "a1", None, &input)
        .unwrap();

    f.workspace.forget_agent_memory(&memory).unwrap();
    let second = f.queue("two", Some(&reviewer), "And refunds now?");
    let input = f.addressed(&second);
    assert!(facts(&input).is_empty());
    assert!(input.retire_session);
    let other = f.queue("three", Some(&payments), "And refunds for you?");
    assert!(!f.addressed(&other).retire_session);
}

#[test]
fn a_chat_is_found_under_every_guest_it_was_addressed_to() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    // Saved for Reviewer and not yet sent; Payments answered in a Project's session.
    f.queue("request-1", Some(&reviewer), "Review this.");
    let chat = f.chat.clone();
    let session = format!("{}/project:p1", f.payments);
    f.workspace
        .set_chat_participant(&chat, Some(&session))
        .unwrap();

    let listed: Vec<(String, Vec<String>)> = f
        .workspace
        .agent_chats()
        .unwrap()
        .into_iter()
        .map(|entry| (entry.agent_id, entry.chat_ids))
        .collect();

    for agent in [&f.reviewer, &f.payments] {
        assert!(
            listed.contains(&(agent.clone(), vec![chat.clone()])),
            "{listed:?}"
        );
    }
}

impl Fixture {
    fn teach(&mut self, agent: &str, text: &str) -> String {
        let id = self
            .workspace
            .save_agent_memory(
                agent,
                NewAgentMemory {
                    text: text.into(),
                    scope: MemoryScope::AllProjects,
                    source: None,
                },
            )
            .unwrap()
            .id;
        format!("memory:{id}")
    }

    fn preview(
        &self,
        chat: &str,
        agent: Option<&str>,
        text: &str,
        excluded: &[String],
    ) -> Vec<ticketd_core::ContextSection> {
        self.workspace
            .preview_chat_input_context(chat, agent, text, &[], excluded)
            .unwrap()
    }

    /// A send that leaves `excluded` out of this one message.
    fn skipping(&mut self, request: &str, agent: Option<&str>, excluded: &[String]) -> String {
        self.workspace
            .prepare_chat_input(request, &self.chat, agent, excluded)
            .unwrap();
        self.workspace
            .save_chat_input(Some(request), &self.chat, "How do refunds work?")
            .unwrap()
            .id
    }

    fn delivered(&mut self, message: &str, attempt: &str) -> AddressedInput {
        let input = self.addressed(message);
        self.workspace
            .record_chat_submission(&self.chat, message, attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.workspace
            .record_chat_context_receipt(&self.chat, attempt, None, &input)
            .unwrap();
        input
    }
}

fn holds(input: &AddressedInput, id: &str) -> bool {
    input.sections.iter().any(|section| section.id == id)
}

#[test]
fn a_guest_send_is_what_was_previewed_and_leaves_out_what_was_skipped() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let memory = f.teach(&reviewer, "Refunds need two approvals.");
    let chat = f.chat.clone();

    let preview = f.preview(&chat, Some(&reviewer), "How do refunds work?", &[]);
    let first = f.skipping("one", Some(&reviewer), &[]);
    let sent = f.delivered(&first, "a1");
    assert_eq!(sent.sections, preview);
    assert!(holds(&sent, &memory));

    let skipped = [memory.clone()];
    let preview = f.preview(&chat, Some(&reviewer), "How do refunds work?", &skipped);
    let second = f.skipping("two", Some(&reviewer), &skipped);
    let sent = f.addressed(&second);
    assert_eq!(sent.sections, preview);
    assert!(!holds(&sent, &memory));
    assert!(sent.retire_session, "the session already holds it");

    // The skip was for that one message.
    let third = f.skipping("three", Some(&reviewer), &[]);
    assert!(holds(&f.addressed(&third), &memory));
    assert!(matches!(
        f.workspace
            .prepare_chat_input("two", &chat, Some(&reviewer), &[]),
        Err(Error::RequestConflict(_))
    ));
}

#[test]
fn a_home_chat_send_is_what_was_previewed_and_leaves_out_what_was_skipped() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let memory = f.teach(&reviewer, "Refunds need two approvals.");
    let chat = f.chat.clone();
    f.workspace.set_agent_home(&reviewer, &chat, None).unwrap();
    // The Home's defaults travel with the Turn rather than with the input.
    let turn = f.workspace.agent_turn_context(&chat).unwrap().unwrap();

    for excluded in [Vec::new(), vec![memory.clone()]] {
        let preview = f.preview(&chat, None, "How do refunds work?", &excluded);
        let message = f.skipping(&format!("home-{}", excluded.len()), None, &excluded);
        let sent = f.delivered(&message, &format!("a{}", excluded.len()));

        assert_eq!(preview[0].kind, ContextSectionKind::AgentDefaults);
        assert!(preview[0].body.contains("Find double charges."));
        assert!(turn.contains("Find double charges."));
        assert_eq!(sent.sections, preview[1..]);
        assert_eq!(holds(&sent, &memory), excluded.is_empty());
        assert_eq!(sent.retire_session, !excluded.is_empty());
    }
}

#[test]
fn the_first_words_of_a_home_chat_can_be_previewed_before_it_exists() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    f.teach(&reviewer, "Refunds need two approvals.");

    let preview = f
        .workspace
        .preview_new_home_context(
            &reviewer,
            "codex",
            None,
            None,
            &[],
            "How do refunds work?",
            &[],
        )
        .unwrap();
    let chat = f.chat.clone();
    f.workspace.set_agent_home(&reviewer, &chat, None).unwrap();
    let message = f.skipping("first", None, &[]);

    assert_eq!(f.addressed(&message).sections, preview[1..]);
}

#[test]
fn an_ordinary_chat_previews_nothing_and_says_who_answers_only_where_someone_does() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let chat = f.chat.clone();

    assert!(f.preview(&chat, None, "refunds", &[]).is_empty());
    assert_eq!(f.workspace.chat_agents(&chat).unwrap().answering, None);

    f.workspace.set_agent_home(&reviewer, &chat, None).unwrap();
    let answering = f.workspace.chat_agents(&chat).unwrap().answering.unwrap();
    assert_eq!(answering.id, reviewer);
}

#[test]
fn a_queued_input_says_what_it_skips() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let memory = f.teach(&reviewer, "Refunds need two approvals.");
    let message = f.skipping("one", Some(&reviewer), std::slice::from_ref(&memory));

    let skipped = f.workspace.chat_agents(&f.chat).unwrap().skipped;

    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].message_id, message);
    assert_eq!(skipped[0].excluded, [memory]);
}

#[test]
fn an_agent_on_another_app_is_listed_with_why_it_cannot_be_asked() {
    let mut f = fixture();
    f.workspace
        .create_agent(AgentChanges {
            name: Some("Writer".into()),
            runs_with: Some(ticketd_core::RunsWith {
                harness: ticketd_core::AgentHarness::ClaudeCode,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap();

    let agents = f.workspace.chat_agents(&f.chat).unwrap();

    assert!(agents.choices.iter().all(|choice| choice.name != "Writer"));
    let [writer] = &agents.elsewhere[..] else {
        panic!("expected one, got {:?}", agents.elsewhere);
    };
    assert_eq!(writer.name, "Writer");
    assert!(writer.reason.contains("claude"), "{}", writer.reason);
}

#[test]
fn a_removed_queued_input_still_says_who_it_was_for_and_what_it_skipped() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let memory = f.teach(&reviewer, "Refunds need two approvals.");
    let message = f.skipping("one", Some(&reviewer), std::slice::from_ref(&memory));

    f.workspace.withdraw_chat_input(&f.chat, &message).unwrap();

    let agents = f.workspace.chat_agents(&f.chat).unwrap();
    assert_eq!(agents.inputs[0].message_id, message);
    assert_eq!(agents.skipped[0].message_id, message);
}

#[test]
fn a_restored_chat_starts_its_agents_in_new_sessions() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let message = f.queue("one", Some(&reviewer), "check this");
    f.workspace
        .set_chat_participant(&f.chat, Some(&reviewer))
        .unwrap();
    f.workspace
        .record_chat_observations(
            &f.chat,
            vec![ticketd_core::ChatObservation::SessionIdentified {
                native_session_id: "native-1".into(),
                origin: ticketd_core::ChatSessionOrigin::New,
                harness: None,
                turns: Vec::new(),
            }],
        )
        .unwrap();
    assert!(!f.delivered(&message, "a1").retire_session);

    let backup = f._dir.path().join("backup.sqlite3");
    let path = f._dir.path().join("workspace.sqlite3");
    f.workspace.backup(&backup).unwrap();
    f.workspace = Workspace::open(f._dir.path().join("other.sqlite3")).unwrap();
    Workspace::restore(&path, &backup).unwrap();
    f.workspace = Workspace::open(&path).unwrap();

    let next = f.queue("two", Some(&reviewer), "and this");
    assert!(f.addressed(&next).retire_session);
    f.workspace
        .retire_chat_participant_session(&f.chat, &reviewer)
        .unwrap();
    assert!(!f.addressed(&next).retire_session, "once");
}
