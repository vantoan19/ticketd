#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! An Agent on another Harness than its own: the Agent that is responsible goes on with
//! the Harness the person picked, in that Chat only. Everybody else needs their own.

use ticketd_core::{
    AddressedInput, Addressing, AgentChanges, AgentHarness, BeginHandover, ChatDispatch,
    ChatHandover, ChatItem, ChatSubmissionIntent, Error, HandoverBlockerCode, HandoverDivider,
    HandoverTiming, HandoverTo, NewChat, RunsWith, SessionModel, Workspace,
};

use crate::agents::scheduled;
use crate::chat_handover_continue::{Fixture, acknowledged, ended, fixture, identified, started};

/// `fixture`'s Chat runs on Claude Code. Builder's own Harness is Codex.
struct Team {
    f: Fixture,
    builder: String,
    reviewer: String,
    moves: u32,
}

fn runs(harness: AgentHarness, model: &str) -> AgentChanges {
    AgentChanges {
        runs_with: Some(RunsWith {
            harness,
            model: Some(model.into()),
        }),
        ..AgentChanges::default()
    }
}

fn antigravity() -> AgentHarness {
    String::from("antigravity").try_into().unwrap()
}

fn team() -> Team {
    let mut f = fixture();
    let builder = f
        .workspace
        .create_agent(AgentChanges {
            name: Some("Builder".into()),
            instructions: Some("Build carefully.".into()),
            ..runs(AgentHarness::Codex, "codex-model")
        })
        .unwrap()
        .agent
        .id;
    let reviewer = f.reviewer.clone();
    f.workspace
        .update_agent(&reviewer, runs(AgentHarness::ClaudeCode, "claude-model"))
        .unwrap();
    f.said(None, "Fix the retry", "ordinary");
    Team {
        f,
        builder,
        reviewer,
        moves: 0,
    }
}

fn to(agent: &str, harness: Option<&str>) -> HandoverTo {
    HandoverTo {
        agent_id: Some(agent.into()),
        harness: harness.map(Into::into),
        ..HandoverTo::default()
    }
}

impl Team {
    fn begin(&mut self, to: HandoverTo) -> Result<ChatHandover, Error> {
        self.moves += 1;
        let pending = self.f.workspace.begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: format!("move-{}", self.moves),
            chat_id: self.f.chat.clone(),
            to,
            timing: HandoverTiming::Now,
        })?;
        self.f.workspace.record_chat_release(&pending.id).unwrap();
        Ok(pending)
    }

    /// Continue, then the destination takes the message.
    fn accept(&mut self, handover: &str) {
        let n = self.moves;
        let request = self.f.request(handover, &format!("continue-{n}"), "Go on.");
        let message = self
            .f
            .workspace
            .claim_chat_handover(&request)
            .unwrap()
            .message_id
            .unwrap();
        let (attempt, turn) = (format!("opening-{n}"), format!("moved-{n}"));
        let chat = self.f.chat.clone();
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
            identified(&format!("session-{n}")),
            acknowledged(&attempt),
            started(&turn),
            ended(&turn),
        ]);
    }

    fn moved(&mut self, to: HandoverTo) -> ChatHandover {
        let pending = self.begin(to).unwrap();
        self.accept(&pending.id);
        self.f.workspace.chat_handover(&pending.id).unwrap()
    }

    /// What a saved message with no named recipient is sent as.
    fn follow_up(&mut self, text: &str) -> Addressing {
        self.moves += 1;
        let chat = self.f.chat.clone();
        let message = self
            .f
            .workspace
            .save_chat_input(Some(&format!("words-{}", self.moves)), &chat, text)
            .unwrap();
        self.f
            .workspace
            .address_chat_input(&chat, &message.id)
            .unwrap()
    }

    /// Whether the composer may address this Agent by name here.
    fn may_name(&mut self, agent: &str) -> bool {
        let chat = self.f.chat.clone();
        self.may_name_in(&chat, agent)
    }

    fn may_name_in(&mut self, chat: &str, agent: &str) -> bool {
        self.moves += 1;
        match self.f.workspace.prepare_chat_input(
            &format!("name-{}", self.moves),
            chat,
            Some(agent),
            &[],
        ) {
            Ok(()) => true,
            Err(Error::Chat(refusal)) => {
                assert!(refusal.contains("runs with"), "{refusal}");
                false
            }
            Err(error) => panic!("{error}"),
        }
    }

    /// Another Chat, which nobody hands over.
    fn another_chat(&mut self, harness: &str) -> String {
        self.f
            .workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: harness.into(),
                    execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id
    }

    fn reopen(&mut self) {
        self.f.workspace = Workspace::open(self.f.dir.path().join("workspace.sqlite3")).unwrap();
    }

    fn harness(&self) -> String {
        self.f.workspace.chat(&self.f.chat).unwrap().harness
    }

    fn for_this_chat_only(&self) -> bool {
        self.f
            .workspace
            .chat_owner(&self.f.chat)
            .unwrap()
            .for_this_chat_only
    }

    /// Whom the composer offers by name, and whom it sends to a new Chat.
    fn offered(&self, agent: &str) -> (bool, bool) {
        let listed = self.f.workspace.chat_agents(&self.f.chat).unwrap();
        (
            listed.choices.iter().any(|choice| choice.id == agent),
            listed.elsewhere.iter().any(|choice| choice.id == agent),
        )
    }

    fn preview(&self, agent: Option<&str>) -> Vec<String> {
        self.f
            .workspace
            .preview_chat_input_context(&self.f.chat, agent, "Next", &[], &[])
            .unwrap()
            .into_iter()
            .map(|section| section.body)
            .collect()
    }

    fn divider(&self, handover: &str) -> HandoverDivider {
        self.f
            .workspace
            .chat_snapshot(&self.f.chat, 100)
            .unwrap()
            .items
            .into_iter()
            .find_map(|item| match item {
                ChatItem::Message(message) => message
                    .handover
                    .filter(|divider| divider.handover_id == handover),
                _ => None,
            })
            .map(|divider| *divider)
            .unwrap()
    }
}

fn sent_to(addressing: Addressing) -> AddressedInput {
    match addressing {
        Addressing::Addressed(input) => input,
        other => panic!("not sent to an Agent: {other:?}"),
    }
}

fn says(bodies: &[String], words: &str) -> bool {
    bodies.iter().any(|body| body.contains(words))
}

#[test]
fn one_handoff_takes_the_chat_to_an_agent_of_another_harness() {
    let mut t = team();
    let builder = t.builder.clone();
    assert_eq!(
        t.f.workspace
            .chat_handover_blocker(&t.f.chat, &to(&builder, None))
            .unwrap(),
        None
    );
    let pending = t.begin(to(&builder, None)).unwrap();
    assert_eq!(pending.to.harness, "codex");
    let review = t.f.workspace.chat_handover_review(&pending.id).unwrap();
    assert_eq!(review.destination.model.as_deref(), Some("codex-model"));
    t.accept(&pending.id);

    assert_eq!(t.harness(), "codex");
    let divider = t.divider(&pending.id);
    assert_eq!(divider.from.harness, "claude-code");
    assert_eq!(divider.to.agent_name.as_deref(), Some("Builder"));
    assert_eq!(divider.to.harness, "codex");
    // Builder runs what their profile says, so nothing is only for this Chat.
    assert!(!t.for_this_chat_only());
}

#[test]
fn the_responsible_agent_goes_on_with_another_harness_in_this_chat_only() {
    let mut t = team();
    let (builder, reviewer) = (t.builder.clone(), t.reviewer.clone());
    let others = ["codex", "claude-code"].map(|harness| t.another_chat(harness));
    scheduled(&mut t.f.workspace, &builder);
    t.moved(to(&builder, None));
    let elsewhere = |t: &Team| {
        let core = &t.f.workspace;
        (
            core.agent(&builder).unwrap(),
            core.automations().unwrap(),
            others.each_ref().map(|chat| core.chat(chat).unwrap()),
        )
    };
    let saved = elsewhere(&t);

    // Naming the Agent alone changes nothing: a Harness has to be picked.
    let blocker =
        t.f.workspace
            .chat_handover_blocker(&t.f.chat, &to(&builder, None))
            .unwrap()
            .unwrap();
    assert_eq!(blocker.code, HandoverBlockerCode::SameAgent);
    let away = to(&builder, Some("claude-code"));
    assert_eq!(
        t.f.workspace
            .chat_handover_blocker(&t.f.chat, &away)
            .unwrap(),
        None
    );

    let pending = t.begin(away).unwrap();
    let review = t.f.workspace.chat_handover_review(&pending.id).unwrap();
    // A model name of Codex means nothing to Claude Code.
    assert_eq!(review.destination.model, None);
    assert!(
        review
            .sections
            .iter()
            .any(|s| s.body.contains("Build carefully."))
    );
    // Until the message is accepted the Chat is Builder's as it was.
    assert!(!t.for_this_chat_only());
    t.accept(&pending.id);

    assert_eq!(t.harness(), "claude-code");
    assert!(t.for_this_chat_only());
    let divider = t.divider(&pending.id);
    assert_eq!(divider.from.agent_name, divider.to.agent_name);
    assert_eq!(
        (divider.from.harness, divider.to.harness),
        ("codex".into(), "claude-code".into())
    );
    assert_eq!(elsewhere(&t), saved);
    // In other Chats their own Harness still decides.
    assert!(t.may_name_in(&others[0], &builder));
    assert!(!t.may_name_in(&others[1], &builder));

    for round in 0..2 {
        let follow_up = sent_to(t.follow_up("And refunds?"));
        assert_eq!(follow_up.participant.as_deref(), Some(builder.as_str()));
        assert_eq!(follow_up.model, SessionModel::Chat, "round {round}");
        assert!(
            follow_up
                .sections
                .iter()
                .any(|s| s.body.contains("Build carefully."))
        );
        assert!(t.may_name(&builder));
        assert_eq!(t.offered(&builder), (true, false));
        assert!(says(&t.preview(None), "Build carefully."));
        assert!(says(&t.preview(Some(&builder)), "Build carefully."));
        // A guest of the Chat's own Harness is asked as ever.
        assert!(t.may_name(&reviewer));
        t.reopen();
    }

    // Back to the Harness of the profile: nothing is special about this Chat again.
    t.moved(to(&builder, Some("codex")));
    assert!(!t.for_this_chat_only());
    assert!(t.may_name(&builder));
    assert_eq!(t.offered(&reviewer), (false, true));
}

#[test]
fn the_exception_ends_when_somebody_else_becomes_responsible() {
    let mut t = team();
    let (builder, reviewer) = (t.builder.clone(), t.reviewer.clone());
    t.moved(to(&builder, None));
    t.moved(to(&builder, Some("claude-code")));
    assert!(t.may_name(&builder));

    t.moved(to(&reviewer, None));
    assert_eq!(t.harness(), "claude-code");
    assert!(!t.for_this_chat_only());
    for _ in 0..2 {
        assert!(!t.may_name(&builder));
        assert_eq!(t.offered(&builder), (false, true));
        assert!(t.preview(Some(&builder)).is_empty());
        t.reopen();
    }
}

#[test]
fn the_profile_may_change_after_the_person_picked_a_harness() {
    let mut t = team();
    let builder = t.builder.clone();
    t.moved(to(&builder, None));
    let pending = t.begin(to(&builder, Some("claude-code"))).unwrap();
    t.f.workspace
        .update_agent(&builder, runs(antigravity(), "other-model"))
        .unwrap();
    let review = t.f.workspace.chat_handover_review(&pending.id).unwrap();
    assert_eq!(review.destination.harness, "claude-code");
    assert_eq!(review.destination.model, None);
}

#[test]
fn the_profile_may_not_change_the_harness_it_gave_the_handoff() {
    let mut t = team();
    let builder = t.builder.clone();
    let pending = t.begin(to(&builder, None)).unwrap();
    t.f.workspace
        .update_agent(&builder, runs(antigravity(), "other-model"))
        .unwrap();
    let Err(Error::Chat(refusal)) = t.f.workspace.chat_handover_review(&pending.id) else {
        panic!("the person never picked Codex");
    };
    assert!(refusal.contains("another Harness"), "{refusal}");
}

#[test]
fn later_profile_changes_leave_the_chat_on_the_harness_it_was_given() {
    let mut t = team();
    let builder = t.builder.clone();
    t.moved(to(&builder, None));

    // The profile moves to another Harness: this Chat stays where it was handed over.
    t.f.workspace
        .update_agent(&builder, runs(antigravity(), "other-model"))
        .unwrap();
    assert_eq!(t.harness(), "codex");
    assert!(t.for_this_chat_only());
    let follow_up = sent_to(t.follow_up("Still you?"));
    assert_eq!(follow_up.model, SessionModel::Chat);
    assert!(t.may_name(&builder));

    // It comes back: the words "for this Chat only" go away.
    t.f.workspace
        .update_agent(
            &builder,
            AgentChanges {
                name: Some("Maker".into()),
                ..runs(AgentHarness::Codex, "codex-model")
            },
        )
        .unwrap();
    assert!(!t.for_this_chat_only());
    let owner = t.f.workspace.chat_owner(&t.f.chat).unwrap().agent.unwrap();
    assert_eq!(owner.name, "Maker");
    sent_to(t.follow_up("New name?"));

    t.f.workspace.delete_automation_agent(&builder).unwrap();
    assert!(!t.for_this_chat_only());
    assert_eq!(
        t.follow_up("Anyone?"),
        Addressing::Held {
            reason: "Builder is no longer available".into()
        }
    );
}

#[test]
fn a_guest_resumes_only_in_its_original_codex_account() {
    use ticketd_core::{ChatSessionOrigin, ChatStartPicks, CodexAccount};

    let mut t = team();
    let account = CodexAccount {
        id: uuid::Uuid::new_v4(),
        name: "Synthetic profile".into(),
        recovery: None,
    };
    t.f.chat =
        t.f.workspace
            .create_chat_for_first_message(
                "named-codex",
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: t.f.dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
                ChatStartPicks {
                    codex_account: Some(&account),
                    ..ChatStartPicks::default()
                },
                "Start here.",
                &[],
            )
            .unwrap()
            .id;
    let guest = t.f.security.clone();
    t.f.workspace
        .update_agent(&guest, runs(AgentHarness::Codex, "codex-guest"))
        .unwrap();
    t.f.said(Some(&guest), "Guest under named Codex", "colliding-id");
    let participant = t.f.workspace.chat_participant(&t.f.chat).unwrap().unwrap();

    // A regular participant lookup resumes within the profile it was opened under.
    let resume = |t: &Team| t.f.workspace.chat(&t.f.chat).unwrap().native_session_id;
    assert_eq!(resume(&t).as_deref(), Some("colliding-id"));
    t.f.said(None, "Return to plain Chat", "named-owner");
    for harness in ["claude-code", "codex"] {
        t.moved(HandoverTo {
            harness: Some(harness.into()),
            ..HandoverTo::default()
        });
    }
    assert!(
        t.f.workspace
            .chat(&t.f.chat)
            .unwrap()
            .codex_account
            .is_none()
    );
    t.f.workspace
        .set_chat_participant(&t.f.chat, Some(&participant))
        .unwrap();
    assert_eq!(resume(&t), None);

    t.f.workspace
        .record_chat_session(&t.f.chat, "colliding-id", ChatSessionOrigin::New)
        .unwrap();
    assert_eq!(resume(&t).as_deref(), Some("colliding-id"));
    t.f.workspace
        .record_chat_session(&t.f.chat, "colliding-id", ChatSessionOrigin::New)
        .unwrap();
    t.reopen();
    assert_eq!(resume(&t).as_deref(), Some("colliding-id"));
    let sessions = t.f.workspace.chat_snapshot(&t.f.chat, 100).unwrap().items.into_iter()
        .filter(|item| matches!(item, ChatItem::Session(session) if session.native_session_id == "colliding-id"))
        .count();
    assert_eq!(
        sessions, 2,
        "one session per account despite the same native ID"
    );
}

#[test]
fn a_cross_harness_handoff_does_not_resume_an_unbound_system_codex_guest() {
    let mut t = team();
    let switch = |harness: &str| HandoverTo {
        harness: Some(harness.into()),
        ..HandoverTo::default()
    };
    t.moved(switch("codex"));
    let guest = t.f.security.clone();
    t.f.workspace
        .update_agent(&guest, runs(AgentHarness::Codex, "codex-guest"))
        .unwrap();
    t.f.said(Some(&guest), "Guest before the account change", "guest-a");
    let participant = t.f.workspace.chat_participant(&t.f.chat).unwrap().unwrap();
    let resume = |t: &Team| t.f.workspace.chat(&t.f.chat).unwrap().native_session_id;
    assert_eq!(resume(&t).as_deref(), Some("guest-a"));

    t.f.said(None, "Return to plain Chat", "codex-owner");
    t.moved(switch("claude-code"));
    // No profile links either system Codex session to the same login.
    t.moved(switch("codex"));
    assert_eq!(resume(&t).as_deref(), Some("session-3"));

    t.f.workspace
        .set_chat_participant(&t.f.chat, Some(&participant))
        .unwrap();
    assert_eq!(resume(&t), None);
}

#[test]
fn a_claude_round_trip_does_not_resume_an_unbound_guest() {
    let mut t = team();
    let guest = t.f.security.clone();
    t.f.said(Some(&guest), "Guest before the switch", "claude-login-a");
    let participant = t.f.workspace.chat_participant(&t.f.chat).unwrap().unwrap();
    let resume = |t: &Team| t.f.workspace.chat(&t.f.chat).unwrap().native_session_id;
    t.f.said(None, "Return to the plain Chat", "ordinary");
    t.f.workspace
        .set_chat_participant(&t.f.chat, Some(&participant))
        .unwrap();
    assert_eq!(resume(&t).as_deref(), Some("claude-login-a"));
    t.f.said(None, "Switch Harnesses", "ordinary");

    for harness in ["codex", "claude-code"] {
        t.moved(HandoverTo {
            harness: Some(harness.into()),
            ..HandoverTo::default()
        });
    }
    assert_eq!(resume(&t).as_deref(), Some("session-2"));

    t.f.workspace
        .set_chat_participant(&t.f.chat, Some(&participant))
        .unwrap();
    assert_eq!(resume(&t), None);
}

#[test]
fn a_codex_owner_change_does_not_resume_an_unbound_third_guest() {
    codex_guest_after_owner_change(None, None);
}

#[test]
fn a_codex_owner_change_preserves_a_guest_under_the_same_named_profile() {
    let account = ticketd_core::CodexAccount {
        id: uuid::Uuid::new_v4(),
        name: "Synthetic profile".into(),
        recovery: None,
    };
    codex_guest_after_owner_change(Some(&account), Some("codex-guest"));
}

fn codex_guest_after_owner_change(
    account: Option<&ticketd_core::CodexAccount>,
    expected_guest_session: Option<&str>,
) {
    let mut t = team();
    t.f.chat =
        t.f.workspace
            .create_chat_for_first_message(
                "codex-change-owner",
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: t.f.dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
                ticketd_core::ChatStartPicks {
                    codex_account: account,
                    ..ticketd_core::ChatStartPicks::default()
                },
                "Start here.",
                &[],
            )
            .unwrap()
            .id;
    let (builder, reviewer, guest) = (t.builder.clone(), t.reviewer.clone(), t.f.security.clone());
    for agent in [&reviewer, &guest] {
        t.f.workspace
            .update_agent(agent, runs(AgentHarness::Codex, "codex-model"))
            .unwrap();
    }
    t.moved(to(&builder, None));
    t.f.said(Some(&guest), "Guest before the owner change", "codex-guest");
    let participant = t.f.workspace.chat_participant(&t.f.chat).unwrap().unwrap();
    let resume = |t: &Team| t.f.workspace.chat(&t.f.chat).unwrap().native_session_id;
    assert_eq!(resume(&t).as_deref(), Some("codex-guest"));

    t.f.said(None, "Return to Builder", "session-1");
    t.moved(to(&reviewer, None));
    assert_eq!(resume(&t).as_deref(), Some("session-2"));
    assert_eq!(t.f.owner().as_deref(), Some("Reviewer"));

    t.f.workspace
        .set_chat_participant(&t.f.chat, Some(&participant))
        .unwrap();
    assert_eq!(resume(&t).as_deref(), expected_guest_session);
}
