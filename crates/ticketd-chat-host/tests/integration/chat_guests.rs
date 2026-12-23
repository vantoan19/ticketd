//! A saved Agent addressed from an ordinary Chat, end to end: the core's own answers
//! to the host, with the fake adapter as the harness.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::sync::Arc;
use std::time::Duration;

use ticketd_chat_host::{
    ChatHost, EventKind, NativeSessionId, NativeTurnId, SendMode, SessionStart, Submission,
    SubmissionKind, TurnOutcome, WorkspaceOpener,
};
use ticketd_core::{
    AgentChanges, AgentHarness, ChatLink, ChatLinkKind, MemoryScope, NewAgentMemory, NewChat,
    RunsWith, Workspace, WorkspaceSession,
};
use ticketd_test_support::chat::{FakeAdapter, Written, chat_host_with_memory};
use ticketd_test_support::workspace::temp_workspace;

struct Fixture {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    fake: FakeAdapter,
    host: ChatHost,
    chat: String,
    reviewer: String,
    payments: String,
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

impl Fixture {
    fn new() -> Self {
        let (dir, path) = temp_workspace().unwrap();
        let fake = FakeAdapter::codex();
        let mut core = Workspace::open(&path).unwrap();
        let chat = core
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().to_str().unwrap().into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id;
        let mut agent = |name: &str, instructions: &str| {
            core.create_agent(AgentChanges {
                name: Some(name.into()),
                instructions: Some(instructions.into()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id
        };
        let reviewer = agent("Reviewer", "REVIEWER-DEFAULTS");
        let payments = agent("Payments", "PAYMENTS-DEFAULTS");
        let session = WorkspaceSession::for_file(&path).unwrap();
        let opener: WorkspaceOpener = Arc::new(move || session.workspace());
        let host = chat_host_with_memory(opener, vec![Arc::new(fake.clone())]).unwrap();
        host.set_addressing(Arc::new(|core, chat, message| {
            core.address_chat_input(chat, message)
                .map_err(|error| error.to_string())
        }));
        Self {
            _dir: dir,
            path,
            fake,
            host,
            chat,
            reviewer,
            payments,
        }
    }

    fn core(&self) -> Workspace {
        Workspace::open(&self.path).unwrap()
    }

    async fn send(&self, id: &str, agent: Option<&str>, text: &str) {
        if let Some(agent) = agent {
            self.core()
                .address_chat_agent(id, &self.chat, agent)
                .unwrap();
        }
        self.host
            .send(&self.chat, Some(id), text, SendMode::Auto)
            .await
            .unwrap();
        settle().await;
    }

    async fn emit(&self, kind: EventKind) {
        assert!(self.fake.emit(kind).await);
        settle().await;
    }

    async fn identify(&self, native: &str) {
        self.emit(EventKind::SessionIdentified {
            native_session: NativeSessionId(native.into()),
        })
        .await;
    }

    async fn end(&self, turn: &str) {
        self.emit(EventKind::TurnEnded {
            turn: NativeTurnId::new(turn),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await;
    }

    fn submits(&self) -> Vec<Submission> {
        self.fake
            .written()
            .into_iter()
            .filter_map(|written| match written {
                Written::Submit(submission) => Some(submission),
                _ => None,
            })
            .collect()
    }

    fn sessions(&self) -> Vec<SessionStart> {
        self.fake
            .opens()
            .into_iter()
            .map(|open| open.session)
            .collect()
    }
}

fn told(submission: &Submission) -> String {
    format!("{}{}", submission.context.concat(), submission.text)
}

fn resume(native: &str) -> SessionStart {
    SessionStart::Resume(NativeSessionId(native.into()))
}

#[tokio::test(start_paused = true)]
async fn each_recipient_keeps_a_session_and_is_told_nothing_of_the_others() {
    let f = Fixture::new();
    let (reviewer, payments) = (f.reviewer.clone(), f.payments.clone());
    f.send("plain", None, "ORDINARY-WORDS").await;
    f.identify("ordinary-1").await;
    f.end("turn-1").await;
    f.send("first", Some(&reviewer), "REVIEWER-QUESTION").await;
    f.identify("reviewer-1").await;
    f.end("turn-2").await;
    f.send("second", Some(&payments), "PAYMENTS-QUESTION").await;
    f.identify("payments-1").await;
    f.end("turn-3").await;
    f.send("third", Some(&reviewer), "once more").await;
    f.identify("reviewer-1").await;
    f.end("turn-4").await;
    f.send("last", None, "back again").await;

    assert_eq!(
        f.sessions(),
        [
            SessionStart::New,
            SessionStart::New,
            SessionStart::New,
            resume("reviewer-1"),
            resume("ordinary-1"),
        ]
    );
    let told: Vec<String> = f.submits().iter().map(told).collect();
    assert_eq!(told.len(), 5);
    for (text, own) in [(&told[1], "REVIEWER"), (&told[3], "REVIEWER")] {
        assert!(text.contains(&format!("{own}-DEFAULTS")), "{text}");
        assert!(!text.contains("PAYMENTS"), "{text}");
        assert!(!text.contains("ORDINARY-WORDS"), "{text}");
    }
    assert!(!told[2].contains("REVIEWER"), "{}", told[2]);
    for ordinary in [&told[0], &told[4]] {
        assert!(!ordinary.contains("DEFAULTS"), "{ordinary}");
        assert!(!ordinary.contains("QUESTION"), "{ordinary}");
    }
}

#[tokio::test(start_paused = true)]
async fn words_for_another_recipient_wait_instead_of_steering() {
    let f = Fixture::new();
    let reviewer = f.reviewer.clone();
    f.send("plain", None, "long task").await;
    f.identify("ordinary-1").await;
    f.send("first", Some(&reviewer), "while you work").await;

    assert_eq!(f.submits().len(), 1);
    f.end("turn-1").await;
    let submits = f.submits();
    assert_eq!(submits.len(), 2);
    assert_eq!(submits[1].kind, SubmissionKind::StartTurn);
    assert!(told(&submits[1]).contains("REVIEWER-DEFAULTS"));
}

#[tokio::test(start_paused = true)]
async fn a_session_from_another_project_is_not_resumed() {
    let f = Fixture::new();
    let reviewer = f.reviewer.clone();
    f.send("first", Some(&reviewer), "look").await;
    f.identify("reviewer-1").await;
    f.end("turn-1").await;
    f.send("plain", None, "meanwhile").await;
    f.identify("ordinary-1").await;
    f.end("turn-2").await;

    let mut core = f.core();
    let project = core
        .create_project("Mori", f._dir.path().to_str().unwrap())
        .unwrap()
        .id;
    core.add_chat_links(
        &f.chat,
        &[ChatLink {
            kind: ChatLinkKind::Project,
            id: project,
        }],
    )
    .unwrap();
    f.send("second", Some(&reviewer), "look again").await;

    assert_eq!(
        f.sessions().last(),
        Some(&SessionStart::New),
        "{:?}",
        f.sessions()
    );
}

#[tokio::test(start_paused = true)]
async fn a_guest_in_a_home_chat_is_not_told_the_homes_defaults() {
    let f = Fixture::new();
    let (reviewer, payments) = (f.reviewer.clone(), f.payments.clone());
    f.core().set_agent_home(&payments, &f.chat, None).unwrap();
    f.send("first", Some(&reviewer), "look").await;

    let text = told(&f.submits()[0]);
    assert!(text.contains("REVIEWER-DEFAULTS"), "{text}");
    assert!(!text.contains("PAYMENTS-DEFAULTS"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_home_chats_own_message_carries_its_profile_once_and_its_memories() {
    let f = Fixture::new();
    let payments = f.payments.clone();
    let mut core = f.core();
    core.set_agent_home(&payments, &f.chat, None).unwrap();
    core.save_agent_memory(
        &payments,
        NewAgentMemory {
            text: "Refunds settle overnight.".into(),
            scope: MemoryScope::AllProjects,
            source: None,
        },
    )
    .unwrap();
    f.send("first", None, "How do refunds work?").await;

    let text = told(&f.submits()[0]);
    assert_eq!(text.matches("PAYMENTS-DEFAULTS").count(), 1, "{text}");
    assert!(text.contains("Refunds settle overnight."), "{text}");
}
