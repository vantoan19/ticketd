#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

//! A Chat can change who does its work, and its history still says who did each part.
//! Nothing changes a Chat's Harness yet, so these tests change the column themselves.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use ticketd_core::connector_calls::{CallState, CallStep, FinishedRead};
use ticketd_core::{
    ChatAgentChange, ChatBranchHome, ChatBranchTarget, ChatItem, ChatObservation,
    ChatSessionOrigin, ChatSubmissionIntent, ChatTurnState, CodexAccount, NewChat, Workspace,
};
use uuid::Uuid;

fn on(harness: &str) -> ChatBranchHome {
    ChatBranchHome {
        harness: harness.into(),
        codex_account: None,
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
}

fn path(dir: &Path) -> PathBuf {
    dir.join("workspace.sqlite3")
}

fn new_chat(workspace: &mut Workspace, harness: &str) -> String {
    workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: harness.into(),
                execution_folder: "/work/limiter".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id
}

/// What the program does after the person's Harness changed.
fn move_to(database: &Path, chat: &str, harness: &str) {
    Connection::open(database)
        .unwrap()
        .execute(
            "UPDATE chats SET harness = ?2 WHERE id = ?1",
            [chat, harness],
        )
        .unwrap();
}

fn turn_started(turn: &str, harness: Option<&str>, session: Option<&str>) -> ChatObservation {
    ChatObservation::TurnStarted {
        turn_id: turn.into(),
        native_turn_id: Some(format!("native-{turn}")),
        origin: None,
        harness: harness.map(Into::into),
        native_session_id: session.map(Into::into),
    }
}

fn turn_ended(turn: &str) -> ChatObservation {
    ChatObservation::TurnEnded {
        turn_id: turn.into(),
        state: ChatTurnState::Completed,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: Some("completed".into()),
    }
}

fn session(native: &str, harness: Option<&str>, turns: &[&str]) -> ChatObservation {
    ChatObservation::SessionIdentified {
        native_session_id: native.into(),
        origin: ChatSessionOrigin::New,
        harness: harness.map(Into::into),
        turns: turns.iter().map(|turn| (*turn).to_owned()).collect(),
    }
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(path(dir.path())).unwrap();
        let chat = new_chat(&mut workspace, "codex");
        Self {
            dir,
            workspace,
            chat,
        }
    }

    fn observe(&mut self, observations: Vec<ChatObservation>) {
        self.workspace
            .record_chat_observations(&self.chat, observations)
            .unwrap();
    }

    fn move_to(&mut self, harness: &str) {
        move_to(&path(self.dir.path()), &self.chat, harness);
    }

    /// A message the person sent and the Turn that answered it.
    fn exchange(&mut self, turn: &str, harness: &str, session_id: &str) -> String {
        let message = self
            .workspace
            .save_chat_input(None, &self.chat, turn)
            .unwrap();
        let attempt = format!("attempt-{turn}");
        self.workspace
            .record_chat_submission(
                &self.chat,
                &message.id,
                &attempt,
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        self.observe(vec![
            session(session_id, Some(harness), &[]),
            ChatObservation::SubmissionAcknowledged {
                attempt_id: attempt.clone(),
            },
            turn_started(turn, Some(harness), Some(session_id)),
            ChatObservation::SubmissionProcessing {
                attempt_id: attempt,
                turn_id: turn.into(),
            },
            turn_ended(turn),
        ]);
        message.id
    }

    fn harness_of(&self, turn: &str) -> String {
        let harnesses = self.workspace.chat_turn_harnesses(&self.chat).unwrap();
        harnesses.of(Some(turn), 0, "unrecorded").to_owned()
    }

    fn resumes(&self) -> Option<String> {
        self.workspace.chat(&self.chat).unwrap().native_session_id
    }

    /// The `native_session_id` the export names for a Turn.
    fn exported_session(&self, turn: &str) -> Option<String> {
        let export = self.workspace.export().unwrap();
        export["chat_turns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == turn)
            .unwrap()["native_session_id"]
            .as_str()
            .map(str::to_owned)
    }
}

#[test]
fn each_turn_and_session_keeps_the_harness_that_did_it_after_the_chat_moves_on() {
    let mut f = Fixture::new();
    f.exchange("first", "codex", "thread-1");
    f.move_to("claude-code");
    f.exchange("second", "claude-code", "session-1");

    assert_eq!(f.harness_of("first"), "codex");
    assert_eq!(f.harness_of("second"), "claude-code");
    let history = f.workspace.chat_history(&f.chat, i64::MAX, 100).unwrap();
    let sessions: Vec<_> = history
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Session(session) => {
                Some((session.native_session_id.as_str(), session.harness.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        sessions,
        [("thread-1", "codex"), ("session-1", "claude-code")]
    );
}

#[test]
fn something_outside_a_turn_belongs_to_the_harness_of_the_last_turn_before_it() {
    let mut f = Fixture::new();
    let harnesses = f.workspace.chat_turn_harnesses(&f.chat).unwrap();
    assert_eq!(harnesses.of(None, 100, "codex"), "codex");

    f.exchange("first", "codex", "thread-1");
    f.move_to("claude-code");
    f.exchange("second", "claude-code", "session-1");
    let harnesses = f.workspace.chat_turn_harnesses(&f.chat).unwrap();
    let position = |turn: &str| {
        f.workspace
            .chat_history(&f.chat, i64::MAX, 100)
            .unwrap()
            .items
            .iter()
            .find(|item| item.id() == turn)
            .unwrap()
            .position()
    };
    let between = position("second") - 1;
    assert_eq!(harnesses.of(None, between, "claude-code"), "codex");
    assert_eq!(harnesses.of(None, i64::MAX, "codex"), "claude-code");
}

#[test]
fn a_journal_entry_saved_by_an_older_version_is_applied_with_the_chats_harness() {
    let mut f = Fixture::new();
    let turn: ChatObservation = serde_json::from_value(serde_json::json!({
        "observation": "turn_started", "turn_id": "old", "native_turn_id": "t", "origin": null
    }))
    .unwrap();
    let identified: ChatObservation = serde_json::from_value(serde_json::json!({
        "observation": "session_identified", "native_session_id": "thread-1", "origin": "new"
    }))
    .unwrap();
    f.observe(vec![turn, identified]);

    assert_eq!(f.harness_of("old"), "codex");
    assert_eq!(f.resumes().as_deref(), Some("thread-1"));
    assert_eq!(f.exported_session("old"), None);
}

#[test]
fn a_session_learned_after_its_turn_began_completes_that_turn_only() {
    let mut f = Fixture::new();
    f.observe(vec![
        turn_started("earlier", Some("codex"), None),
        turn_ended("earlier"),
        turn_started("now", Some("codex"), None),
        session("thread-2", Some("codex"), &["now"]),
    ]);

    assert_eq!(f.exported_session("now").as_deref(), Some("thread-2"));
    assert_eq!(f.exported_session("earlier"), None);

    f.observe(vec![session("thread-3", Some("codex"), &["now"])]);
    assert_eq!(f.exported_session("now").as_deref(), Some("thread-2"));
}

#[test]
fn a_session_of_one_harness_is_never_resumed_by_another_even_with_the_same_id() {
    let mut f = Fixture::new();
    f.observe(vec![session("same-id", Some("codex"), &[])]);
    f.move_to("claude-code");
    assert_eq!(f.resumes(), None);

    // The same ID from the other program is another session.
    f.observe(vec![session("same-id", Some("claude-code"), &[])]);
    assert_eq!(f.resumes().as_deref(), Some("same-id"));
    let export = f.workspace.export().unwrap();
    let harnesses: Vec<_> = export["chat_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["harness"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(harnesses, ["codex", "claude-code"]);

    f.move_to("antigravity");
    assert_eq!(f.resumes(), None);
}

#[test]
fn editing_a_message_forks_the_session_and_harness_of_the_turn_before_it() {
    let mut f = Fixture::new();
    let first = f.exchange("first", "codex", "thread-1");
    let second = f.exchange("second", "codex", "thread-1");
    f.observe(vec![ChatObservation::TurnBranchPoint {
        turn_id: "second".into(),
        branch_point_id: "unused".into(),
    }]);
    f.move_to("claude-code");
    let third = f.exchange("third", "claude-code", "session-1");
    f.observe(vec![ChatObservation::TurnBranchPoint {
        turn_id: "third".into(),
        branch_point_id: "chain-3".into(),
    }]);
    let fourth = f.exchange("fourth", "claude-code", "session-1");

    let targets = f.workspace.chat_branch_targets(&f.chat).unwrap();
    assert_eq!(
        targets.get(&first),
        Some(&ChatBranchTarget::NewSession { on: on("codex") })
    );
    let codex = |up_to: &str| ChatBranchTarget::Fork {
        session: "thread-1".into(),
        up_to: up_to.into(),
        on: on("codex"),
    };
    assert_eq!(targets.get(&second), Some(&codex("native-first")));
    // The message that opened the other Harness's work follows a Codex Turn.
    assert_eq!(targets.get(&third), Some(&codex("native-second")));
    assert_eq!(
        targets.get(&fourth),
        Some(&ChatBranchTarget::Fork {
            session: "session-1".into(),
            up_to: "chain-3".into(),
            on: on("claude-code"),
        })
    );
}

#[test]
fn a_turn_with_no_recorded_session_branches_only_while_its_harness_is_still_the_chats() {
    let mut f = Fixture::new();
    f.observe(vec![session("thread-1", Some("codex"), &[])]);
    let old = |f: &mut Fixture, turn: &str| {
        let id = f.exchange(turn, "codex", "thread-1");
        Connection::open(path(f.dir.path()))
            .unwrap()
            .execute(
                "UPDATE chat_turns SET native_session_id = NULL WHERE id = ?1",
                [turn],
            )
            .unwrap();
        id
    };
    old(&mut f, "first");
    let second = old(&mut f, "second");
    assert_eq!(
        f.workspace
            .chat_branch_targets(&f.chat)
            .unwrap()
            .get(&second),
        Some(&ChatBranchTarget::Fork {
            session: "thread-1".into(),
            up_to: "native-first".into(),
            on: on("codex"),
        })
    );

    f.move_to("claude-code");
    assert_eq!(
        f.workspace
            .chat_branch_targets(&f.chat)
            .unwrap()
            .get(&second),
        None
    );
}

#[test]
fn an_upgrade_fills_every_session_and_turn_and_backup_restore_and_export_keep_them() {
    let dir = tempfile::tempdir().unwrap();
    let database = path(dir.path());
    let mut workspace = Workspace::open(&database).unwrap();
    for (harness, native) in [("codex", "thread-1"), ("claude-code", "session-1")] {
        let chat = new_chat(&mut workspace, harness);
        workspace
            .record_chat_observations(
                &chat,
                vec![
                    session(native, None, &[]),
                    turn_started(&format!("{harness}-turn"), None, None),
                ],
            )
            .unwrap();
    }
    drop(workspace);
    // The Workspace as the version before this one left it.
    Connection::open(&database)
        .unwrap()
        .execute_batch(
            "ALTER TABLE chat_sessions DROP COLUMN harness;
             ALTER TABLE chat_sessions DROP COLUMN codex_account;
             ALTER TABLE chat_turns DROP COLUMN harness;
             ALTER TABLE chat_turns DROP COLUMN native_session_id;
             ALTER TABLE chat_turns DROP COLUMN model;
             DELETE FROM workspace_migrations WHERE id = 'chats.turn-harness';",
        )
        .unwrap();

    let named = |workspace: &Workspace| {
        let export = workspace.export().unwrap();
        let column = |table: &str| -> Vec<String> {
            export[table]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["harness"].as_str().unwrap().to_owned())
                .collect()
        };
        (column("chat_sessions"), column("chat_turns"))
    };
    let expected = vec!["codex".to_owned(), "claude-code".to_owned()];
    let mut upgraded = Workspace::open(&database).unwrap();
    assert_eq!(named(&upgraded), (expected.clone(), expected.clone()));
    // A Turn's session is never guessed from what came before it.
    assert!(
        upgraded.export().unwrap()["chat_turns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["native_session_id"].is_null())
    );

    let backup = dir.path().join("copy.sqlite3");
    upgraded.backup(&backup).unwrap();
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(named(&restored), (expected.clone(), expected));
}

#[test]
fn a_message_answered_on_another_harness_branches_with_that_turns_account() {
    let mut f = Fixture::new();
    let database = path(f.dir.path());
    let account: CodexAccount = serde_json::from_value(serde_json::json!({
        "id": "0b0f5c2e-9d0a-4a47-9a43-2a6f0f3c7d11", "name": "Work"
    }))
    .unwrap();
    Connection::open(&database)
        .unwrap()
        .execute(
            "UPDATE chats SET codex_account = ?2 WHERE id = ?1",
            [f.chat.clone(), serde_json::to_string(&account).unwrap()],
        )
        .unwrap();
    let first = f.exchange("first", "codex", "thread-1");
    let second = f.exchange("second", "codex", "thread-1");
    f.move_to("claude-code");
    Connection::open(&database)
        .unwrap()
        .execute("UPDATE chats SET codex_account = NULL", [])
        .unwrap();
    f.exchange("third", "claude-code", "session-1");

    let targets = f.workspace.chat_branch_targets(&f.chat).unwrap();
    let work = ChatBranchHome {
        harness: "codex".into(),
        codex_account: Some(account),
    };
    assert_eq!(
        targets.get(&first),
        Some(&ChatBranchTarget::NewSession { on: work.clone() })
    );
    assert_eq!(
        targets.get(&second),
        Some(&ChatBranchTarget::Fork {
            session: "thread-1".into(),
            up_to: "native-first".into(),
            on: work,
        })
    );
    // The account stays on this computer.
    let export = f.workspace.export().unwrap();
    assert!(export["chat_sessions"][0].get("codex_account").is_none());
}

#[test]
fn a_turns_receipt_credits_untagged_writes_to_the_harness_that_ran_it() {
    let mut f = Fixture::new();
    let reference = f
        .workspace
        .create_ticket("Limit requests")
        .unwrap()
        .reference;
    let write = |f: &mut Fixture, brief: &str, agent: &str| {
        f.workspace
            .add_activity(&reference, brief, Some(agent))
            .unwrap();
    };
    let update = |excerpt: &str| ChatAgentChange::Update {
        reference: reference.clone(),
        excerpt: excerpt.into(),
    };
    let receipt =
        |f: &Fixture, turn: &str| f.workspace.chat_turn_agent_changes(&f.chat, turn).unwrap();

    f.observe(vec![turn_started("first", Some("codex"), None)]);
    write(&mut f, "Codex added the limiter", "codex");
    f.observe(vec![turn_ended("first")]);
    f.move_to("claude-code");
    assert_eq!(receipt(&f, "first"), [update("Codex added the limiter")]);

    f.observe(vec![turn_started("second", Some("claude-code"), None)]);
    write(&mut f, "Claude Code tested the limiter", "claude-code");
    // Another Codex process, outside this Chat.
    write(&mut f, "A terminal Codex wrote this", "codex");
    f.observe(vec![turn_ended("second")]);
    assert_eq!(
        receipt(&f, "second"),
        [update("Claude Code tested the limiter")]
    );
    assert_eq!(receipt(&f, "first"), [update("Codex added the limiter")]);
}

#[test]
fn recent_service_activity_names_the_harness_that_asked() {
    let mut f = Fixture::new();
    let read = |f: &mut Fixture, turn: &str, harness: &str, minute: u8| {
        f.observe(vec![turn_started(turn, Some(harness), None)]);
        let generation = f.workspace.chat_change_cursor().unwrap().0;
        f.workspace
            .finish_connector_read(FinishedRead {
                id: Uuid::new_v4(),
                chat_id: f.chat.clone(),
                turn_id: turn.into(),
                generation,
                participant_id: None,
                run_id: None,
                agent_id: None,
                advice_lead_chat_id: None,
                link: None,
                state: CallState::Made,
                started_at: format!("2026-01-01T00:0{minute}:00.000Z"),
                step: CallStep {
                    blocked: false,
                    connector: "linear".into(),
                    tool: "read_issue".into(),
                    target: turn.into(),
                    why: None,
                    recovery: None,
                    limit: None,
                },
            })
            .unwrap();
        f.observe(vec![turn_ended(turn)]);
    };
    read(&mut f, "first", "codex", 1);
    f.move_to("claude-code");
    read(&mut f, "second", "claude-code", 2);

    // Newest first.
    let asked: Vec<_> = f
        .workspace
        .recent_connector_calls("linear")
        .unwrap()
        .into_iter()
        .map(|call| call.harness)
        .collect();
    assert_eq!(asked, ["claude-code", "codex"]);
}

fn with_named_codex() -> (Fixture, CodexAccount) {
    let mut f = Fixture::new();
    let account = CodexAccount {
        id: Uuid::new_v4(),
        name: "Synthetic work profile".into(),
        recovery: None,
    };
    f.chat = f
        .workspace
        .create_chat_for_first_message(
            "named-start",
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: f.dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
            ticketd_core::ChatStartPicks {
                codex_account: Some(&account),
                ..ticketd_core::ChatStartPicks::default()
            },
            "Start here.",
            &[],
        )
        .unwrap()
        .id;
    (f, account)
}

fn switch_for_edit(f: &mut Fixture, harness: &str) {
    use crate::chat_handover_continue::{acknowledged, claim_of};

    let opening = format!("switch-to-{harness}");
    let handover = f
        .workspace
        .begin_chat_handover(&ticketd_core::BeginHandover {
            cancel_restart: None,
            request_id: opening.clone(),
            chat_id: f.chat.clone(),
            to: ticketd_core::HandoverTo {
                harness: Some(harness.into()),
                ..ticketd_core::HandoverTo::default()
            },
            timing: ticketd_core::HandoverTiming::Now,
        })
        .unwrap();
    f.workspace.record_chat_release(&handover.id).unwrap();
    let database = Connection::open(path(f.dir.path())).unwrap();
    let request = claim_of(
        &mut f.workspace,
        &database,
        &handover.id,
        &opening,
        "Go on.",
    );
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
            &opening,
            ticketd_core::ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![acknowledged(&opening)]);
}

#[test]
fn editing_legacy_codex_turns_never_uses_a_later_system_login() {
    let (mut f, account) = with_named_codex();
    let first = f.exchange("first", "codex", "work-thread");
    let second = f.exchange("second", "codex", "work-thread");

    // This is how these Turns appear after upgrading from before Turns stored sessions.
    Connection::open(path(f.dir.path()))
        .unwrap()
        .execute(
            "UPDATE chat_turns SET native_session_id = NULL WHERE chat_id = ?1",
            [&f.chat],
        )
        .unwrap();
    let targets = |f: &Fixture| f.workspace.chat_branch_targets(&f.chat).unwrap();
    let work = ChatBranchHome {
        harness: "codex".into(),
        codex_account: Some(account),
    };
    assert_eq!(
        targets(&f).get(&first),
        Some(&ChatBranchTarget::NewSession { on: work.clone() })
    );
    assert_eq!(
        targets(&f).get(&second),
        Some(&ChatBranchTarget::Fork {
            session: "work-thread".into(),
            up_to: "native-first".into(),
            on: work.clone(),
        })
    );

    switch_for_edit(&mut f, "claude-code");
    switch_for_edit(&mut f, "codex");
    f.exchange("system-first", "codex", "system-thread");
    let system = f.exchange("system-second", "codex", "system-thread");
    let targets = targets(&f);
    assert!(
        targets.get(&first).is_none()
            || targets.get(&first) == Some(&ChatBranchTarget::NewSession { on: work })
    );
    assert!(!targets.contains_key(&second));
    assert_eq!(
        targets.get(&system),
        Some(&ChatBranchTarget::Fork {
            session: "system-thread".into(),
            up_to: "native-system-first".into(),
            on: on("codex"),
        })
    );
}

#[test]
fn editing_a_codex_turn_with_a_reused_native_id_never_forks_under_the_other_account() {
    let (mut f, account) = with_named_codex();
    f.exchange("first", "codex", "reused-id");
    let second = f.exchange("second", "codex", "reused-id");
    switch_for_edit(&mut f, "claude-code");
    switch_for_edit(&mut f, "codex");
    f.exchange("system-first", "codex", "reused-id");
    let targets = f.workspace.chat_branch_targets(&f.chat).unwrap();
    assert!(
        targets.get(&second).is_none()
            || targets.get(&second)
                == Some(&ChatBranchTarget::Fork {
                    session: "reused-id".into(),
                    up_to: "native-first".into(),
                    on: ChatBranchHome {
                        harness: "codex".into(),
                        codex_account: Some(account),
                    },
                })
    );
}
