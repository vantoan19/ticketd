//! The Chat supervisor through its host interface, with the fake adapter as the harness
//! and a temporary SQLite workspace behind the real core. The clock is paused: time
//! moves only when every task is waiting, so `settle` means "until nothing more happens".
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::future::poll_fn;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::Poll;
use std::time::Duration;

use crate::settle::settle;
use ticketd_chat_host::records::{FILES_RECORD_NAME, PLAN_RECORD_NAME, REASONING_RECORD_NAME};
use ticketd_chat_host::{
    AGENT_CHANGES_RECORD_NAME, Activity, ApprovalDecision, ApprovalOption, CONTEXT_RECORD_NAME,
    Capabilities, Capability, ChatHost, ChatProblem, ChatUpdate, CloseOutcome,
    DELIVERY_CONFIRMATION_TIMEOUT, DeliveryEvidence, EventKind, HarnessAdapter, HostError,
    INTERRUPT_TIMEOUT, InteractionAnswer, InteractionKind, InteractionRequest,
    InteractionResolution, InterruptOutcome, NativeItemId, NativeRequestId, NativeSessionId,
    NativeTurnId, NoticeKind, Problem, ProblemKind, ProviderDetail, Question, QuestionAnswer,
    ResumeMode, SUBSCRIBER_BACKLOG_BYTES, SendMode, SessionStart, SteeringBehavior, StopReason,
    StopState, Submission, SubmissionId, SubmissionKind, Subscription, TEXT_CHECKPOINT_INTERVAL,
    TEXT_UPDATE_INTERVAL, ToolStatus, TurnEnd, TurnEnding, TurnOutcome, Unattended,
    UnconfirmedCleanup, WorkspaceOpener, problem_kind,
};
use ticketd_chat_host::{
    AppliesFrom, ContextUsage, FileChange, FileChangeKind, HarnessSettings, PermissionKind, Plan,
    PlanStep, PlanStepStatus, Setting, SettingChange, SettingChangeState, SettingKey,
    SettingOption, SettingOutcome, StartSettings,
};
use ticketd_core::today::PlanningHelper;
use ticketd_core::{
    AgentChanges, ArtifactAttemptTarget, ArtifactType, AutomationAgentSettings,
    AutomationAgentTools, AutomationDefinition, CHAT_TOOL_OUTPUT_LIMIT, Chat,
    ChatAttachmentContent, ChatDelivery, ChatDeliveryDecision, ChatInteractionState, ChatItem,
    ChatLink, ChatLinkKind, ChatMessage, ChatQueueEdit, ChatRecord, ChatRole, ChatSessionOrigin,
    ChatStartPicks, ChatSubmissionIntent, ChatToolState, ChatTurn, ChatTurnState, Error,
    NewArtifactAttempt, NewChat, RunAction, Step, StepAction, Trigger, Workspace, WorkspaceSession,
};
use ticketd_test_support::chat::{
    FakeAdapter, SubmitReply, Written, chat_host_before_journal_cleanup,
    chat_host_with_durable_pending_bytes, chat_host_with_memory,
};

use ticketd_test_support::workspace::{temp_workspace, worktree_git};

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    storage_up: Arc<AtomicBool>,
    fake: FakeAdapter,
    host: ChatHost,
    chat: Chat,
}

fn saved_file() -> ChatAttachmentContent {
    ChatAttachmentContent::from_data_url("saved.txt", "data:text/plain;base64,c25hcHNob3Q=", 100)
        .unwrap()
}

fn new_chat(workspace: &mut Workspace, harness: &str, folder: &std::path::Path) -> Chat {
    workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: harness.to_owned(),
                execution_folder: folder.to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
}

impl Fixture {
    fn new(fake: FakeAdapter) -> Self {
        ticketd_chat_host::test_hooks::raise_input_checkout_timeout();
        let (dir, path) = temp_workspace().unwrap();
        let harness = fake.harness().key.as_str();
        let chat = new_chat(&mut Workspace::open(&path).unwrap(), harness, dir.path());
        let storage_up = Arc::new(AtomicBool::new(true));
        let host = start_host(&path, &storage_up, &fake);
        Self {
            _dir: dir,
            path,
            storage_up,
            fake,
            host,
            chat,
        }
    }

    fn core(&self) -> Workspace {
        Workspace::open(&self.path).unwrap()
    }

    fn automation_chat(&self) -> (String, Unattended) {
        self.automation_chat_in(self._dir.path())
    }

    fn automation_chat_in(&self, folder: &std::path::Path) -> (String, Unattended) {
        let mut core = self.core();
        let tools = AutomationAgentTools {
            read_files: true,
            edit_files: false,
            run_commands: true,
            any_command: true,
            allowed_commands: Vec::new(),
            use_web: false,
        };
        let agent = core
            .create_automation_agent(AutomationAgentSettings {
                name: "Triage".into(),
                tools: tools.clone(),
                harness: self.fake.harness().key.clone(),
                model: None,
                instructions: "Triage the ticket.".into(),
                turn_limit: 2,
                time_limit_minutes: 5,
            })
            .unwrap();
        let automation = core
            .create_automation(AutomationDefinition {
                name: "Triage ticket".into(),
                trigger: Some(Trigger::ByHand),
                conditions: Vec::new(),
                steps: vec![Step {
                    id: "triage".into(),
                    action: StepAction::RunAgent {
                        agent_id: Some(agent.id.clone()),
                        execution_folder: Some(folder.to_string_lossy().into_owned()),
                        on_failure: None,
                    },
                }],
            })
            .unwrap();
        let run = core.run_automation_now(&automation.id).unwrap();
        core.start_automation_runs(1).unwrap();
        let RunAction::RunAgent(step) = core.advance_automation_run(&run.id, None).unwrap() else {
            panic!("the run should own an agent Chat");
        };
        (
            step.chat_id,
            Unattended {
                agent: Some(agent.id),
                run_id: run.id,
                model: None,
                tools,
                turn_limit: 2,
                for_step: false,
            },
        )
    }

    fn items(&self) -> Vec<ChatItem> {
        self.core()
            .chat_snapshot(&self.chat.id, 5_000)
            .unwrap()
            .items
    }

    /// Waits (bounded) until the journal has written the context record: it is applied on
    /// another thread, so a fixed sleep after an event proves nothing.
    async fn wait_for_context_record(&self) {
        for _ in 0..500 {
            let written = self.items().iter().any(
                |item| matches!(item, ChatItem::Tool(tool) if tool.name == CONTEXT_RECORD_NAME),
            );
            if written {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the context record was never written");
    }

    /// Waits for background journal saves to finish without advancing a paused Tokio clock.
    async fn wait_for_saved(&self) {
        self.wait_for_chat_saved(&self.chat.id).await;
    }

    /// Waits for a specific Chat's background journal saves to finish without advancing a paused Tokio clock.
    async fn wait_for_chat_saved(&self, chat_id: &str) {
        let mut changed = self.host.changed();
        while self
            .host
            .live()
            .get(chat_id)
            .is_some_and(|live| live.saving)
        {
            changed.changed().await.unwrap();
        }
    }

    fn message(&self, id: &str) -> ChatMessage {
        self.items()
            .into_iter()
            .find_map(|item| match item {
                ChatItem::Message(message) if message.id == id => Some(message),
                _ => None,
            })
            .unwrap()
    }

    fn turns(&self) -> Vec<ChatTurn> {
        self.items()
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Turn(turn) => Some(turn),
                _ => None,
            })
            .collect()
    }

    fn journal_settled(&self) -> bool {
        ticketd_core::ChatJournalCutoff::capture(&self.path)
            .is_ok_and(|cutoff| cutoff.accepted() > 0 && cutoff.settled().unwrap_or(false))
    }

    /// How the Chat's first turn ended, as the supervisor stored it.
    fn first_ending(&self) -> Option<TurnEnding> {
        TurnEnding::of(&self.turns()[0])
    }

    fn queued(&self) -> Vec<String> {
        let queue = self.core().chat_queue(&self.chat.id).unwrap();
        queue.into_iter().map(|message| message.text).collect()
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

    async fn wait_for_submissions(&self, count: usize) -> Vec<Submission> {
        assert!(
            tokio::time::timeout(
                Duration::from_secs(10),
                self.fake.wait_for_submissions(count),
            )
            .await
            .is_ok(),
            "expected {count} submissions, got {}",
            self.submits().len()
        );
        self.submits()
    }

    async fn send(&self, text: &str) -> ChatMessage {
        let message = self.host.send(&self.chat.id, None, text, SendMode::Auto);
        let message = message.await.unwrap();
        settle(&self.host).await;
        message
    }

    async fn queue(&self, text: &str) -> ChatMessage {
        let message = self.host.send(&self.chat.id, None, text, SendMode::Queue);
        let message = message.await.unwrap();
        settle(&self.host).await;
        message
    }

    async fn send_file(&self, text: &str, mode: SendMode) -> ChatMessage {
        let message = self
            .host
            .send_with_attachments(&self.chat.id, None, text, mode, vec![saved_file()])
            .await
            .unwrap();
        settle(&self.host).await;
        message
    }

    async fn emit_without_waiting_for_save(&self, kind: EventKind) {
        assert!(self.fake.emit(kind).await);
    }

    async fn emit(&self, kind: EventKind) {
        self.emit_without_waiting_for_save(kind).await;
        settle(&self.host).await;
    }

    async fn live(&self) -> ticketd_chat_host::ChatLive {
        self.host.attach(&self.chat.id).await.unwrap().0.live
    }

    async fn request_approval(&self) -> String {
        let (_, mut view) = self.host.attach(&self.chat.id).await.unwrap();
        self.emit_without_waiting_for_save(EventKind::InteractionRequested(InteractionRequest {
            request: NativeRequestId::new("approval-1"),
            turn: None,
            owner: None,
            item: None,
            kind: InteractionKind::Approval {
                proposed_edits: None,
                description: "Run cargo test".to_owned(),
                reason: None,
                decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
            },
            detail: None,
        }))
        .await;
        tokio::time::timeout(Duration::from_secs(2), async {
            while let Some(update) = view.next().await {
                if let ChatUpdate::Live(live) = update
                    && let Some(interaction) = live.interactions.iter().find(|interaction| {
                        interaction.interaction_id.ends_with(":request:approval-1")
                    })
                {
                    assert_eq!(live.activity, Activity::WaitingForYou);
                    return interaction.interaction_id.clone();
                }
            }
            panic!("the Chat view closed before reporting the approval");
        })
        .await
        .unwrap_or_else(|_| panic!("the live Chat should report the requested approval"))
    }
}

#[tokio::test]
async fn native_recovery_waits_for_a_turn_with_a_pending_approval() {
    let f = Fixture::new(FakeAdapter::codex());
    f.host
        .resume(&f.chat.id, ResumeMode::NativeIfIdle)
        .await
        .unwrap();
    f.emit(EventKind::TurnStarted {
        turn: turn_1(),
        origin: None,
    })
    .await;
    let interaction = f.request_approval().await;

    assert!(matches!(
        f.host.resume(&f.chat.id, ResumeMode::NativeIfIdle).await,
        Err(HostError::Working)
    ));
    let live = f.live().await;
    assert_eq!(live.activity, Activity::WaitingForYou);
    assert_eq!(live.interactions[0].interaction_id, interaction);
    assert_eq!(f.fake.opens().len(), 1);
}

fn start_host(
    path: &std::path::Path,
    storage_up: &Arc<AtomicBool>,
    fake: &FakeAdapter,
) -> ChatHost {
    chat_host_with_memory(
        workspace_opener(path, storage_up),
        vec![Arc::new(fake.clone())],
    )
    .unwrap()
}

/// An opener on one warm pool, as desktop keeps it. A cold pool for every checkout can
/// outlast the wall-clock deadline for saving input when many tests run at once.
fn warm_opener(path: &std::path::Path) -> WorkspaceOpener {
    let session = WorkspaceSession::for_file(path).unwrap();
    Arc::new(move || session.workspace())
}

fn workspace_opener(path: &std::path::Path, storage_up: &Arc<AtomicBool>) -> WorkspaceOpener {
    // Desktop retains its WorkspaceSession between checkouts. Keep the same
    // warm pool here; fixtures that simulate checkout failure supply an opener.
    let session = WorkspaceSession::for_file(path).unwrap();
    let storage_up = storage_up.clone();
    Arc::new(move || {
        if storage_up.load(Ordering::SeqCst) {
            session.workspace()
        } else {
            Err(Error::NoDataDirectory)
        }
    })
}

fn start_durable_host(
    path: &std::path::Path,
    storage_up: &Arc<AtomicBool>,
    fake: &FakeAdapter,
) -> ChatHost {
    ChatHost::new(
        workspace_opener(path, storage_up),
        vec![Arc::new(fake.clone())],
    )
    .unwrap()
}

async fn drain(subscription: &mut Subscription) -> Vec<ChatUpdate> {
    let mut updates = Vec::new();
    while let Ok(Some(update)) =
        tokio::time::timeout(Duration::from_millis(1), subscription.next()).await
    {
        updates.push(update);
    }
    updates
}

fn turn_1() -> NativeTurnId {
    NativeTurnId::new("turn-1")
}

fn turn_ended(turn: NativeTurnId, outcome: TurnOutcome) -> EventKind {
    EventKind::TurnEnded {
        turn,
        outcome,
        submissions: Vec::new(),
    }
}

fn text_delta(text: &str) -> EventKind {
    EventKind::TextDelta {
        turn: turn_1(),
        item: NativeItemId::new("message-1"),
        text: text.to_owned(),
    }
}

fn approve(decision: ApprovalDecision) -> InteractionAnswer {
    InteractionAnswer::Approval(decision)
}

async fn eventually(check: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the Chat did not reach the expected state"));
}

fn checkout_gate(f: &mut Fixture) -> (Arc<AtomicBool>, Arc<AtomicUsize>) {
    let open = warm_opener(&f.path);
    checkout_gate_on(f, open)
}

fn checkout_gate_on(f: &mut Fixture, open: WorkspaceOpener) -> (Arc<AtomicBool>, Arc<AtomicUsize>) {
    let locked = Arc::new(AtomicBool::new(false));
    let attempts = Arc::new(AtomicUsize::new(0));
    let gate = locked.clone();
    let retries = attempts.clone();
    f.host = ChatHost::new(
        Arc::new(move || {
            if gate.load(Ordering::SeqCst) {
                retries.fetch_add(1, Ordering::SeqCst);
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    None,
                )
                .into());
            }
            open()
        }),
        vec![Arc::new(f.fake.clone())],
    )
    .unwrap();
    (locked, attempts)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn normal_startup_recovers_a_turn_accepted_before_workspace_commit() {
    recover_after_exit(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn normal_startup_reuses_the_receipt_after_workspace_commit_before_cleanup() {
    recover_after_exit(true).await;
}

async fn recover_after_exit(after_commit: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "supervisor::save_chat_history_then_exit"])
        .env("TICKETD_CHAT_RECOVERY_TEST_DIRECTORY", dir.path());
    if after_commit {
        command.env("TICKETD_CHAT_RECOVERY_TEST_AFTER_COMMIT", "1");
    }
    let child = command.output().unwrap();
    assert_eq!(
        child.status.code(),
        Some(if after_commit { 24 } else { 23 }),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr),
    );

    let path = dir.path().join("workspace.sqlite3");
    let chat_id = std::fs::read_to_string(dir.path().join("chat-id")).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let previous = workspace.chat_latest_turn(&chat_id).unwrap().unwrap();
    let expected = if after_commit {
        ChatTurnState::Interrupted
    } else {
        ChatTurnState::Completed
    };
    assert_eq!(
        previous.state,
        if after_commit {
            expected
        } else {
            ChatTurnState::Active
        }
    );
    let cutoff = ticketd_core::ChatJournalCutoff::capture(&path).unwrap();
    assert!(cutoff.accepted() > 0);
    assert!(!cutoff.settled().unwrap());
    let original_position = workspace.chat_change_sequence().unwrap();
    let ticket = std::fs::read_to_string(dir.path().join("ticket-reference")).unwrap();
    workspace.act_for_chat(&chat_id).unwrap();
    workspace
        .add_activity(&ticket, "After the ending", Some("codex"))
        .unwrap();
    drop(workspace);

    let fake = FakeAdapter::codex();
    let host = start_durable_host(&path, &Arc::new(AtomicBool::new(true)), &fake);
    let (view, _) = host.attach(&chat_id).await.unwrap();
    assert_eq!(
        view.snapshot
            .items
            .iter()
            .filter(|item| matches!(
                item, ChatItem::Message(message) if message.role == ChatRole::Assistant
                    && message.text == "The build passed." && message.complete
            ))
            .count(),
        1
    );
    assert!(view.snapshot.items.iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.text == "Started 🦀 and finished." && message.complete
    )));
    assert_eq!(
        view.snapshot.items.iter().filter(|item| matches!(
            item, ChatItem::Tool(tool) if tool.name == "Build check" && tool.output.as_deref() == Some("Passed")
        )).count(),
        1
    );
    let workspace = Workspace::open(&path).unwrap();
    let recovered = workspace.chat_latest_turn(&chat_id).unwrap().unwrap();
    assert_eq!(recovered.id, previous.id);
    assert_eq!(recovered.state, expected);
    if after_commit {
        assert_eq!(workspace.chat_change_sequence().unwrap(), original_position);
    } else {
        assert!(workspace.chat_change_sequence().unwrap() > original_position);
    }
    assert!(cutoff.settled().unwrap());
    let receipt = workspace
        .chat_latest_tool_input(&chat_id, AGENT_CHANGES_RECORD_NAME)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<ticketd_core::ChatAgentChange>>(&receipt).unwrap(),
        [ticketd_core::ChatAgentChange::Update {
            reference: ticket,
            excerpt: "Before the ending".into()
        }],
    );
    assert!(fake.opens().is_empty());
    assert!(fake.written().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn save_chat_history_then_exit() {
    let Some(dir) = std::env::var_os("TICKETD_CHAT_RECOVERY_TEST_DIRECTORY") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let path = dir.join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let fake = FakeAdapter::codex();
    let chat = new_chat(&mut workspace, fake.harness().key.as_str(), &dir);
    let ticket = workspace.create_ticket("Record the build").unwrap();
    drop(workspace);
    std::fs::write(dir.join("chat-id"), &chat.id).unwrap();
    std::fs::write(dir.join("ticket-reference"), &ticket.reference).unwrap();
    let after_commit = std::env::var_os("TICKETD_CHAT_RECOVERY_TEST_AFTER_COMMIT").is_some();
    let storage_up = Arc::new(AtomicBool::new(true));
    let host = if after_commit {
        chat_host_before_journal_cleanup(
            workspace_opener(&path, &storage_up),
            vec![Arc::new(fake.clone())],
            |batch| {
                if batch.turn_end.is_some() {
                    std::process::exit(24);
                }
            },
        )
        .unwrap()
    } else {
        start_durable_host(&path, &storage_up, &fake)
    };
    host.send(&chat.id, None, "Check the build", SendMode::Auto)
        .await
        .unwrap();
    eventually(|| {
        Workspace::open(&path)
            .unwrap()
            .chat(&chat.id)
            .unwrap()
            .active_turn
            .is_some()
    })
    .await;
    let mut workspace = Workspace::open(&path).unwrap();
    workspace.act_for_chat(&chat.id).unwrap();
    workspace
        .add_activity(&ticket.reference, "Before the ending", Some("codex"))
        .unwrap();
    drop(workspace);
    let writer = rusqlite::Connection::open(&path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(fake.emit(text_delta("Started 🦀")).await);
    fake.emit(EventKind::ToolUpdated {
        turn: turn_1(),
        item: NativeItemId::new("build"),
        title: "Build check".into(),
        status: ToolStatus::Succeeded,
        output: Some("Passed".into()),
        detail: None,
    })
    .await;
    assert!(fake.emit(text_delta(" and finished.")).await);
    fake.emit(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("final"),
        text: "The build passed.".into(),
    })
    .await;
    let outcome = if after_commit {
        TurnOutcome::Interrupted
    } else {
        TurnOutcome::Completed
    };
    fake.emit(turn_ended(turn_1(), outcome)).await;
    let journal = path.with_extension("sqlite3.chat-journal.sqlite3");
    // Idle and saving also hold while the ending waits in memory. Exit only
    // once the journal holds it, so startup has the ending to replay.
    let ending_journaled = || {
        rusqlite::Connection::open_with_flags(&journal, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|journal| {
                journal.query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat_pending_observations
                     WHERE json_extract(CAST(payload AS TEXT), '$.turn_end') IS NOT NULL)",
                    [],
                    |row| row.get::<_, bool>(0),
                )
            })
            .unwrap_or(false)
    };
    eventually(|| {
        let live = &host.live()[&chat.id];
        live.activity == Activity::Idle
            && live.saving
            && live.problem.is_none()
            && ending_journaled()
    })
    .await;
    if after_commit {
        writer.execute_batch("COMMIT").unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
        panic!("the ending committed without stopping at cleanup");
    }
    std::process::exit(23);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_chat_drains_ordered_history_and_sends_its_queue_after_a_long_workspace_lock() {
    live_chat_drains_ordered_history(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_durable_chat_drains_ordered_history_and_sends_its_queue_after_a_long_workspace_lock() {
    live_chat_drains_ordered_history(true).await;
}

async fn live_chat_drains_ordered_history(durable: bool) {
    let mut f = Fixture::new(FakeAdapter::codex());
    if durable {
        f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    }
    f.send("first").await;
    f.queue("next").await;
    f.wait_for_submissions(1).await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;
    let (_, mut view) = f.host.attach(&f.chat.id).await.unwrap();
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);

    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let locked_at = tokio::time::Instant::now();
    f.emit_without_waiting_for_save(text_delta("Checking the build."))
        .await;
    f.emit_without_waiting_for_save(EventKind::ToolUpdated {
        turn: turn_1(),
        item: NativeItemId::new("build"),
        title: "Build check".into(),
        status: ToolStatus::Succeeded,
        output: Some("Passed".into()),
        detail: None,
    })
    .await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !matches!(view.next().await.unwrap(), ChatUpdate::Text { delta, .. } if delta == "Checking the build.") {}
    })
    .await
    .unwrap_or_else(|_| panic!("live text should reach the view before the write lock clears"));
    tokio::time::timeout(Duration::from_secs(10), async {
        while !matches!(view.next().await.unwrap(), ChatUpdate::Preview(items) if items.iter().any(|item| matches!(item, ChatItem::Tool(tool) if tool.output.as_deref() == Some("Passed")))) {}
    })
    .await
    .unwrap_or_else(|_| panic!("the Step result should reach the view before the write lock clears"));
    let (reopened, _) = f.host.attach(&f.chat.id).await.unwrap();
    assert!(reopened.snapshot.items.iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.text == "Checking the build."
    )));
    assert!(reopened.snapshot.items.iter().any(|item| matches!(
        item, ChatItem::Tool(tool) if tool.output.as_deref() == Some("Passed")
    )));
    let interaction = tokio::time::timeout(Duration::from_secs(10), f.request_approval())
        .await
        .unwrap_or_else(|_| {
            panic!("the live Harness should keep reporting requests under the write lock")
        });
    f.host
        .respond(&f.chat.id, &interaction, approve(ApprovalDecision::Allow))
        .await
        .unwrap();
    f.emit_without_waiting_for_save(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("final"),
        text: "The build passed.".into(),
    })
    .await;
    f.emit_without_waiting_for_save(turn_ended(turn_1(), TurnOutcome::Completed))
        .await;
    tokio::time::sleep_until(locked_at + Duration::from_secs(32)).await;
    let live = &f.host.live()[&f.chat.id];
    assert!(live.running);
    assert!(live.saving);
    assert!(live.problem.is_none());
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);
    assert_eq!(f.submits().len(), 1);

    let cutoff = durable.then(|| ticketd_core::ChatJournalCutoff::capture(&f.path).unwrap());
    if let Some(cutoff) = &cutoff {
        assert!(cutoff.accepted() > 0);
        assert!(!cutoff.settled().unwrap());
    }

    writer.execute_batch("COMMIT").unwrap();
    f.wait_for_submissions(2).await;
    if let Some(cutoff) = &cutoff {
        assert!(cutoff.settled().unwrap());
    }
    assert_eq!(f.turns()[0].state, ChatTurnState::Completed);
    let history: Vec<_> = f
        .items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) if message.role == ChatRole::Assistant => Some(message.text),
            ChatItem::Tool(tool) if tool.name == "Build check" => tool.output,
            ChatItem::Interaction(interaction) => Some(format!("{:?}", interaction.state)),
            _ => None,
        })
        .collect();
    assert_eq!(
        history,
        [
            "Checking the build.",
            "Passed",
            "Answered",
            "The build passed."
        ]
    );
    assert_eq!(f.submits().len(), 2);
    assert_eq!(f.submits()[1].text, "next");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_reaches_the_live_harness_while_workspace_checkout_waits() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let (locked, attempts) = checkout_gate(&mut f);
    f.send("first").await;
    f.queue("keep queued").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;

    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    locked.store(true, Ordering::SeqCst);
    f.emit_without_waiting_for_save(text_delta("Before Stop."))
        .await;
    eventually(|| attempts.load(Ordering::SeqCst) > 0).await;
    tokio::time::timeout(Duration::from_secs(2), f.host.stop(&f.chat.id))
        .await
        .unwrap_or_else(|_| {
            panic!("Stop should reach the running Harness before checkout succeeds")
        })
        .unwrap();
    eventually(|| {
        f.host.live()[&f.chat.id].stop.is_some()
            && f.fake.written().iter().any(|written| {
                matches!(written, Written::Interrupt(request) if request.expected_turn == turn_1())
            })
    })
    .await;
    f.emit_without_waiting_for_save(turn_ended(turn_1(), TurnOutcome::Interrupted))
        .await;
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);

    locked.store(false, Ordering::SeqCst);
    writer.execute_batch("COMMIT").unwrap();
    eventually(|| f.turns()[0].state == ChatTurnState::Interrupted).await;
    assert_eq!(f.queued(), ["keep queued"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_delayed_turn_receipt_excludes_later_writes_even_if_the_cutoff_was_unavailable() {
    use ticketd_core::ChatAgentChange;

    for missing in [false, true] {
        let mut f = Fixture::new(FakeAdapter::codex());
        // A pool of its own for every checkout: a warm one keeps holding the file lock
        // that this test takes.
        let path = f.path.clone();
        let (locked, attempts) = checkout_gate_on(
            &mut f,
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        );
        let ticket = f.core().create_ticket("Reset email").unwrap();
        // Keep the WAL open as a warm Workspace does, without taking the file lock
        // used to make the end boundary unavailable in one variant.
        let database = rusqlite::Connection::open(&f.path).unwrap();
        assert_eq!(
            database
                .pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))
                .unwrap(),
            "wal"
        );
        database
            .query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap();
        f.send("Update the ticket").await;
        eventually(|| {
            f.turns()
                .first()
                .is_some_and(|turn| turn.state == ChatTurnState::Active)
        })
        .await;
        let before = {
            let mut writer = f.core();
            writer.act_for_chat(&f.chat.id).unwrap();
            writer
                .add_activity(&ticket.reference, "Before the end", Some("codex"))
                .unwrap()
        };
        if missing {
            // The conservative fallback excludes a write tied with the end time.
            eventually(|| {
                database
                    .query_row(
                        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now') > ?1",
                        [&before.reported_at],
                        |row| row.get(0),
                    )
                    .unwrap()
            })
            .await;
        }

        locked.store(true, Ordering::SeqCst);
        let exclusive = if missing {
            let lock_path = f.path.with_extension("sqlite3.lock");
            let file = std::fs::File::options()
                .read(true)
                .write(true)
                .open(lock_path)
                .unwrap();
            // The fixture releases each Workspace use before the next event.
            eventually(|| file.try_lock().is_ok()).await;
            Some(file)
        } else {
            None
        };
        f.emit_without_waiting_for_save(turn_ended(turn_1(), TurnOutcome::Completed))
            .await;
        eventually(|| {
            let live = &f.host.live()[&f.chat.id];
            live.activity == Activity::Idle && live.saving && attempts.load(Ordering::SeqCst) > 0
        })
        .await;
        drop(exclusive);
        assert_eq!(f.turns()[0].state, ChatTurnState::Active);
        let after = {
            let mut writer = f.core();
            writer.act_for_chat(&f.chat.id).unwrap();
            writer
                .add_activity(&ticket.reference, "After the end", Some("codex"))
                .unwrap()
        };
        if !missing {
            // A timestamp alone could credit both writes. Only the original feed
            // head distinguishes a later write with the same timestamp.
            database
                .execute(
                    "UPDATE activities SET reported_at = ?1 WHERE id = ?2",
                    [&before.reported_at, &after.id],
                )
                .unwrap();
        }
        locked.store(false, Ordering::SeqCst);
        eventually(|| f.turns()[0].state == ChatTurnState::Completed).await;
        let record = f
            .core()
            .chat_latest_tool_input(&f.chat.id, AGENT_CHANGES_RECORD_NAME)
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<ChatAgentChange>>(&record).unwrap(),
            [ChatAgentChange::Update {
                reference: ticket.reference,
                excerpt: "Before the end".into()
            }],
        );
        assert_eq!(
            f.items().iter().any(|item| matches!(item, ChatItem::Notice(notice) if notice.text.contains("Ticket attribution") && notice.text.contains("incomplete"))),
            missing,
        );
    }
}

#[tokio::test]
async fn opening_a_workspace_from_before_the_journal_preserves_its_chat_and_queued_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 126).unwrap();
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute(
        "INSERT INTO chats (id, harness, execution_folder)
         VALUES ('legacy-chat', 'codex', ?1)",
        [directory.path().to_string_lossy().as_ref()],
    )
    .unwrap();
    old.execute_batch(
        "INSERT INTO chat_messages (id, chat_id, position, role, text, complete)
         VALUES ('legacy-input', 'legacy-chat', 1, 'user', 'Existing queued input', 1);
         INSERT INTO chat_attachments (id, message_id, position, name, media_type, bytes)
         VALUES ('legacy-file', 'legacy-input', 0, 'saved.txt', 'text/plain', X'736e617073686f74');",
    )
    .unwrap();
    drop(old);

    let fake = FakeAdapter::codex();
    let storage_up = Arc::new(AtomicBool::new(true));
    let host = start_durable_host(&path, &storage_up, &fake);
    let (reopened, _) = host.attach("legacy-chat").await.unwrap();
    let workspace = WorkspaceSession::for_file(&path)
        .unwrap()
        .workspace()
        .unwrap();
    let queued = workspace.chat_queue("legacy-chat").unwrap();
    assert_eq!(queued.len(), 1);
    let input = &queued[0];
    assert_eq!(input.id, "legacy-input");
    assert_eq!(input.text, "Existing queued input");
    assert_eq!(input.attachments[0].id, "legacy-file");
    assert_eq!(input.attachments[0].name, "saved.txt");
    assert_eq!(reopened.snapshot.items, [ChatItem::Message(input.clone())]);
    assert!(
        workspace
            .chat_message_attachment_contents("legacy-chat", "legacy-input")
            .unwrap()
            == [saved_file()]
    );
    assert!(fake.written().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn workspace_contention_rejects_queue_input_promptly_and_the_same_request_can_retry() {
    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    f.send("first").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;

    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    f.emit_without_waiting_for_save(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("before-retry"),
        text: "Progress during the lock".into(),
    })
    .await;
    eventually(|| f.host.live()[&f.chat.id].saving).await;
    let queue = || {
        f.host
            .send(&f.chat.id, Some("queue-command"), "second", SendMode::Queue)
    };
    // Well below WORKSPACE_BUSY_TIMEOUT (10s), with headroom above
    // the input checkout and SEND_INPUT_BUSY_TIMEOUT (400ms) on loaded CI VMs.
    let failure = tokio::time::timeout(Duration::from_secs(3), queue())
        .await
        .expect("a busy Workspace does not hold the Chat actor")
        .unwrap_err();
    assert!(matches!(failure, HostError::Core(error)
        if error.kind() == ticketd_core::FailureKind::WorkspaceLocked
    ));
    assert!(f.host.live()[&f.chat.id].running);
    assert!(f.host.live()[&f.chat.id].problem.is_none());
    assert!(
        !f.fake
            .written()
            .iter()
            .any(|entry| matches!(entry, Written::Close(_)))
    );

    writer.execute_batch("COMMIT").unwrap();
    let saved = queue().await.unwrap();
    assert_eq!(queue().await.unwrap(), saved);
    assert_eq!(f.queued(), ["second"]);
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.wait_for_submissions(2).await[1].text, "second");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_waits_through_brief_workspace_commit_contention() {
    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    // Simulate a brief concurrent SQLite write (such as another Chat's
    // synchronous=FULL journal commit on Windows) that exceeds a single 25ms retry.
    let path = f.path.clone();
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        locked_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(75));
        writer.execute_batch("COMMIT").unwrap();
    });
    locked_rx.recv().unwrap();

    let saved = f
        .host
        .send(&f.chat.id, None, "during brief commit", SendMode::Auto)
        .await
        .unwrap();
    holder.join().unwrap();
    assert_eq!(saved.text, "during brief commit");
}

/// Every checkout takes `delay`, as on a slow disk or under a virus scanner.
fn slow_checkout(f: &mut Fixture, delay: Duration) {
    let session = WorkspaceSession::for_file(&f.path).unwrap();
    f.host = chat_host_with_memory(
        Arc::new(move || {
            std::thread::sleep(delay);
            session.workspace()
        }),
        vec![Arc::new(f.fake.clone())],
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_reaches_the_harness_when_every_checkout_is_slower_than_the_queue_read_limit() {
    let mut f = Fixture::new(FakeAdapter::codex());
    slow_checkout(&mut f, Duration::from_millis(300));
    f.host
        .send(&f.chat.id, None, "first", SendMode::Auto)
        .await
        .unwrap();
    // About 2 s here; the bound only has to hold on a busy machine.
    tokio::time::timeout(Duration::from_secs(20), f.fake.wait_for_submissions(1))
        .await
        .expect("a slow Workspace delays the message; it does not keep it");
    assert_eq!(f.submits()[0].text, "first");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_the_workspace_keeps_the_old_journal_tail_unsettled() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let copy = f._dir.path().join("older-copy.sqlite3");
    f.core().backup(&copy).unwrap();
    let (locked, attempts) = checkout_gate(&mut f);
    f.send("first").await;
    f.queue("keep this input in the original").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;

    let safety_cutoff = ticketd_core::ChatJournalCutoff::capture(&f.path)
        .unwrap()
        .wait_for_settlement(|| {})
        .unwrap();
    locked.store(true, Ordering::SeqCst);
    f.emit_without_waiting_for_save(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("after-backup"),
        text: "Only the original Workspace accepted this.".into(),
    })
    .await;
    f.emit_without_waiting_for_save(turn_ended(turn_1(), TurnOutcome::Completed))
        .await;
    eventually(|| {
        let live = &f.host.live()[&f.chat.id];
        attempts.load(Ordering::SeqCst) > 0 && live.activity == Activity::Idle && live.saving
    })
    .await;
    let original = ticketd_core::ChatJournalCutoff::capture(&f.path).unwrap();
    assert!(original.accepted() > 0);
    assert!(!original.settled().unwrap());

    Workspace::restore_at_cutoff(&f.path, &copy, &safety_cutoff).unwrap();
    locked.store(false, Ordering::SeqCst);
    eventually(|| {
        matches!(
            f.host.live().get(&f.chat.id).and_then(|live| live.problem.as_ref()),
            Some(ChatProblem::StorageFailed { detail }) if detail.contains("Workspace was replaced")
        )
    })
    .await;
    let (restored, _) = f.host.attach(&f.chat.id).await.unwrap();
    assert!(restored.snapshot.items.is_empty());
    assert!(f.queued().is_empty());
    assert_eq!(f.submits().len(), 1);
    assert!(original.verify_workspace(&f.core()).is_err());
    assert!(!original.settled().unwrap());
    assert_eq!(
        ticketd_core::ChatJournalCutoff::capture(&f.path)
            .unwrap()
            .accepted(),
        0
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_sidecar_keeps_both_chats_and_live_stop_responsive() {
    use std::sync::Mutex;
    use ticketd_core::{ChatJournalCutoff, ChatObservation};

    let mut f = Fixture::new(FakeAdapter::codex());
    let second_harness = FakeAdapter::new(
        &ticketd_core::harnesses::CLAUDE_CODE,
        Capabilities {
            steering: Capability::Unknown {
                reason: "no steering in this test".into(),
            },
        },
    );
    let second = new_chat(
        &mut f.core(),
        second_harness.harness().key.as_str(),
        f._dir.path(),
    );
    let (ready, reading) = tokio::sync::oneshot::channel();
    let ready = Mutex::new(Some(ready));
    let sidecar = f.path.with_extension("sqlite3.chat-journal.sqlite3");
    f.host = chat_host_before_journal_cleanup(
        workspace_opener(&f.path, &f.storage_up),
        vec![Arc::new(f.fake.clone()), Arc::new(second_harness.clone())],
        move |batch| {
            if batch.observations.iter().any(|observation| {
                matches!(
                    observation,
                    ChatObservation::AssistantText { text, .. } if text == "Hold retirement"
                )
            }) && let Some(ready) = ready.lock().unwrap().take()
            {
                let reader = rusqlite::Connection::open(&sidecar).unwrap();
                reader.execute_batch("BEGIN").unwrap();
                reader
                    .query_row(
                        "SELECT count(*) FROM chat_pending_observations",
                        [],
                        |row| row.get::<_, usize>(0),
                    )
                    .unwrap();
                assert!(ready.send(reader).is_ok());
            }
        },
    )
    .unwrap();

    f.send("first Chat").await;
    // The second Send should start before the deliberate sidecar lock, once the
    // first Chat's startup writes have settled.
    eventually(|| f.core().chat(&f.chat.id).unwrap().active_turn.is_some() && f.journal_settled())
        .await;
    f.host
        .send(&second.id, None, "second Chat", SendMode::Auto)
        .await
        .unwrap();
    eventually(|| {
        f.core().chat(&f.chat.id).unwrap().active_turn.is_some()
            && f.core().chat(&second.id).unwrap().active_turn.is_some()
            && f.journal_settled()
    })
    .await;
    let (_, mut view) = f.host.attach(&second.id).await.unwrap();

    f.emit_without_waiting_for_save(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("hold"),
        text: "Hold retirement".into(),
    })
    .await;
    let reader = tokio::time::timeout(Duration::from_secs(3), reading)
        .await
        .expect("the first accepted batch should reach retirement")
        .unwrap();
    let cutoff = ChatJournalCutoff::capture(&f.path).unwrap();
    assert!(!cutoff.settled().unwrap());
    assert!(second_harness.emit(text_delta("before the Step")).await);
    assert!(
        second_harness
            .emit(EventKind::ToolUpdated {
                turn: turn_1(),
                item: NativeItemId::new("step"),
                title: "Build check".into(),
                status: ToolStatus::Succeeded,
                output: Some("Passed".into()),
                detail: None,
            })
            .await
    );
    assert!(second_harness.emit(text_delta(" and after it")).await);
    tokio::time::timeout(Duration::from_secs(2), async {
        while !matches!(view.next().await.unwrap(), ChatUpdate::Text { delta, .. } if delta.contains("after it")) {}
    })
    .await
    .expect("live text should continue while the local journal is busy");
    let (reattached, mut view) = f.host.attach(&second.id).await.unwrap();
    assert!(!reattached.snapshot.earlier);
    assert!(reattached.snapshot.items.iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.role == ChatRole::User && message.text == "second Chat"
    )));
    let response = reattached
        .snapshot
        .items
        .iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.role == ChatRole::Assistant => Some(message),
            _ => None,
        })
        .unwrap();
    assert_eq!(response.text, "before the Step and after it");
    assert!(!response.complete);
    assert!(reattached.snapshot.items.iter().any(|item| matches!(
        item, ChatItem::Tool(tool) if tool.position > response.position && tool.output.as_deref() == Some("Passed")
    )));
    assert_eq!(
        ChatJournalCutoff::capture(&f.path).unwrap().accepted(),
        cutoff.accepted()
    );
    assert!(second_harness.emit(text_delta(" again")).await);
    tokio::time::timeout(Duration::from_secs(2), async {
        while !matches!(view.next().await.unwrap(), ChatUpdate::Text { message_id, delta, .. } if message_id == response.id && delta == " again") {}
    })
    .await
    .expect("the reattached view should receive only the new text");
    assert!(
        second_harness
            .emit(EventKind::MessageCompleted {
                turn: turn_1(),
                item: NativeItemId::new("message-1"),
                text: "The build passed.".into(),
            })
            .await
    );

    // Ordinary Queue input and Stop must both leave the actor available while
    // the earlier history still cannot be admitted.
    tokio::time::timeout(
        Duration::from_secs(2),
        f.host
            .send(&second.id, None, "keep queued", SendMode::Queue),
    )
    .await
    .expect("Queue should return before the journal can accept history")
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), f.host.stop(&second.id))
        .await
        .expect("Stop should reach the live Harness before the reader releases")
        .unwrap();
    eventually(|| {
        second_harness.written().iter().any(|written| {
            matches!(
                written,
                Written::Interrupt(request) if request.expected_turn == turn_1()
            )
        })
    })
    .await;
    assert!(
        second_harness
            .emit(turn_ended(turn_1(), TurnOutcome::Interrupted))
            .await
    );
    eventually(|| {
        let live = &f.host.live()[&second.id];
        live.saving && live.activity == Activity::Idle && live.problem.is_none()
    })
    .await;
    assert_eq!(
        ChatJournalCutoff::capture(&f.path).unwrap().accepted(),
        cutoff.accepted()
    );
    let start = reattached.snapshot.items.first().map(ChatItem::position);
    let (paged, _) = f
        .host
        .attach_with_history(&second.id, start, true)
        .await
        .unwrap();
    let responses: Vec<_> = paged
        .snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) if message.role == ChatRole::Assistant => {
                Some((message.id.as_str(), message.text.as_str(), message.complete))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        responses,
        [(response.id.as_str(), "The build passed.", true)]
    );
    assert_eq!(
        ChatJournalCutoff::capture(&f.path).unwrap().accepted(),
        cutoff.accepted()
    );
    assert_eq!(
        f.core().chat_queue(&second.id).unwrap()[0].text,
        "keep queued"
    );
    assert!(
        f.fake
            .written()
            .iter()
            .all(|entry| !matches!(entry, Written::Close(_) | Written::Interrupt(_)))
    );
    assert!(
        second_harness
            .written()
            .iter()
            .all(|entry| !matches!(entry, Written::Close(_)))
    );

    reader.execute_batch("COMMIT").unwrap();
    eventually(|| !f.host.live()[&second.id].saving).await;
    assert!(cutoff.settled().unwrap());
    assert!(f.core().chat(&second.id).unwrap().queue_paused);
    assert_eq!(
        f.core().chat_queue(&second.id).unwrap()[0].text,
        "keep queued"
    );
    let snapshot = f.core().chat_snapshot(&second.id, 500).unwrap();
    let saved = snapshot
        .items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Turn(turn) => Some(format!("{:?}", TurnEnding::of(&turn))),
            ChatItem::Message(message) if message.role == ChatRole::Assistant => Some(message.text),
            ChatItem::Tool(tool) if tool.name == "Build check" => tool.output,
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        saved,
        ["Some(StoppedByPerson)", "The build passed.", "Passed"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unavailable_journal_keeps_the_accepted_prefix_and_holds_dispatch() {
    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    f.send("first").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
            && f.journal_settled()
    })
    .await;
    f.queue("keep queued").await;
    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let before = ticketd_core::ChatJournalCutoff::capture(&f.path)
        .unwrap()
        .accepted();
    f.emit_without_waiting_for_save(EventKind::ToolUpdated {
        turn: turn_1(),
        item: NativeItemId::new("retained"),
        title: "Retained Step".into(),
        status: ToolStatus::Succeeded,
        output: Some("Saved independently".into()),
        detail: None,
    })
    .await;
    eventually(|| {
        ticketd_core::ChatJournalCutoff::capture(&f.path)
            .is_ok_and(|cutoff| cutoff.accepted() > before)
    })
    .await;
    let cutoff = ticketd_core::ChatJournalCutoff::capture(&f.path).unwrap();
    assert!(!cutoff.settled().unwrap());

    // A durable write error stops admission before the host can acknowledge
    // any new observation.
    let journal_path = f.path.with_extension("sqlite3.chat-journal.sqlite3");
    let journal_writer = rusqlite::Connection::open(journal_path).unwrap();
    journal_writer
        .execute_batch(
            "CREATE TRIGGER reject_observations BEFORE INSERT ON chat_pending_observations
             BEGIN SELECT RAISE(ABORT, 'test failure writing the journal'); END",
        )
        .unwrap();
    f.emit_without_waiting_for_save(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("rejected"),
        text: "Recording is unavailable".into(),
    })
    .await;
    eventually(|| matches!(
        &f.host.live()[&f.chat.id].problem,
        Some(ChatProblem::StorageFailed { detail }) if detail.contains("local Chat journal") && detail.contains("retry")
    )).await;
    assert_eq!(f.submits().len(), 1);

    journal_writer
        .execute_batch("DROP TRIGGER reject_observations")
        .unwrap();
    writer.execute_batch("ROLLBACK").unwrap();
    f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
    f.host.recover_storage(&f.chat.id).await.unwrap();
    eventually(|| !f.host.live()[&f.chat.id].saving).await;
    assert!(cutoff.settled().unwrap());
    assert!(f.items().iter().any(|item| matches!(
        item, ChatItem::Tool(tool) if tool.name == "Retained Step"
    )));
    assert!(!f.items().iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.text == "Recording is unavailable"
    )));
    assert_eq!(f.queued(), ["keep queued"]);
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn streamed_checkpoints_use_the_pending_budget_once_and_keep_committed_metadata() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    f.host = chat_host_with_durable_pending_bytes(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone())],
        320 * 1024,
    )
    .unwrap();
    f.send("first").await;
    f.wait_for_submissions(1).await;
    let step = |status, output| EventKind::ToolUpdated {
        turn: turn_1(),
        item: NativeItemId::new("step"),
        title: "Read file".into(),
        status,
        output,
        detail: None,
    };
    let read_items = |items: Vec<ChatItem>| {
        let mut message = None;
        let mut tool = None;
        for item in items {
            match item {
                ChatItem::Message(item) if item.role == ChatRole::Assistant => message = Some(item),
                ChatItem::Tool(item) if item.name == "Read file" => tool = Some(item),
                _ => {}
            }
        }
        message.zip(tool)
    };
    f.emit(text_delta("Prefix: 🦀")).await;
    f.emit(step(ToolStatus::Running, None)).await;
    eventually(|| read_items(f.items()).is_some()).await;
    let (before, step_before) = read_items(f.items()).unwrap();
    assert_eq!(before.text, "Prefix: 🦀");
    assert!(!before.created_at.is_empty());
    assert!(step_before.started_at.is_some());
    let (_, _updates) = f.host.attach(&f.chat.id).await.unwrap();

    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let before_lock = ticketd_core::ChatJournalCutoff::capture(&f.path)
        .unwrap()
        .accepted();
    let section = "é".repeat(32 * 1024);
    for _ in 0..2 {
        f.emit_without_waiting_for_save(text_delta(&section)).await;
    }
    f.emit_without_waiting_for_save(step(ToolStatus::Succeeded, Some("Read result".into())))
        .await;
    for _ in 0..2 {
        f.emit_without_waiting_for_save(text_delta(&section)).await;
    }
    // Four text checkpoints and the interleaved Step completion have been admitted.
    eventually(|| {
        ticketd_core::ChatJournalCutoff::capture(&f.path)
            .is_ok_and(|cutoff| cutoff.accepted() >= before_lock + 5)
    })
    .await;
    let (view, _updates) = f.host.attach(&f.chat.id).await.unwrap();
    assert!(view.live.saving);
    assert_eq!(view.live.problem, None);
    let (preview, step_preview) = read_items(view.snapshot.items).unwrap();
    let expected = format!("{}{}", before.text, section.repeat(4));
    assert_eq!(preview.text, expected);
    assert_eq!(
        (preview.position, preview.created_at),
        (before.position, before.created_at)
    );
    assert_eq!(step_preview.state, ChatToolState::Completed);
    assert_eq!(step_preview.output.as_deref(), Some("Read result"));
    assert_eq!(
        (step_preview.position, step_preview.started_at),
        (step_before.position, step_before.started_at)
    );

    writer.execute_batch("ROLLBACK").unwrap();
    eventually(|| {
        read_items(f.items()).is_some_and(|(message, tool)| {
            message.text == expected && tool.state == ChatToolState::Completed
        })
    })
    .await;
    f.emit(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("message-1"),
        text: "Authoritative final response.".into(),
    })
    .await;
    eventually(|| {
        read_items(f.items()).is_some_and(|(message, _)| {
            message.complete && message.text == "Authoritative final response."
        })
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn storage_failure_reports_cleanup_only_when_exit_is_unconfirmed() {
    for (outcome, cleanup_warning) in [
        (CloseOutcome::Confirmed { exit_code: Some(0) }, false),
        (
            CloseOutcome::Unconfirmed {
                reason: "process still running".into(),
            },
            true,
        ),
    ] {
        let mut f = Fixture::new(FakeAdapter::codex());
        let path = f.path.clone();
        f.host = chat_host_with_durable_pending_bytes(
            warm_opener(&path),
            vec![Arc::new(f.fake.clone())],
            4 * 1024,
        )
        .unwrap();
        f.send("first").await;
        f.wait_for_submissions(1).await;
        f.fake.set_close_outcome(outcome);
        f.fake.script_interrupt(InterruptOutcome::Unconfirmed);
        f.emit(EventKind::MessageCompleted {
            turn: turn_1(),
            item: NativeItemId::new("message-1"),
            text: "x".repeat(8 * 1024),
        })
        .await;
        eventually(|| {
            f.host.live().get(&f.chat.id).is_some_and(|live| {
                !live.running && matches!(&live.problem, Some(ChatProblem::StorageFailed { .. }))
            })
        })
        .await;
        let Some(ChatProblem::StorageFailed { detail }) = f.live().await.problem else {
            panic!("the Chat should still report its storage failure");
        };
        assert!(detail.contains("local limit"));
        assert_eq!(
            detail.contains("Stopping the harness was not confirmed"),
            cleanup_warning
        );
        assert_eq!(detail.contains("process still running"), cleanup_warning);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_pending_store_reports_the_failure_and_preserves_accepted_history_and_queue() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    f.host = chat_host_with_durable_pending_bytes(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone())],
        4 * 1024,
    )
    .unwrap();
    f.send("first").await;
    f.queue("keep queued").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;
    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();

    let accepted_before_tool = ticketd_core::ChatJournalCutoff::capture(&f.path)
        .unwrap()
        .accepted();
    for (id, title, output) in [
        ("first", "Accepted Step", "saved output".to_owned()),
        ("too-large", "Unaccepted Step", "x".repeat(4 * 1024)),
    ] {
        f.emit_without_waiting_for_save(EventKind::ToolUpdated {
            turn: turn_1(),
            item: NativeItemId::new(id),
            title: title.to_owned(),
            status: ToolStatus::Succeeded,
            output: Some(output),
            detail: None,
        })
        .await;
        if id == "first" {
            eventually(|| {
                ticketd_core::ChatJournalCutoff::capture(&f.path)
                    .is_ok_and(|cutoff| cutoff.accepted() > accepted_before_tool)
            })
            .await;
        }
    }
    eventually(|| {
        matches!(
            &f.host.live()[&f.chat.id].problem,
            Some(ChatProblem::StorageFailed { detail }) if detail.contains("local limit")
        )
    })
    .await;
    assert_eq!(f.submits().len(), 1);

    let cutoff = ticketd_core::ChatJournalCutoff::capture(&f.path).unwrap();
    assert!(!cutoff.settled().unwrap());
    writer.execute_batch("COMMIT").unwrap();
    // The accepted prefix saves independently of the Harness interrupt and exit.
    eventually(|| cutoff.settled().is_ok_and(|settled| settled)).await;
    assert!(f.items().iter().any(|item| matches!(
        item, ChatItem::Tool(tool) if tool.name == "Accepted Step"
    )));
    assert!(!f.items().iter().any(|item| matches!(
        item, ChatItem::Tool(tool) if tool.name == "Unaccepted Step"
    )));
    assert_eq!(f.queued(), ["keep queued"]);
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn input_is_recorded_as_possibly_submitted_before_the_write_and_acknowledged_after() {
    let f = Fixture::new(FakeAdapter::codex());
    let reply = f.fake.hold_next_submit();

    let input = f.send("hello").await;

    let attempt = f.message(&input.id).attempts[0].clone();
    assert_eq!(attempt.delivery, ChatDelivery::Possible);
    assert_eq!(f.submits()[0].submission, SubmissionId(attempt.id.clone()));
    assert_eq!(f.submits()[0].text, "hello");

    reply.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;

    let attempt = f.message(&input.id).attempts[0].clone();
    let turn = f.core().chat(&f.chat.id).unwrap().active_turn.unwrap();
    assert_eq!(attempt.delivery, ChatDelivery::Acknowledged);
    assert_eq!(attempt.turn_id, Some(turn.id));
    assert_eq!(turn.native_turn_id.as_deref(), Some("turn-1"));
}

#[tokio::test(start_paused = true)]
async fn the_host_dispatches_a_saved_screenshot_as_one_message() {
    let f = Fixture::new(FakeAdapter::codex());
    let reply = f.fake.hold_next_submit();
    let image = ticketd_core::ChatAttachmentContent::from_image_data_url(
        "Screenshot.png",
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    )
    .unwrap();

    let saved = f
        .host
        .send_with_attachments(&f.chat.id, None, "", SendMode::Auto, vec![image.clone()])
        .await
        .unwrap();
    settle(&f.host).await;

    let retained = f.message(&saved.id);
    let submissions = f.submits();
    let [sent] = submissions.as_slice() else {
        panic!("expected one submission, got {submissions:?}");
    };
    assert_eq!(retained.attempts[0].delivery, ChatDelivery::Possible);
    assert_eq!(
        sent.submission,
        SubmissionId(retained.attempts[0].id.clone())
    );
    assert_eq!(sent.text, "");
    assert_eq!(sent.attachments.as_slice(), std::slice::from_ref(&image));
    assert_eq!(
        f.core()
            .chat_attachment_content(&f.chat.id, &retained.attachments[0].id)
            .unwrap(),
        image
    );

    reply.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;
    assert_eq!(
        f.message(&saved.id).standing(),
        ticketd_core::ChatInputStanding::Delivered
    );
}

#[tokio::test(start_paused = true)]
async fn new_chats_picks_open_the_first_session() {
    let f = Fixture::new(FakeAdapter::codex());
    let picks = StartSettings {
        model: Some("gpt-b".to_owned()),
        effort: Some("high".to_owned()),
        ..StartSettings::default()
    };
    f.host.start_with(&f.chat.id, picks.clone()).await.unwrap();

    f.send("hello").await;

    assert_eq!(f.fake.opens()[0].settings, picks);
}

#[tokio::test(start_paused = true)]
async fn picks_survive_a_failed_first_start_and_a_restart() {
    let f = Fixture::new(FakeAdapter::codex());
    let chat = f
        .core()
        .create_chat_for_first_message(
            "picked:chat",
            NewChat {
                title: None,
                harness: f.fake.harness().key.as_str().to_owned(),
                execution_folder: f._dir.path().to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
            ChatStartPicks {
                model: Some("gpt-b"),
                effort: Some("low"),
                ..ChatStartPicks::default()
            },
            "make the button blue",
            &[],
        )
        .unwrap();
    let picks = StartSettings {
        model: Some("gpt-b".to_owned()),
        effort: Some("low".to_owned()),
        ..StartSettings::default()
    };
    f.host.start_with(&chat.id, picks.clone()).await.unwrap();
    f.fake.fail_next_open(Problem {
        kind: ProblemKind::Other,
        message: "the harness did not start".to_owned(),
        detail: None,
        resets_at: None,
    });
    let _ = f
        .host
        .send(&chat.id, None, "make the button blue", SendMode::Auto)
        .await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    f.host.quit().await;

    let after_restart = start_host(&f.path, &f.storage_up, &f.fake);
    after_restart
        .resume(&chat.id, ResumeMode::Native)
        .await
        .unwrap();

    assert_eq!(f.fake.opens().last().unwrap().settings, picks);
}

#[tokio::test(start_paused = true)]
async fn process_loss_after_the_write_leaves_the_attempt_uncertain_and_nothing_is_resent() {
    let f = Fixture::new(FakeAdapter::codex());
    let reply = f.fake.hold_next_submit();
    let input = f.send("hello").await;
    f.queue("next").await;

    f.fake.lose_process().await;
    settle(&f.host).await;
    reply.send(SubmitReply::Acknowledge).unwrap();
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    assert_eq!(
        f.message(&input.id).attempts[0].delivery,
        ChatDelivery::Uncertain
    );
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.queued(), ["next"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::RuntimeLost { .. })
    ));
}

#[tokio::test(start_paused = true)]
async fn a_crash_between_recording_and_writing_is_uncertain_after_restart_and_not_sent() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let input = core.save_chat_input(None, &f.chat.id, "hello").unwrap();
    core.record_chat_submission(&f.chat.id, &input.id, "a1", ChatSubmissionIntent::NewTurn)
        .unwrap();
    let queued = core
        .save_chat_input_with_attachments(
            None,
            &f.chat.id,
            "queued before the crash",
            &[saved_file()],
        )
        .unwrap();
    drop(core);

    // The fixture's host from here on, so that `emit` waits for this one's saves.
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    let (view, _subscription) = f.host.attach(&f.chat.id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    assert_eq!(view.live.activity, Activity::Idle);
    assert_eq!(
        f.message(&input.id).attempts[0].delivery,
        ChatDelivery::Uncertain
    );
    assert_eq!(f.queued(), ["queued before the crash"]);
    assert_eq!(f.fake.opens(), vec![]);
    assert_eq!(f.fake.written(), vec![]);

    // Later work carries the queued and the new input, in the order they were saved,
    // never the input whose delivery is uncertain.
    let after = f
        .host
        .send(&f.chat.id, None, "after the restart", SendMode::Auto);
    after.await.unwrap();
    settle(&f.host).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.submits();
    assert_eq!(submits[0].attachments, [saved_file()]);
    assert_eq!(f.message(&queued.id).attachments, queued.attachments);
    let sent: Vec<_> = submits.into_iter().map(|sent| sent.text).collect();
    assert_eq!(sent, ["queued before the crash", "after the restart"]);
    let attempts = f.message(&input.id).attempts;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].delivery, ChatDelivery::Uncertain);
}

#[tokio::test(start_paused = true)]
async fn a_late_acknowledgment_settles_the_same_attempt_and_the_queue_then_continues() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.script_submit(SubmitReply::Timeout);
    let input = f.send("first").await;
    f.queue("second").await;
    tokio::time::sleep(Duration::from_secs(60)).await;

    let attempt = f.message(&input.id).attempts[0].clone();
    assert_eq!(attempt.delivery, ChatDelivery::Possible);
    assert!(f.live().await.delivery_unconfirmed);
    assert_eq!(f.submits().len(), 1);

    let late = NativeTurnId::new("turn-late");
    f.emit(EventKind::SubmissionEvidence {
        submission: SubmissionId(attempt.id),
        evidence: DeliveryEvidence::Acknowledged { turn: late.clone() },
    })
    .await;
    let attempts = f.message(&input.id).attempts;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].delivery, ChatDelivery::Acknowledged);
    assert!(attempts[0].turn_id.is_some());

    f.emit(turn_ended(late, TurnOutcome::Completed)).await;
    let submits = f.submits();
    assert_eq!(submits.len(), 2);
    assert_eq!(submits[1].text, "second");
    assert_eq!(submits[1].kind, SubmissionKind::StartTurn);
}

#[tokio::test(start_paused = true)]
async fn a_claude_like_harness_never_acknowledges_a_new_turn_so_it_stays_unconfirmed_until_processed()
 {
    let f = Fixture::new(FakeAdapter::claude());
    let input = f.send("first").await;
    f.queue("second").await;

    // The harness took the input and said nothing more: possibly delivered, not
    // acknowledged, and nothing else is sent while it is unconfirmed.
    let attempt = f.message(&input.id).attempts[0].clone();
    assert_eq!(attempt.delivery, ChatDelivery::Possible);
    assert!(f.live().await.delivery_unconfirmed);
    assert_eq!(f.submits().len(), 1);

    // Processing correlates the input with a turn, which is only known now. It is
    // evidence the input arrived, not an acknowledgment.
    f.emit(EventKind::TurnStarted {
        turn: turn_1(),
        origin: None,
    })
    .await;
    f.emit(EventKind::SubmissionEvidence {
        submission: SubmissionId(attempt.id),
        evidence: DeliveryEvidence::Processing { turn: turn_1() },
    })
    .await;
    let attempts = f.message(&input.id).attempts;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].delivery, ChatDelivery::Possible);
    assert!(attempts[0].turn_id.is_some());
    assert!(!f.live().await.delivery_unconfirmed);
    assert_eq!(f.submits().len(), 1);

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.submits();
    assert_eq!(submits.len(), 2);
    assert_eq!(submits[1].text, "second");
}

#[tokio::test(start_paused = true)]
async fn sending_during_a_turn_steers_it_when_the_harness_supports_steering() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    assert!(f.live().await.steering.is_some());

    let proof = f.fake.opens()[0].secret;
    let claims = ticketd_core::app_channel::CallerClaims::default();
    let admit = || f.host.admit_caller(proof, &claims).unwrap().caller();
    let initial = admit();
    assert_eq!(initial.turn_id.as_deref(), Some(f.turns()[0].id.as_str()));

    let steer = f.send("also this").await;

    assert_eq!(
        f.submits()[1].kind,
        SubmissionKind::Steer {
            expected_turn: turn_1()
        }
    );
    let attempt = f.message(&steer.id).attempts[0].clone();
    assert_eq!(attempt.intent, ChatSubmissionIntent::Steer);
    assert_eq!(attempt.delivery, ChatDelivery::Acknowledged);
    assert_eq!(f.turns().len(), 1);
    assert_eq!(attempt.turn_id, Some(f.turns()[0].id.clone()));
    assert_eq!(admit(), initial);
}

#[tokio::test(start_paused = true)]
async fn a_steer_refused_after_the_turn_ended_falls_back_to_the_queue_and_runs_next() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let reply = f.fake.hold_next_submit();
    let steer = f.send_file("also this", SendMode::Auto).await;

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    reply
        .send(SubmitReply::Reject("the turn already completed".to_owned()))
        .unwrap();
    settle(&f.host).await;

    let attempts = f.message(&steer.id).attempts;
    assert_eq!(attempts[0].delivery, ChatDelivery::Rejected);
    assert_eq!(attempts[1].intent, ChatSubmissionIntent::NewTurn);
    assert_eq!(attempts[1].delivery, ChatDelivery::Acknowledged);
    let submits = f.submits();
    assert_eq!(submits[1].attachments, [saved_file()]);
    assert_eq!(submits[2].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[2].text, submits[1].text);
    assert_eq!(submits[2].attachments, [saved_file()]);
    assert_eq!(f.live().await.problem, None);
}

#[tokio::test(start_paused = true)]
async fn without_steering_a_send_during_a_turn_waits_in_the_visible_queue() {
    let f = Fixture::new(FakeAdapter::without_steering());
    f.send("first").await;
    assert_eq!(f.live().await.steering, None);

    f.send("second").await;
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.queued(), ["second"]);

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.submits()[1].kind, SubmissionKind::StartTurn);
    assert_eq!(f.submits()[1].text, "second");
}

#[tokio::test(start_paused = true)]
async fn an_attachment_message_queues_in_order_when_the_active_turn_cannot_steer() {
    let f = Fixture::new(FakeAdapter::without_steering());
    f.send("first").await;
    f.queue("older").await;
    let message = f.send_file("Read this", SendMode::Auto).await;
    assert_eq!(f.queued(), ["older", "Read this"]);
    assert_eq!(f.submits().len(), 1);
    assert!(matches!(
        f.host.send_queued_now(&f.chat.id, &message.id).await,
        Err(HostError::Working)
    ));

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.submits()[1].text, "older");
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;
    let submits = f.submits();
    assert_eq!(submits[2].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[2].text, "Read this");
    assert_eq!(submits[2].attachments, [saved_file()]);
}

#[tokio::test(start_paused = true)]
async fn an_image_saved_before_turn_start_waits_when_only_text_can_steer() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.set_steer_image_input(false);
    let first = f.fake.hold_next_submit();
    f.send("Start the turn").await;
    let image = ChatAttachmentContent::from_data_url(
        "pixel.png",
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/F9sAAAAASUVORK5CYII=",
        100,
    ).unwrap();
    let message = f
        .host
        .send_with_attachments(
            &f.chat.id,
            None,
            "Look at this",
            SendMode::Auto,
            vec![image.clone()],
        )
        .await
        .unwrap();
    first.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;

    assert_eq!(f.submits().len(), 1);
    assert!(f.message(&message.id).attempts.is_empty());
    assert_eq!(f.queued(), ["Look at this"]);

    f.send("Text can steer").await;
    assert!(matches!(f.submits()[1].kind, SubmissionKind::Steer { .. }));
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.submits();
    assert_eq!(submits[2].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[2].attachments, [image]);
    assert_eq!(f.message(&message.id).attempts.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn stop_during_a_pending_submission_interrupts_its_turn_and_keeps_unsent_input() {
    let f = Fixture::new(FakeAdapter::codex());
    let reply = f.fake.hold_next_submit();
    f.send("first").await;
    f.queue("later").await;

    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    assert_eq!(f.fake.written().len(), 1, "nothing to interrupt yet");

    reply.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;
    assert!(matches!(
        f.fake.written().last(),
        Some(Written::Interrupt(request)) if request.expected_turn == turn_1()
    ));

    f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Interrupted);
    assert_eq!(f.live().await.stop, None);
    assert_eq!(f.queued(), ["later"]);
    assert_eq!(f.submits().len(), 1);

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    assert_eq!(f.submits()[1].text, "later");
}

#[tokio::test(start_paused = true)]
async fn a_late_connector_outcome_rides_the_next_person_input_once() {
    use ticketd_core::connector_calls::{
        ChangeEnd, ChangeOwner, ChangeStart, DEVELOPMENT_CONNECTOR, NewChange,
        ReviewedConnectorTool,
    };

    let f = Fixture::new(FakeAdapter::codex());
    f.send("Please change that note.").await;
    f.wait_for_submissions(1).await;
    let mut core = f.core();
    let tool = ReviewedConnectorTool::new(
        DEVELOPMENT_CONNECTOR,
        "update_note",
        "Update note",
        ticketd_core::connector_setup::ToolKind::Change,
        &serde_json::json!({}),
    );
    let review = core
        .review_connector_tools(DEVELOPMENT_CONNECTOR, &[tool])
        .unwrap()
        .remove(0)
        .key;
    let outcome = NewChange {
        id: uuid::Uuid::new_v4(),
        owner: ChangeOwner {
            chat_id: f.chat.id.clone(),
            run_id: None,
            generation: core.chat_change_cursor().unwrap().0,
        },
        turn_id: core.chat(&f.chat.id).unwrap().active_turn.unwrap().id,
        participant_id: None,
        agent_id: None,
        advice_lead_chat_id: None,
        connector: DEVELOPMENT_CONNECTOR.into(),
        tool: "update_note".into(),
        review,
        fingerprint: [1; 32],
        place: "note-1".into(),
        target: "The example note".into(),
        again: false,
    };
    assert!(matches!(
        core.open_connector_change(&outcome, false, || true)
            .unwrap(),
        ChangeStart::Opened { .. }
    ));
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    core.finish_connector_change(
        outcome.id,
        &outcome.owner,
        ChangeEnd::NotMade {
            why: "The person declined this connector change.".into(),
            next: "Continue without making the change.",
        },
    )
    .unwrap();
    drop(core);
    settle(&f.host).await;
    assert_eq!(f.submits().len(), 1, "a saved outcome never starts a turn");

    let received = f.fake.hold_next_submit();
    let reply = f.send("What happened?").await;
    let submits = f.wait_for_submissions(2).await;
    assert_eq!(f.message(&reply.id).text, "What happened?");
    assert!(submits[1].text.contains("The example note: not made."));
    assert!(submits[1].text.contains(&outcome.id.to_string()));
    assert_eq!(
        f.core()
            .pending_connector_change_notes(&f.chat.id)
            .unwrap()
            .len(),
        1
    );
    received.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;

    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;
    let notes = f.core().pending_connector_change_notes(&f.chat.id).unwrap();
    assert!(notes.is_empty());

    f.send("Continue.").await;
    let submits = f.wait_for_submissions(3).await;
    assert_eq!(submits[2].text, "Continue.");
}

#[tokio::test(start_paused = true)]
async fn a_nonreturning_submit_preserves_late_evidence_and_does_not_block_stop_or_quit() {
    let f = Fixture::new(FakeAdapter::codex());
    let _reply = f.fake.hold_next_submit();
    let first = f.send("first").await;
    let submissions = f.wait_for_submissions(1).await;
    f.queue("keep queued").await;
    tokio::time::timeout(Duration::from_secs(2), f.host.stop(&f.chat.id))
        .await
        .expect("Stop must finish while the adapter call is still pending")
        .unwrap();

    tokio::time::advance(Duration::from_secs(46)).await;
    settle(&f.host).await;
    assert_eq!(
        f.message(&first.id).attempts[0].delivery,
        ChatDelivery::Uncertain
    );
    assert_eq!(f.submits().len(), 1);

    f.emit(EventKind::TurnStarted {
        turn: turn_1(),
        origin: None,
    })
    .await;
    f.emit(EventKind::SubmissionEvidence {
        submission: submissions[0].submission.clone(),
        evidence: DeliveryEvidence::Acknowledged { turn: turn_1() },
    })
    .await;
    assert_eq!(
        f.message(&first.id).attempts[0].delivery,
        ChatDelivery::Acknowledged
    );
    assert!(
        f.fake
            .written()
            .iter()
            .any(|written| matches!(written, Written::Interrupt(_)))
    );

    let _close = f.fake.hold_next_close();
    let warnings = tokio::time::timeout(Duration::from_secs(20), f.host.quit())
        .await
        .expect("Quit must finish while adapter calls are still pending");
    assert_eq!(warnings.len(), 1);
    assert_eq!(f.queued(), ["keep queued"]);
    assert_eq!(f.submits().len(), 1);
}

/// A leading `/command` starts a turn of its own: sending it during a turn queues it.
#[tokio::test(start_paused = true)]
async fn a_slash_command_sent_during_a_turn_waits_in_the_queue_for_a_new_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;

    f.send("  /compact").await;
    settle(&f.host).await;

    assert_eq!(f.submits().len(), 1, "nothing steered the turn");
    assert_eq!(f.queued(), ["  /compact"]);
    assert!(notices(&f).is_empty(), "queueing is not a refusal");

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.wait_for_submissions(2).await;
    assert_eq!(submits[1].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[1].text, "  /compact");
}

/// A command sent while the first submission still awaits its acknowledgment is queued
/// for the pump; once the turn starts it must not go out as a steer.
#[tokio::test(start_paused = true)]
async fn a_slash_command_sent_before_the_turn_started_is_not_steered_into_it() {
    let f = Fixture::new(FakeAdapter::codex());
    let first = f.fake.hold_next_submit();
    f.send("first").await;
    f.send("/compact").await;

    first.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;

    assert_eq!(f.submits().len(), 1, "nothing steered the turn");
    assert_eq!(f.queued(), ["/compact"]);

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.wait_for_submissions(2).await;
    assert_eq!(submits[1].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[1].text, "/compact");
}

#[tokio::test(start_paused = true)]
async fn steering_a_slash_command_is_refused_with_a_note_and_it_stays_queued() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.queue("later").await;
    let command = f.send_file("/compact", SendMode::Queue).await;

    f.host
        .send_queued_now(&f.chat.id, &command.id)
        .await
        .unwrap();
    settle(&f.host).await;

    assert_eq!(f.submits().len(), 1, "nothing was written mid-turn");
    assert_eq!(f.queued(), ["later", "/compact"]);
    assert!(f.message(&command.id).attempts.is_empty());
    let shown = notices(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].starts_with("refused_steer:"), "{shown:?}");
    assert!(shown[0].contains("/compact"), "{shown:?}");

    // The person's "send now" is kept: it starts the next turn, alone.
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.wait_for_submissions(2).await;
    assert_eq!(submits[1].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[1].text, "/compact");
    assert_eq!(f.queued(), ["later"]);
}

#[tokio::test(start_paused = true)]
async fn a_message_introducing_a_new_link_refuses_to_steer_and_stays_queued() {
    let f = fixture_with_link_context(FakeAdapter::codex(), || Ok(()));
    f.send("first").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Brand new").unwrap().id,
    };
    let linked = f
        .host
        .send_linking(
            &f.chat.id,
            "Read this",
            SendMode::Queue,
            Vec::new(),
            vec![link],
        )
        .await
        .unwrap();

    f.host
        .send_queued_now(&f.chat.id, &linked.id)
        .await
        .unwrap();
    eventually(|| {
        notices(&f)
            .iter()
            .any(|notice| notice.starts_with("refused_steer:"))
    })
    .await;

    assert_eq!(f.submits().len(), 1, "nothing was written mid-turn");
    assert_eq!(f.queued(), ["Read this"]);
    assert!(f.message(&linked.id).attempts.is_empty());
    let shown = notices(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].starts_with("refused_steer:"), "{shown:?}");

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.wait_for_submissions(2).await;
    assert_eq!(submits[1].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[1].text, "linked records: 1\n\nRead this");
}

/// The harness refuses a steer after it was written: whatever the refusal says, the
/// input is back in the queue and runs as the next turn.
#[tokio::test(start_paused = true)]
async fn a_steer_the_harness_refuses_late_returns_to_the_queue_for_the_next_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.fake.script_submit(SubmitReply::Timeout);
    let steer = f.send("also this").await;
    settle(&f.host).await;
    assert_eq!(
        f.message(&steer.id).attempts[0].delivery,
        ChatDelivery::Possible
    );

    f.emit(EventKind::SubmissionEvidence {
        submission: SubmissionId::new(f.message(&steer.id).attempts[0].id.clone()),
        evidence: DeliveryEvidence::Rejected {
            reason: "no active turn".to_owned(),
        },
    })
    .await;
    settle(&f.host).await;
    assert_eq!(
        f.message(&steer.id).attempts[0].delivery,
        ChatDelivery::Rejected
    );
    assert_eq!(f.submits().len(), 2, "not written again during the turn");

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.wait_for_submissions(3).await;
    assert_eq!(submits[2].kind, SubmissionKind::StartTurn);
    assert_eq!(submits[2].text, "also this");
    assert_eq!(f.live().await.problem, None);
}

/// Stop while a steer's delivery is unknown: the turn ends, the steer is not resent by
/// the queue, and the person is told it may or may not have reached the harness.
#[tokio::test(start_paused = true)]
async fn stop_with_an_unconfirmed_steer_tells_the_person_and_never_resends_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.fake.script_submit(SubmitReply::Timeout);
    let steer = f.send("also this").await;
    settle(&f.host).await;

    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    assert_eq!(f.submits().len(), 2, "the steer was not sent again");
    assert_eq!(
        f.message(&steer.id).attempts.last().unwrap().delivery,
        ChatDelivery::Uncertain
    );
    assert!(f.queued().is_empty(), "{:?}", f.queued());
    let shown = notices(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(
        shown[0].contains("also this") && shown[0].contains("may not have reached"),
        "{shown:?}"
    );
}

/// A turn that ends with a steer unconfirmed settles it then, as uncertain and never
/// resent. A later Stop is about the turn it stops, not about this steer.
#[tokio::test(start_paused = true)]
async fn a_turn_that_ends_with_an_unconfirmed_steer_settles_it_and_a_later_stop_does_not_ask_again()
{
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.fake.script_submit(SubmitReply::Timeout);
    let steer = f.send("also this").await;
    settle(&f.host).await;

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    settle(&f.host).await;

    assert_eq!(
        f.message(&steer.id).attempts.last().unwrap().delivery,
        ChatDelivery::Uncertain
    );
    assert!(f.queued().is_empty(), "{:?}", f.queued());
    let shown = notices(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(
        shown[0].contains("also this") && shown[0].contains("the turn ended"),
        "{shown:?}"
    );

    f.send("next").await;
    f.wait_for_submissions(3).await;
    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Interrupted,
    ))
    .await;
    settle(&f.host).await;
    assert_eq!(notices(&f).len(), 1, "{:?}", notices(&f));
    assert_eq!(f.submits().len(), 3, "the steer was not sent again");
}

/// The write outcome of a steer can come after the turn it joined has ended.
#[tokio::test(start_paused = true)]
async fn a_steers_write_outcome_after_its_turn_ended_settles_it_as_uncertain() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let reply = f.fake.hold_next_submit();
    let steer = f.send("also this").await;
    settle(&f.host).await;

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    settle(&f.host).await;
    reply.send(SubmitReply::Timeout).unwrap();
    settle(&f.host).await;

    assert_eq!(
        f.message(&steer.id).attempts.last().unwrap().delivery,
        ChatDelivery::Uncertain
    );
    let shown = notices(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(!f.queued().contains(&"also this".to_owned()));
}

/// The turn can end before the steer's write outcome is handled. The steer is still
/// unconfirmed: it gets the notice, and the late outcome must not bring it back.
#[tokio::test(start_paused = true)]
async fn stop_before_a_steers_write_outcome_still_tells_the_person_and_never_resends_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let reply = f.fake.hold_next_submit();
    let steer = f.send("also this").await;
    settle(&f.host).await;

    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
    settle(&f.host).await;
    reply.send(SubmitReply::Timeout).unwrap();
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    assert_eq!(f.submits().len(), 2, "the steer was not sent again");
    assert_eq!(
        f.message(&steer.id).attempts.last().unwrap().delivery,
        ChatDelivery::Uncertain
    );
    assert!(f.queued().is_empty(), "{:?}", f.queued());
    let shown = notices(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(
        shown[0].contains("also this") && shown[0].contains("may not have reached"),
        "{shown:?}"
    );
}

/// Losing the runtime with a steer unconfirmed tells the person too, and the steer is
/// not queued again.
#[tokio::test(start_paused = true)]
async fn losing_the_runtime_with_an_unconfirmed_steer_tells_the_person() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let _reply = f.fake.hold_next_submit();
    let steer = f.send("also this").await;
    settle(&f.host).await;

    f.fake.lose_process().await;
    settle(&f.host).await;

    assert_eq!(
        f.message(&steer.id).attempts.last().unwrap().delivery,
        ChatDelivery::Uncertain
    );
    let shown = notices(&f);
    assert!(
        shown.iter().any(|text| text.contains("also this")
            && text.contains("may not have reached")
            && text.contains("contact with the harness was lost")),
        "{shown:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_turn_the_person_stopped_is_interrupted_even_when_the_harness_says_completed() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    assert!(matches!(
        f.fake.written().last(),
        Some(Written::Interrupt(_))
    ));
    // Codex can end an interrupted turn as `completed`.
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Interrupted);
    assert_eq!(f.live().await.stop, None);
}

#[tokio::test(start_paused = true)]
async fn a_stop_the_harness_never_confirms_is_reported_as_unconfirmed() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;

    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    assert_eq!(f.live().await.stop, Some(StopState::Acknowledged));

    tokio::time::sleep(INTERRUPT_TIMEOUT).await;
    assert_eq!(f.live().await.stop, Some(StopState::Unconfirmed));
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);
}

/// N5: Codex confirms an answer (`serverRequest/resolved`) before the write of it
/// returns. The card still says what the person chose, not a bare "Answered".
#[tokio::test(start_paused = true)]
async fn an_answer_the_harness_confirms_before_the_write_returns_keeps_the_choice() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let interaction = f.request_approval().await;
    let release = f.fake.hold_next_respond();

    let answering = f
        .host
        .respond(&f.chat.id, &interaction, approve(ApprovalDecision::Allow));
    let confirm = async {
        settle(&f.host).await;
        f.emit(EventKind::InteractionResolved {
            request: NativeRequestId::new("approval-1"),
            resolution: InteractionResolution::Answered,
        })
        .await;
        release.send(()).unwrap();
    };
    let (answered, ()) = tokio::join!(answering, confirm);
    settle(&f.host).await;

    assert!(answered.is_ok(), "{answered:?}");
    let stored = f.items().into_iter().find_map(|item| match item {
        ChatItem::Interaction(interaction) => Some(interaction),
        _ => None,
    });
    let stored = stored.unwrap();
    assert_eq!(stored.state, ChatInteractionState::Answered);
    assert_eq!(stored.response.as_deref(), Some("allow"));
}

#[tokio::test(start_paused = true)]
async fn only_the_first_of_two_answers_reaches_the_harness() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let interaction = f.request_approval().await;

    let (first, second) = tokio::join!(
        f.host
            .respond(&f.chat.id, &interaction, approve(ApprovalDecision::Deny)),
        f.host
            .respond(&f.chat.id, &interaction, approve(ApprovalDecision::Allow)),
    );

    assert!(first.is_ok());
    assert!(matches!(second, Err(HostError::InteractionExpired)));
    let responses: Vec<_> = f
        .fake
        .written()
        .into_iter()
        .filter_map(|written| match written {
            Written::Respond(response) => Some(response.answer),
            _ => None,
        })
        .collect();
    assert_eq!(responses, [approve(ApprovalDecision::Deny)]);
    // The second answer is refused by the host itself, not left for the harness to refuse.
    assert_eq!(f.fake.respond_calls(), 1);
    eventually(|| f.items().iter().any(|item| matches!(
        item,
        ChatItem::Interaction(request) if request.id == interaction && request.state == ChatInteractionState::Answered
    )))
    .await;
    let stored = f.items().into_iter().find_map(|item| match item {
        ChatItem::Interaction(interaction) => Some(interaction),
        _ => None,
    });
    let stored = stored.unwrap();
    assert_eq!(stored.state, ChatInteractionState::Answered);
    assert_eq!(stored.response.as_deref(), Some("deny"));
    assert_eq!(f.live().await.interactions, vec![]);
}

#[tokio::test(start_paused = true)]
async fn incompatible_answers_leave_a_native_approval_waiting_for_its_option() {
    let f = Fixture::new(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unsupported {
                reason: String::new(),
            },
        },
    ));
    f.send("first").await;
    let request = NativeRequestId::new("permission-1");
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: request.clone(),
        turn: None,
        owner: None,
        item: None,
        kind: InteractionKind::NativeApproval {
            description: "Read the fixtures".to_owned(),
            reason: None,
            proposed_edits: None,
            options: vec![ApprovalOption {
                id: "permission-option-7".to_owned(),
                label: "Allow".to_owned(),
                warning: None,
                kind: None,
            }],
        },
        detail: None,
    }))
    .await;
    let live = f.live().await;
    let id = &live.interactions[0].interaction_id;

    for answer in [
        approve(ApprovalDecision::Allow),
        InteractionAnswer::Answers(vec![QuestionAnswer {
            question_id: "question-1".to_owned(),
            values: vec!["yes".to_owned()],
        }]),
    ] {
        let result = f.host.respond(&f.chat.id, id, answer).await;
        assert_eq!(
            f.fake.respond_calls(),
            0,
            "an incompatible answer reached the harness"
        );
        assert!(matches!(result, Err(HostError::InteractionExpired)));
    }
    assert_eq!(f.live().await.interactions, live.interactions);
    eventually(|| f.items().iter().any(|item| matches!(
        item,
        ChatItem::Interaction(stored) if stored.id == *id && stored.state == ChatInteractionState::Pending
    )))
    .await;

    let answer = InteractionAnswer::NativeApproval("permission-option-7".to_owned());
    f.host
        .respond(&f.chat.id, id, answer.clone())
        .await
        .unwrap();
    assert_eq!(f.fake.respond_calls(), 1);
    assert!(f.fake.written().iter().any(|command| matches!(
        command, Written::Respond(response) if response.request == request && response.answer == answer
    )));
    eventually(|| f.items().iter().any(|item| matches!(
        item,
        ChatItem::Interaction(stored) if stored.id == *id && stored.state == ChatInteractionState::Answered
    )))
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answering_a_saved_question_updates_its_preview_while_the_workspace_is_busy() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let (locked, _) = checkout_gate(&mut f);
    f.send("first").await;
    f.wait_for_submissions(1).await;
    eventually(|| f.core().chat(&f.chat.id).unwrap().active_turn.is_some()).await;
    let request = NativeRequestId::new("question-1");
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: request.clone(),
        turn: Some(turn_1()),
        owner: None,
        item: None,
        kind: InteractionKind::Question {
            questions: vec![Question {
                id: "choice".to_owned(),
                prompt: "Proceed?".to_owned(),
                options: Vec::new(),
                multi_select: false,
            }],
        },
        detail: None,
    }))
    .await;
    eventually(|| {
        f.items().iter().any(|item| {
            matches!(
                item,
                ChatItem::Interaction(stored) if stored.state == ChatInteractionState::Pending
            )
        }) && !f.host.live()[&f.chat.id].saving
    })
    .await;
    let (view, mut updates) = f.host.attach(&f.chat.id).await.unwrap();
    let id = &view.live.interactions[0].interaction_id;
    locked.store(true, Ordering::SeqCst);

    let answer = InteractionAnswer::Answers(vec![QuestionAnswer {
        question_id: "choice".to_owned(),
        values: vec!["always_allow".to_owned()],
    }]);
    f.host
        .respond(&f.chat.id, id, answer.clone())
        .await
        .unwrap();
    let preview = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(update) = updates.next().await {
            if let ChatUpdate::Preview(items) = update
                && let Some(answered) = items.into_iter().find_map(|item| match item {
                    ChatItem::Interaction(stored) if stored.id == *id => Some(stored),
                    _ => None,
                })
            {
                return Some(answered);
            }
        }
        None
    })
    .await
    .unwrap()
    .unwrap();

    assert_eq!(preview.state, ChatInteractionState::Answered);
    assert_eq!(preview.response.as_deref(), Some("always_allow"));
    assert!(f.fake.written().iter().any(|command| matches!(
        command, Written::Respond(response) if response.request == request && response.answer == answer
    )));
    assert!(f.items().iter().any(|item| matches!(
        item, ChatItem::Interaction(stored) if stored.id == *id
            && stored.state == ChatInteractionState::Pending
    )));
    locked.store(false, Ordering::SeqCst);
    eventually(|| {
        f.journal_settled()
            && f.items().iter().any(|item| {
                matches!(
                    item, ChatItem::Interaction(stored) if stored.id == *id
                        && stored.state == ChatInteractionState::Answered
                        && stored.response.as_deref() == Some("always_allow")
                )
            })
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_approval_and_a_stop_from_before_a_replacement_runtime_cannot_reach_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    let interaction = f.request_approval().await;
    f.fake.lose_process().await;
    settle(&f.host).await;

    f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();
    let reopened = f.fake.opens()[1].clone();
    assert_ne!(reopened.generation, f.fake.opens()[0].generation);
    assert_eq!(
        reopened.session,
        SessionStart::Resume(NativeSessionId::new("native-1"))
    );

    let answer = f
        .host
        .respond(&f.chat.id, &interaction, approve(ApprovalDecision::Allow));
    assert!(matches!(answer.await, Err(HostError::InteractionExpired)));
    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;

    // Beside the first submission, only the lost program was closed.
    let lost = f.fake.opens()[0].generation;
    assert!(
        matches!(
            f.fake.written().as_slice(),
            [Written::Submit(_), Written::Close(closed)] if *closed == lost
        ),
        "{:?}",
        f.fake.written()
    );
    assert!(f.items().iter().any(|item| matches!(
        item,
        ChatItem::Interaction(stored) if stored.state == ChatInteractionState::Expired
    )));
    assert_eq!(f.turns()[0].state, ChatTurnState::Unknown);
}

#[tokio::test(start_paused = true)]
async fn provider_requests_are_handled_and_answered_while_a_submission_is_pending() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let reply = f.fake.hold_next_submit();
    let steer = f.send("also this").await;

    let interaction = f.request_approval().await;
    f.emit(text_delta("Working on it")).await;
    let answer = f
        .host
        .respond(&f.chat.id, &interaction, approve(ApprovalDecision::Allow));
    answer.await.unwrap();

    assert_eq!(
        f.message(&steer.id).attempts[0].delivery,
        ChatDelivery::Possible
    );
    reply.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;
    assert_eq!(
        f.message(&steer.id).attempts[0].delivery,
        ChatDelivery::Acknowledged
    );
}

#[tokio::test(start_paused = true)]
async fn a_checkpoint_drained_after_new_text_never_replaces_the_displayed_prefix() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let (locked, attempts) = checkout_gate(&mut f);
    f.send("first").await;
    let (_, mut subscription) = f.host.attach(&f.chat.id).await.unwrap();
    eventually(|| {
        let live = &f.host.live()[&f.chat.id];
        live.activity == Activity::Working
            && live.opening.is_none()
            && !live.saving
            && f.turns()
                .first()
                .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;
    locked.store(true, Ordering::SeqCst);
    f.emit_without_waiting_for_save(text_delta("First")).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !matches!(subscription.next().await.unwrap(),
            ChatUpdate::Text { delta, .. } if delta == "First"
        ) {}
    })
    .await
    .expect("the subscription should display the first chunk");
    // The Turn start was already saved, so this attempt is the first text checkpoint.
    eventually(|| attempts.load(Ordering::SeqCst) > 0 && f.host.live()[&f.chat.id].saving).await;
    f.emit_without_waiting_for_save(text_delta(" and second"))
        .await;

    tokio::time::timeout(Duration::from_secs(5), async {
        while !matches!(subscription.next().await.unwrap(),
            ChatUpdate::Text { delta, .. } if delta == " and second"
        ) {}
    })
    .await
    .expect("the subscription should display the second chunk before storage recovers");

    locked.store(false, Ordering::SeqCst);
    let checkpoint = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let ChatUpdate::Changes(changes) = subscription.next().await.unwrap()
                && let Some(text) = changes.into_iter().find_map(|change| match change.record {
                    ChatRecord::Item(ChatItem::Message(message))
                        if message.role == ChatRole::Assistant =>
                    {
                        Some(message.text)
                    }
                    _ => None,
                })
            {
                break text;
            }
        }
    })
    .await
    .expect("recovering storage should publish the saved checkpoint");
    assert_eq!(checkpoint, "First and second");
    let saved = f
        .items()
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.role == ChatRole::Assistant => Some(message),
            _ => None,
        })
        .unwrap();
    assert_eq!((saved.text.as_str(), saved.complete), ("First", false));
}

#[tokio::test(start_paused = true)]
async fn streamed_text_is_coalesced_checkpointed_and_flushed_before_a_request() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let (_, mut subscription) = f.host.attach(&f.chat.id).await.unwrap();
    let texts = |updates: &[ChatUpdate]| -> Vec<String> {
        updates
            .iter()
            .filter_map(|update| match update {
                ChatUpdate::Text { delta, .. } => Some(delta.clone()),
                _ => None,
            })
            .collect()
    };
    let assistant = |f: &Fixture| {
        f.items().into_iter().find_map(|item| match item {
            ChatItem::Message(message) if message.role == ChatRole::Assistant => Some(message),
            _ => None,
        })
    };

    for part in ["Hel", "lo ", "there"] {
        f.emit(text_delta(part)).await;
    }
    assert_eq!(texts(&drain(&mut subscription).await), Vec::<String>::new());

    tokio::time::sleep(TEXT_UPDATE_INTERVAL).await;
    assert_eq!(texts(&drain(&mut subscription).await), ["Hello there"]);
    assert_eq!(assistant(&f), None);

    tokio::time::sleep(TEXT_CHECKPOINT_INTERVAL).await;
    eventually(|| assistant(&f).is_some()).await;
    let saved = assistant(&f).unwrap();
    assert_eq!(
        (saved.text.as_str(), saved.complete),
        ("Hello there", false)
    );
    drain(&mut subscription).await;

    assert!(f.fake.emit(text_delta("!")).await);
    f.request_approval().await;
    let updates = drain(&mut subscription).await;
    let text_at = updates
        .iter()
        .position(|update| matches!(update, ChatUpdate::Text { delta, .. } if delta == "!"));
    let request_at = updates.iter().position(|update| match update {
        ChatUpdate::Changes(changes) => changes
            .iter()
            .any(|change| matches!(change.record, ChatRecord::Item(ChatItem::Interaction(_)))),
        _ => false,
    });
    assert!(text_at.unwrap() < request_at.unwrap());
    assert_eq!(assistant(&f).unwrap().text, "Hello there!");

    f.emit(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("message-1"),
        text: "Hello there! Done.".to_owned(),
    })
    .await;
    let done = assistant(&f).unwrap();
    assert_eq!(
        (done.text.as_str(), done.complete),
        ("Hello there! Done.", true)
    );
}

#[tokio::test]
async fn a_view_that_falls_behind_is_told_to_resync_while_work_continues() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.wait_for_submissions(1).await;
    let (_, mut slow) = f.host.attach(&f.chat.id).await.unwrap();
    let (_, mut following) = f.host.attach(&f.chat.id).await.unwrap();

    // The same feed can overflow by bytes with far fewer Workspace commits
    // than by item count. Following each save leaves only the slow view behind.
    let tool_count = SUBSCRIBER_BACKLOG_BYTES / CHAT_TOOL_OUTPUT_LIMIT + 1;
    for tool in 0..tool_count {
        let item = format!("tool-{tool}");
        let update = EventKind::ToolUpdated {
            turn: turn_1(),
            item: NativeItemId::new(item.clone()),
            title: "cargo test".to_owned(),
            status: ToolStatus::Succeeded,
            output: Some("x".repeat(CHAT_TOOL_OUTPUT_LIMIT)),
            detail: None,
        };
        assert!(f.fake.emit(update).await);
        let suffix = format!(":{item}");
        // Real time: a save this large can take seconds when many tests run at once.
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let ChatUpdate::Changes(changes) = following.next().await.unwrap()
                    && changes.iter().any(|change| {
                        matches!(
                            &change.record, ChatRecord::Item(ChatItem::Tool(tool))
                                if tool.id.ends_with(&suffix)
                        )
                    })
                {
                    return;
                }
            }
        })
        .await
        .expect("the following view receives the saved Step");
    }

    assert_eq!(slow.next().await, Some(ChatUpdate::Resync));
    assert_eq!(slow.next().await, None);
    let (view, _fresh) = f.host.attach(&f.chat.id).await.unwrap();
    assert!(view.live.running);
    let tools = view
        .snapshot
        .items
        .iter()
        .filter(|item| matches!(item, ChatItem::Tool(_)));
    assert_eq!(tools.count(), tool_count);
}

#[tokio::test(start_paused = true)]
async fn detaching_a_view_does_not_stop_the_turn_and_reattaching_starts_nothing() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let (_, subscription) = f.host.attach(&f.chat.id).await.unwrap();
    drop(subscription);

    f.emit(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("message-1"),
        text: "Done while nobody watched".to_owned(),
    })
    .await;

    let (view, _subscription) = f.host.attach(&f.chat.id).await.unwrap();
    assert!(view.snapshot.items.iter().any(|item| matches!(
        item,
        ChatItem::Message(message) if message.text == "Done while nobody watched"
    )));
    assert_eq!(view.live.activity, Activity::Working);
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.fake.written().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn app_commands_identify_a_live_chat_and_expire_at_stop_and_process_exit() {
    use ticketd_chat_host::CallerError;
    use ticketd_core::app_channel::CallerClaims;

    for fake in [
        FakeAdapter::codex(),
        FakeAdapter::claude(),
        FakeAdapter::new(
            &ticketd_core::harnesses::ANTIGRAVITY,
            Capabilities {
                steering: Capability::Unsupported {
                    reason: "scripted harness".into(),
                },
            },
        ),
    ] {
        let fixture = Fixture::new(fake);
        let claims = CallerClaims {
            chat_id: Some(fixture.chat.id.clone()),
            ..Default::default()
        };
        assert!(matches!(
            fixture.host.admit_caller(None, &claims),
            Err(CallerError::MissingProof)
        ));
        fixture.send("First turn").await;
        let proof = fixture.fake.opens()[0].secret.unwrap();
        let admission = fixture.host.admit_caller(Some(proof), &claims).unwrap();
        assert_eq!(admission.identity().chat_id, fixture.chat.id);
        assert!(matches!(
            fixture.host.admit_caller(
                Some(proof),
                &CallerClaims {
                    chat_id: Some("another-chat".into()),
                    ..Default::default()
                }
            ),
            Err(CallerError::IdentityMismatch)
        ));

        fixture.host.stop(&fixture.chat.id).await.unwrap();
        assert_eq!(admission.check(), Err(CallerError::Inactive));
        assert!(matches!(
            fixture.host.admit_caller(Some(proof), &claims),
            Err(CallerError::Inactive)
        ));
        fixture.fake.lose_process().await;
        settle(&fixture.host).await;
        fixture
            .host
            .resume(
                &fixture.chat.id,
                ResumeMode::FreshSession {
                    history: String::new(),
                },
            )
            .await
            .unwrap();
        let replacement = fixture.fake.opens().last().unwrap().secret.unwrap();
        assert_ne!(proof, replacement);
        assert!(matches!(
            fixture.host.admit_caller(Some(replacement), &claims),
            Err(CallerError::Inactive)
        ));
        fixture.send("New turn after Stop").await;
        assert!(
            fixture
                .host
                .admit_caller(Some(replacement), &claims)
                .is_ok()
        );
        assert_eq!(admission.check(), Err(CallerError::Inactive));

        let current = fixture
            .host
            .admit_caller(Some(replacement), &claims)
            .unwrap();
        fixture.fake.lose_process().await;
        settle(&fixture.host).await;
        assert_eq!(current.check(), Err(CallerError::Inactive));
        assert!(matches!(
            fixture.host.admit_caller(
                Some(replacement),
                &CallerClaims {
                    chat_id: Some("another-chat".into()),
                    ..Default::default()
                },
            ),
            Err(CallerError::Inactive)
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn an_automation_command_identifies_the_saved_agent_and_run() {
    use ticketd_chat_host::CallerError;
    use ticketd_core::app_channel::CallerClaims;

    let fixture = Fixture::new(FakeAdapter::codex());
    let (chat_id, unattended) = fixture.automation_chat();
    let claims = CallerClaims {
        chat_id: Some(chat_id.clone()),
        run_id: Some(unattended.run_id.clone()),
        agent_id: unattended.agent.clone(),
        ..Default::default()
    };
    let run = tokio::spawn({
        let host = fixture.host.clone();
        let chat_id = chat_id.clone();
        async move {
            host.run_unattended(&chat_id, "Use a tool", unattended, Duration::from_secs(60))
                .await
        }
    });
    settle(&fixture.host).await;
    let request = crate::settle::sent_with(
        ticketd_core::BeginHandover {
            request_id: "automation-handoff".to_owned(),
            chat_id: chat_id.clone(),
            to: ticketd_core::HandoverTo {
                harness: Some("claude-code".to_owned()),
                ..Default::default()
            },
            timing: ticketd_core::HandoverTiming::AfterTurn,
            cancel_restart: None,
        },
        "Continue this task.",
    );
    let refused = fixture.host.send_handover(request).await.unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("An Automation is running this Chat")
    );
    assert!(
        fixture
            .core()
            .open_chat_handover(&chat_id)
            .unwrap()
            .is_none()
    );
    let proof = fixture.fake.opens()[0].secret;
    let caller = fixture.host.admit_caller(proof, &claims).unwrap();
    assert_eq!(caller.identity().chat_id, chat_id);
    assert_eq!(caller.identity().run_id, claims.run_id);
    assert_eq!(caller.identity().agent_id, claims.agent_id);
    assert!(matches!(
        fixture.host.admit_caller(
            proof,
            &CallerClaims {
                run_id: Some("other-run".into()),
                ..claims
            }
        ),
        Err(CallerError::IdentityMismatch)
    ));
    fixture
        .emit(turn_ended(turn_1(), TurnOutcome::Completed))
        .await;
    assert!(matches!(run.await.unwrap(), Ok(TurnEnd::Finished)));
    assert_eq!(caller.check(), Err(CallerError::Inactive));
}

#[tokio::test(start_paused = true)]
async fn a_planning_turn_reaches_its_agent_with_no_run_behind_it() {
    for adapter in [FakeAdapter::claude(), FakeAdapter::codex()] {
        let fixture = Fixture::new(adapter);
        let harness = fixture.fake.harness().key.as_str().to_owned();
        let mut core = fixture.core();
        let chat = core
            .planning_chat(
                "2026-12-29".parse().unwrap(),
                &PlanningHelper::App {
                    id: harness.clone(),
                },
                NewChat {
                    title: None,
                    harness,
                    execution_folder: fixture._dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id;
        let claim = core.begin_planning_turn(&chat).unwrap();
        let mut run = tokio::spawn({
            let host = fixture.host.clone();
            async move {
                let planning = Unattended {
                    run_id: claim,
                    agent: None,
                    model: None,
                    tools: AutomationAgentTools {
                        read_files: false,
                        edit_files: false,
                        run_commands: false,
                        any_command: false,
                        allowed_commands: Vec::new(),
                        use_web: false,
                    },
                    turn_limit: 12,
                    for_step: false,
                };
                host.run_unattended(
                    &chat,
                    "Suggest three things",
                    planning,
                    Duration::from_secs(180),
                )
                .await
            }
        });
        let sent = tokio::select! {
            sent = fixture.wait_for_submissions(1) => sent,
            ended = &mut run => panic!("it ended before reaching its Agent: {ended:?}"),
        };
        assert!(sent[0].text.ends_with("Suggest three things"));
        fixture
            .emit(turn_ended(turn_1(), TurnOutcome::Completed))
            .await;
        assert!(matches!(run.await.unwrap(), Ok(TurnEnd::Finished)));
    }
}

#[tokio::test(start_paused = true)]
async fn a_connector_refusal_ends_a_claude_or_codex_automation_without_asking() {
    use ticketd_core::app_channel::CallerClaims;

    for adapter in [FakeAdapter::claude(), FakeAdapter::codex()] {
        let fixture = Fixture::new(adapter);
        let (chat, unattended) = fixture.automation_chat();
        let run = tokio::spawn({
            let host = fixture.host.clone();
            let chat = chat.clone();
            async move {
                host.run_unattended(&chat, "Use a tool", unattended, Duration::from_secs(60))
                    .await
            }
        });
        settle(&fixture.host).await;
        let caller = fixture
            .host
            .admit_caller(
                fixture.fake.opens()[0].secret,
                &CallerClaims {
                    chat_id: Some(chat.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        let detail = "tried to read an issue in Linear. The sign-in ended.";
        fixture
            .host
            .refuse_unattended_connector(&caller, detail.into());
        settle(&fixture.host).await;
        assert_eq!(
            run.await.unwrap().unwrap(),
            TurnEnd::ConnectorRefused {
                detail: detail.into()
            }
        );
        assert!(
            fixture
                .core()
                .chat_history(&chat, i64::MAX, 50)
                .unwrap()
                .items
                .iter()
                .all(|item| !matches!(item, ChatItem::Interaction(_)))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn automation_dispatches_its_prompt_without_draining_older_ordinary_input() {
    let f = Fixture::new(FakeAdapter::codex());
    let (chat_id, unattended) = f.automation_chat();
    let older = f
        .core()
        .save_chat_input(None, &chat_id, "Older ordinary input")
        .unwrap();
    assert!(!f.core().chat(&chat_id).unwrap().queue_paused);

    let run = tokio::spawn({
        let host = f.host.clone();
        let chat_id = chat_id.clone();
        async move {
            host.run_unattended(
                &chat_id,
                "Run-owned Prompt",
                unattended,
                Duration::from_secs(60),
            )
            .await
        }
    });
    settle(&f.host).await;
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.submits()[0].text, "Run-owned Prompt");
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert!(matches!(run.await.unwrap(), Ok(TurnEnd::Finished)));
    let queue = f.core().chat_queue(&chat_id).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].id, older.id);
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_automation_chat_keeps_the_guide_sent_with_its_prompt() {
    use ticketd_core::{DocumentPatch, WriteRequest, WriteResult};

    let f = Fixture::new(FakeAdapter::codex());
    let (chat_id, unattended) = f.automation_chat();
    let mut core = f.core();
    let WriteResult::Document(guide) = core.write(None, WriteRequest::CreateWorkflowGuide).unwrap()
    else {
        panic!("expected an agent guide");
    };
    core.change_document(
        &guide.id,
        DocumentPatch {
            title: Some(Some("Triage workflow".into())),
            body: Some("Identify duplicate reports.".into()),
            ..Default::default()
        },
    )
    .unwrap();

    let run = tokio::spawn({
        let host = f.host.clone();
        let chat_id = chat_id.clone();
        async move {
            host.run_unattended(
                &chat_id,
                "Run-owned Prompt",
                unattended,
                Duration::from_secs(60),
            )
            .await
        }
    });
    let submissions = f.wait_for_submissions(1).await;
    assert!(submissions[0].text.contains("Identify duplicate reports."));
    assert!(submissions[0].text.ends_with("\n\nRun-owned Prompt"));
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert!(matches!(run.await.unwrap(), Ok(TurnEnd::Finished)));

    core.change_document(
        &guide.id,
        DocumentPatch {
            body: Some("Check delivery times.".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let stored = f.core().chat_workflow_guide(&chat_id).unwrap().unwrap();
    assert_eq!(stored.title, "Triage workflow");
    assert_eq!(stored.markdown, "Identify duplicate reports.");
}

#[tokio::test(start_paused = true)]
async fn a_cold_automation_prompt_waits_for_its_harness_lookup_to_recover() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let (chat, unattended) = f.automation_chat();
    let prompt_reads = Arc::new(AtomicUsize::new(0));
    let opener: WorkspaceOpener = {
        let (path, chat, reads) = (f.path.clone(), chat.clone(), prompt_reads.clone());
        Arc::new(move || {
            let core = WorkspaceSession::for_file(&path)?.workspace()?;
            // The cold dispatch reads the Chat, then its Automation harness.
            if !core.chat_queue(&chat)?.is_empty() && reads.fetch_add(1, Ordering::SeqCst) == 1 {
                return Err(Error::NoDataDirectory);
            }
            Ok(core)
        })
    };
    f.host = ChatHost::new(opener, vec![Arc::new(f.fake.clone())]).unwrap();
    let run = tokio::spawn({
        let host = f.host.clone();
        let chat = chat.clone();
        async move {
            host.run_unattended(&chat, "Run Prompt", unattended, Duration::from_secs(60))
                .await
        }
    });
    settle(&f.host).await;
    assert!(prompt_reads.load(Ordering::SeqCst) >= 2);
    assert!(f.fake.opens().is_empty());
    let queued = f.core().chat_queue(&chat).unwrap();
    assert_eq!(queued.len(), 1);
    assert!(queued[0].attempts.is_empty());

    assert_eq!(f.wait_for_submissions(1).await[0].text, "Run Prompt");
    assert_eq!(f.fake.opens().len(), 1);
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(run.await.unwrap().unwrap(), TurnEnd::Finished);
    let items = f.core().chat_snapshot(&chat, 20).unwrap().items;
    let messages: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, queued[0].id);
    assert_eq!(messages[0].attempts.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_automation_send_takeover_remains_in_shutdown_reports() {
    automation_takeover_reports_unconfirmed_cleanup(true).await;
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_automation_stop_takeover_is_reported() {
    automation_takeover_reports_unconfirmed_cleanup(false).await;
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_automation_open_is_reported_until_late_close_finishes() {
    let f = Fixture::new(FakeAdapter::codex());
    let open = f.fake.hold_next_open();
    let (chat_id, unattended) = f.automation_chat();
    let run = tokio::spawn({
        let host = f.host.clone();
        let chat_id = chat_id.clone();
        async move {
            host.run_unattended(
                &chat_id,
                "Agent Prompt",
                unattended,
                Duration::from_secs(60),
            )
            .await
        }
    });
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_open_attempts(1))
        .await
        .unwrap();
    assert_eq!(
        f.host.live()[&chat_id].opening,
        Some(ChatSessionOrigin::New)
    );
    f.host
        .send(&chat_id, None, "Person's reply", SendMode::Auto)
        .await
        .unwrap();
    assert!(matches!(run.await.unwrap(), Ok(TurnEnd::TakenOver)));
    assert!(f.fake.opens().is_empty());
    assert_eq!(
        f.host.stop_all(StopReason::Quit).await,
        [UnconfirmedCleanup {
            chat_id,
            reason: "the harness was still starting".to_owned(),
        }]
    );

    open.send(()).unwrap();
    settle(&f.host).await;
    assert!(matches!(f.fake.written().as_slice(), [Written::Close(_)]));
    assert!(f.host.stop_all(StopReason::Quit).await.is_empty());
}

async fn automation_takeover_reports_unconfirmed_cleanup(send: bool) {
    let f = Fixture::new(FakeAdapter::codex());
    let (chat_id, unattended) = f.automation_chat();
    let run = tokio::spawn({
        let host = f.host.clone();
        let chat_id = chat_id.clone();
        async move {
            host.run_unattended(
                &chat_id,
                "Agent Prompt",
                unattended,
                Duration::from_secs(60),
            )
            .await
        }
    });
    settle(&f.host).await;
    assert_eq!(f.submits().len(), 1);
    let reason = "the old process did not exit".to_owned();
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: reason.clone(),
    });
    if send {
        let saved = f
            .host
            .send(&chat_id, None, "Person's reply", SendMode::Auto)
            .await
            .unwrap();
        assert_eq!(f.core().chat_queue(&chat_id).unwrap()[0].id, saved.id);
    } else {
        assert!(matches!(
            f.host.stop(&chat_id).await,
            Err(HostError::PermissionRestartCleanupUnconfirmed)
        ));
        assert!(matches!(
            f.host.stop(&chat_id).await,
            Err(HostError::PermissionRestartCleanupUnconfirmed)
        ));
    }
    assert!(matches!(run.await.unwrap(), Ok(TurnEnd::TakenOver)));
    assert_eq!(f.fake.opens().len(), 1);
    // Even when an ordinary supervisor and the detached close both observe
    // the same unconfirmed exit, they report it only once.
    assert!(matches!(
        f.host.resume_queue(&chat_id).await,
        Err(HostError::PermissionRestartCleanupUnconfirmed)
    ));
    for _ in 0..2 {
        assert_eq!(
            f.host.stop_all(StopReason::Quit).await,
            [UnconfirmedCleanup {
                chat_id: chat_id.clone(),
                reason: reason.clone()
            }]
        );
    }
    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    f.host.resume(&chat_id, ResumeMode::Native).await.unwrap();
    assert_eq!(f.fake.opens().len(), 2);
    // Shutdown's deadline is on the paused clock, but the journal saves on a real thread.
    settle(&f.host).await;
    f.wait_for_chat_saved(&chat_id).await;
    assert_eq!(f.host.stop_all(StopReason::Quit).await, []);
}

#[tokio::test(start_paused = true)]
async fn a_saved_takeover_reply_dispatches_after_its_queue_read_recovers() {
    saved_takeover_reply_retries_failed_read(1).await;
}

#[tokio::test(start_paused = true)]
async fn a_saved_takeover_reply_dispatches_after_its_chat_read_recovers() {
    saved_takeover_reply_retries_failed_read(2).await;
}

#[tokio::test(start_paused = true)]
async fn a_live_queue_retries_a_transient_read_without_another_event() {
    live_queue_retries_one_failed_read(false).await;
}

#[tokio::test(start_paused = true)]
async fn a_live_queue_read_retry_obeys_a_new_pause() {
    live_queue_retries_one_failed_read(true).await;
}

async fn live_queue_retries_one_failed_read(pause: bool) {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    let chat_id = f.chat.id.clone();
    let waiting = Arc::new(AtomicBool::new(false));
    let reads_after_end = Arc::new(AtomicUsize::new(0));
    let reads = reads_after_end.clone();
    let armed = waiting.clone();
    let warm = warm_opener(&path);
    f.host = ChatHost::new(
        Arc::new(move || {
            let core = warm()?;
            if armed.load(Ordering::SeqCst)
                && core.chat(&chat_id)?.active_turn.is_none()
                && reads.fetch_add(1, Ordering::SeqCst) == 0
            {
                // Fail the coalesced chat + queue read as pump tries to select
                // a saved queued message.
                return Err(Error::NoDataDirectory);
            }
            Ok(core)
        }),
        vec![Arc::new(f.fake.clone())],
    )
    .unwrap();
    f.send("first").await;
    let queued = f.queue("drain this").await;
    waiting.store(true, Ordering::SeqCst);
    // Not `emit`: waiting for saves can outlast the 250 ms before the read is retried.
    assert!(
        f.fake
            .emit(turn_ended(turn_1(), TurnOutcome::Completed))
            .await
    );
    eventually(|| reads_after_end.load(Ordering::SeqCst) >= 1).await;
    assert_eq!(reads_after_end.load(Ordering::SeqCst), 1);
    assert!(f.message(&queued.id).attempts.is_empty());
    if pause {
        f.core().set_chat_queue_paused(&f.chat.id, true).unwrap();
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    settle(&f.host).await;
    assert!(reads_after_end.load(Ordering::SeqCst) > 1);
    if pause {
        assert_eq!(f.submits().len(), 1);
        assert_eq!(f.queued(), ["drain this"]);
        assert!(f.message(&queued.id).attempts.is_empty());
    } else {
        assert_eq!(f.submits().len(), 2);
        assert_eq!(f.submits()[1].text, "drain this");
        assert_eq!(f.message(&queued.id).attempts.len(), 1);
    }
}

async fn saved_takeover_reply_retries_failed_read(fail_read: usize) {
    let f = Fixture::new(FakeAdapter::codex());
    let (chat_id, _) = f.automation_chat();
    let reads = Arc::new(AtomicUsize::new(0));
    let fails = Arc::new(AtomicUsize::new(0));
    let opener: WorkspaceOpener = {
        let (path, chat_id, reads, fails) = (
            f.path.clone(),
            chat_id.clone(),
            reads.clone(),
            fails.clone(),
        );
        Arc::new(move || {
            let core = WorkspaceSession::for_file(&path)?.workspace()?;
            // Admission, takeover queue placement, then dispatch's Chat read.
            if core.automation_chat_harness(&chat_id)?.is_none()
                && reads.fetch_add(1, Ordering::SeqCst) == fail_read
            {
                fails.fetch_add(1, Ordering::SeqCst);
                return Err(Error::NoDataDirectory);
            }
            Ok(core)
        })
    };
    let host = ChatHost::new(opener, vec![Arc::new(f.fake.clone())]).unwrap();

    let send = || {
        host.send(
            &chat_id,
            Some("takeover-reply"),
            "Saved reply",
            SendMode::Auto,
        )
    };
    let receipt = send().await.unwrap();
    settle(&host).await;
    assert_eq!(fails.load(Ordering::SeqCst), 1);
    assert!(f.submits().is_empty());
    assert_eq!(f.core().chat_queue(&chat_id).unwrap()[0].id, receipt.id);

    tokio::time::sleep(Duration::from_secs(2)).await;
    settle(&host).await;
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.submits()[0].text, "Saved reply");
    assert!(f.core().chat_queue(&chat_id).unwrap().is_empty());

    let repeated = send().await.unwrap();
    settle(&host).await;
    assert_eq!(repeated.id, receipt.id);
    assert_eq!(f.submits().len(), 1);
    assert_eq!(
        repeated.attempts.len(),
        1,
        "the retained input has exactly one attempt after the read retry"
    );
}

#[tokio::test(start_paused = true)]
async fn a_pending_open_blocks_both_resume_paths_until_late_cleanup_finishes() {
    let f = Fixture::new(FakeAdapter::codex());
    let first_open = f.fake.hold_next_open();
    f.send("Resume this input").await;
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_open_attempts(1))
        .await
        .unwrap();
    assert_eq!(f.live().await.opening, Some(ChatSessionOrigin::New));
    assert!(f.fake.opens().is_empty());

    f.storage_up.store(false, Ordering::SeqCst);
    let storage_failure = f.host.resume_queue(&f.chat.id).await.unwrap_err();
    f.storage_up.store(true, Ordering::SeqCst);

    // Both commands reach the same supervisor before it records the hold.
    let mut explicit = Box::pin(f.host.resume(&f.chat.id, ResumeMode::Native));
    let mut queue = Box::pin(f.host.resume_queue(&f.chat.id));
    poll_fn(|context| {
        assert!(explicit.as_mut().poll(context).is_pending());
        assert!(queue.as_mut().poll(context).is_pending());
        Poll::Ready(())
    })
    .await;
    let explicit = explicit.await;
    assert!(
        matches!(
            explicit,
            Err(HostError::PermissionRestartCleanupUnconfirmed)
        ),
        "after storage failure {storage_failure:?}, explicit resume returned {explicit:?}"
    );
    queue.await.unwrap();
    settle(&f.host).await;
    assert!(f.fake.opens().is_empty());
    assert!(f.submits().is_empty());

    let first_close = f.fake.hold_next_close();
    first_open.send(()).unwrap();
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 1);
    assert!(matches!(f.fake.written().as_slice(), [Written::Close(_)]));
    first_close.send(()).unwrap();
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 2);
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.submits()[0].text, "Resume this input");
}

#[tokio::test(start_paused = true)]
async fn a_storage_failure_stops_admission_and_the_runtime_until_storage_returns() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;

    f.storage_up.store(false, Ordering::SeqCst);
    assert!(f.fake.emit(text_delta("lost")).await);
    tokio::time::sleep(Duration::from_secs(60)).await;

    let written = f.fake.written();
    assert!(matches!(written[1], Written::Interrupt(_)));
    assert!(matches!(written[2], Written::Close(_)));
    let refused = f.host.send(&f.chat.id, None, "more", SendMode::Auto).await;
    assert!(matches!(refused, Err(HostError::StorageFailed(_))));

    f.storage_up.store(true, Ordering::SeqCst);
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::StorageFailed { .. })
    ));
    f.send("again").await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Unknown);
    assert_eq!(
        f.first_ending(),
        Some(TurnEnding::StoppedByTicketd(StopReason::StorageFailed))
    );
    assert_eq!(f.submits()[1].text, "again");
    assert_eq!(f.live().await.problem, None);
}

#[tokio::test(start_paused = true)]
async fn a_failed_drain_shows_and_retries_in_a_chat_with_nothing_pending() {
    let f = Fixture::new(FakeAdapter::codex());
    let other = new_chat(&mut f.core(), "codex", f._dir.path());
    f.host.attach(&other.id).await.unwrap();
    f.send("first").await;

    f.storage_up.store(false, Ordering::SeqCst);
    assert!(f.fake.emit(text_delta("lost")).await);
    tokio::time::sleep(Duration::from_secs(60)).await;
    // The other Chat saved nothing, but its next save would queue behind the failure.
    assert!(matches!(
        f.host.live()[&other.id].problem,
        Some(ChatProblem::StorageFailed { .. })
    ));

    f.storage_up.store(true, Ordering::SeqCst);
    f.host.recover_storage(&other.id).await.unwrap();
    assert_eq!(f.host.attach(&other.id).await.unwrap().0.live.problem, None);
    tokio::time::timeout(Duration::from_secs(10), async {
        while !f
            .core()
            .chat_snapshot(&f.chat.id, 50)
            .unwrap()
            .items
            .iter()
            .any(|item| matches!(item, ChatItem::Message(message) if message.text.contains("lost")))
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the restarted drain saves the first Chat's history");
}

#[tokio::test(start_paused = true)]
async fn a_guide_read_failure_settles_the_attempt_and_stops_the_runtime() {
    use ticketd_core::{DocumentPatch, WriteRequest, WriteResult};

    let f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let WriteResult::Document(guide) = core.write(None, WriteRequest::CreateWorkflowGuide).unwrap()
    else {
        panic!("expected an agent guide");
    };
    core.change_document(
        &guide.id,
        DocumentPatch {
            body: Some("Frozen retry guide.".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let db = rusqlite::Connection::open(&f.path).unwrap();
    // Keep the frozen snapshot bytes and store them as a BLOB to fail the later text read.
    db.execute_batch(
        "CREATE TRIGGER fail_guide_read AFTER INSERT ON chat_submission_attempts BEGIN
             UPDATE chats SET workflow_guide = CAST(workflow_guide AS BLOB) WHERE id = NEW.chat_id;
         END;",
    )
    .unwrap();

    let first = f.queue("Retry this input").await;
    let second = f.queue("Send after it").await;
    let mut changed = f.host.changed();
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    let stopped = tokio::time::timeout(Duration::from_secs(10), async {
        while !f.host.live().get(&f.chat.id).is_some_and(|live| {
            !live.running
                && !live.saving
                && matches!(live.problem, Some(ChatProblem::StorageFailed { .. }))
        }) {
            changed.changed().await.unwrap();
        }
    })
    .await;
    assert!(
        stopped.is_ok(),
        "the guide read failure should close the runtime and settle the attempt without another command"
    );
    assert!(matches!(f.fake.written().as_slice(), [Written::Close(_)]));
    let recorded = f.message(&first.id);
    assert_eq!(recorded.text, "Retry this input");
    let [attempt] = recorded.attempts.as_slice() else {
        panic!("the first input should have one recorded attempt");
    };
    assert_eq!(attempt.delivery, ChatDelivery::NotDelivered);
    assert!(recorded.queued);
    let waiting = f.message(&second.id);
    assert!(waiting.queued);
    assert!(waiting.attempts.is_empty());

    db.execute_batch(
        "DROP TRIGGER fail_guide_read;
         UPDATE chats SET workflow_guide = CAST(workflow_guide AS TEXT);",
    )
    .unwrap();
    f.host.recover_storage(&f.chat.id).await.unwrap();
    f.host.send_queued_now(&f.chat.id, &first.id).await.unwrap();
    let sent = f.wait_for_submissions(1).await;
    assert!(sent[0].text.contains("Frozen retry guide."));
    assert!(sent[0].text.ends_with("\n\nRetry this input"));
    let retried = f.message(&first.id);
    assert_eq!(retried.text, "Retry this input");
    assert_eq!(retried.attempts.len(), 2);
    assert_eq!(&retried.attempts[0], attempt);
    assert!(f.message(&second.id).attempts.is_empty());
}

#[tokio::test(start_paused = true)]
async fn storage_recovery_keeps_an_unconfirmed_shutdown_visible() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let reason = "child processes may remain".to_owned();
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: reason.clone(),
    });

    f.storage_up.store(false, Ordering::SeqCst);
    assert!(f.fake.emit(text_delta("lost")).await);
    tokio::time::sleep(Duration::from_secs(60)).await;
    f.storage_up.store(true, Ordering::SeqCst);
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::StorageFailed { .. })
    ));

    f.host.recover_storage(&f.chat.id).await.unwrap();
    assert_eq!(
        f.live().await.problem,
        Some(ChatProblem::CleanupUnconfirmed { reason })
    );
    assert_eq!(
        f.first_ending(),
        Some(TurnEnding::StoppedByTicketd(StopReason::StorageFailed))
    );
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_workspace_lock_while_opening_storage_does_not_interrupt_the_turn() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let session = WorkspaceSession::for_file(&f.path).unwrap();
    let locked = Arc::new(AtomicUsize::new(0));
    let report_lock = Arc::clone(&locked);
    f.host = ChatHost::new(
        Arc::new(move || {
            if report_lock
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_ok()
            {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    Some("database is locked".into()),
                )
                .into());
            }
            session.workspace()
        }),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
    )
    .unwrap();
    f.send("first").await;
    f.emit(text_delta("response")).await;

    locked.store(4, Ordering::SeqCst);
    tokio::time::sleep(TEXT_CHECKPOINT_INTERVAL + Duration::from_millis(1)).await;
    settle(&f.host).await;
    assert_eq!(locked.load(Ordering::SeqCst), 0);
    assert!(!f.host.live()[&f.chat.id].saving);
    assert_eq!(f.live().await.problem, None);
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);
    assert_eq!(f.fake.written().len(), 1);
    assert!(f.items().iter().any(|item| matches!(
        item,
        ChatItem::Message(message) if message.role == ChatRole::Assistant && message.text == "response"
    )));

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Completed);
}

#[tokio::test(start_paused = true)]
async fn a_turn_with_no_final_event_stays_active_until_contact_is_lost() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.queue("second").await;

    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);
    assert_eq!(f.live().await.activity, Activity::Working);
    assert_eq!(f.submits().len(), 1);

    f.fake.lose_process().await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Unknown);
    assert_eq!(f.live().await.activity, Activity::Idle);
    assert_eq!(f.queued(), ["second"]);
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn first_send_retries_when_codex_identified_a_thread_before_receiving_input() {
    let f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let checkout = managed_checkout(&mut core, f._dir.path());
    core.set_chat_execution_folder(&f.chat.id, checkout.path.to_str().unwrap(), false)
        .unwrap();
    let prepare = || {
        f.host
            .prepare_first_send(&f.chat.id, StartSettings::default())
    };

    prepare().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("thread-without-input"),
    })
    .await;
    assert_eq!(
        core.chat(&f.chat.id).unwrap().native_session_id.as_deref(),
        Some("thread-without-input")
    );
    assert!(core.chat_first_input_text(&f.chat.id).unwrap().is_none());
    f.fake.lose_process().await;
    settle(&f.host).await;

    prepare().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("retry-thread"),
    })
    .await;
    let opens = f.fake.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].session, SessionStart::New);
    assert_eq!(opens[0].working_directory, opens[1].working_directory);
    assert_eq!(
        core.chat(&f.chat.id).unwrap().native_session_id.as_deref(),
        Some("retry-thread")
    );
    f.send("first input").await;
    let submitted = f.wait_for_submissions(1).await;
    assert_eq!(submitted.len(), 1);
    assert_eq!(submitted[0].text, "first input");
}

#[tokio::test(start_paused = true)]
async fn a_failed_native_resume_keeps_the_chat_readable_and_a_fresh_session_is_explicit() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.fake.lose_process().await;
    settle(&f.host).await;
    f.fake.fail_next_open(Problem {
        kind: ProblemKind::NativeHistoryUnavailable,
        message: "the session file is missing".to_owned(),
        detail: None,
        resets_at: None,
    });

    let resumed = f.host.resume(&f.chat.id, ResumeMode::Native).await;
    assert!(matches!(
        resumed,
        Err(HostError::Harness(problem)) if problem.kind == ProblemKind::NativeHistoryUnavailable
    ));
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    let (view, _subscription) = f.host.attach(&f.chat.id).await.unwrap();
    assert!(!view.snapshot.items.is_empty());
    assert!(matches!(
        view.live.problem,
        Some(ChatProblem::OpenFailed {
            native_resume: true,
            ..
        })
    ));
    assert_eq!(
        f.fake.opens().len(),
        1,
        "no session was started automatically"
    );

    let fresh = ResumeMode::FreshSession {
        history: "Earlier: we agreed on the plan.".to_owned(),
    };
    f.host.resume(&f.chat.id, fresh).await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-2"),
    })
    .await;
    eventually(|| {
        f.items().iter().any(|item| {
            matches!(item, ChatItem::Session(session) if session.native_session_id == "native-2")
        })
    })
    .await;

    assert_eq!(f.fake.opens()[1].session, SessionStart::New);
    assert_eq!(f.submits().len(), 1, "nothing was replayed");
    let sessions: Vec<_> = f
        .items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Session(session) => Some((session.native_session_id, session.origin)),
            _ => None,
        })
        .collect();
    assert_eq!(
        sessions,
        [
            ("native-1".to_owned(), ChatSessionOrigin::New),
            ("native-2".to_owned(), ChatSessionOrigin::FreshSession),
        ]
    );

    f.send("continue").await;
    assert_eq!(
        f.wait_for_submissions(2).await[1].text,
        "Earlier: we agreed on the plan.\n\ncontinue"
    );
}

#[tokio::test(start_paused = true)]
async fn quit_stops_runtimes_refuses_new_work_and_reports_unconfirmed_cleanup() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "child processes may remain".to_owned(),
    });

    let unconfirmed = f.host.quit().await;

    assert_eq!(
        unconfirmed,
        [UnconfirmedCleanup {
            chat_id: f.chat.id.clone(),
            reason: "child processes may remain".to_owned(),
        }]
    );
    let written = f.fake.written();
    assert!(matches!(written[1], Written::Interrupt(_)));
    assert!(matches!(written[2], Written::Close(_)));
    assert_eq!(f.turns()[0].state, ChatTurnState::Unknown);
    let refused = f.host.send(&f.chat.id, None, "more", SendMode::Auto).await;
    assert!(matches!(refused, Err(HostError::Quitting)));
}

#[tokio::test(start_paused = true)]
async fn archive_leaves_the_turn_running_and_trash_stops_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;

    f.core().set_chat_archived(&f.chat.id, true).unwrap();
    f.host.notify_changed(&f.chat.id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(f.fake.written().len(), 1);
    assert!(f.live().await.running);

    assert_eq!(f.host.trash(&f.chat.id).await.unwrap(), None);
    assert!(matches!(f.fake.written().last(), Some(Written::Close(_))));
    assert!(!f.live().await.running);
    let refused = f.host.send(&f.chat.id, None, "more", SendMode::Auto).await;
    assert!(matches!(
        refused,
        Err(HostError::Core(Error::ChatTrashed(_)))
    ));
}

#[tokio::test(start_paused = true)]
async fn chats_run_at_the_same_time_each_in_its_own_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut core = Workspace::open(&path).unwrap();
    let (codex_chat, claude_chat) = (
        new_chat(&mut core, "codex", dir.path()),
        new_chat(&mut core, "claude-code", dir.path()),
    );
    drop(core);
    let codex = FakeAdapter::codex();
    let claude = FakeAdapter::new(
        &ticketd_core::harnesses::CLAUDE_CODE,
        Capabilities {
            steering: Capability::Unknown {
                reason: "not probed".to_owned(),
            },
        },
    );
    let opener: WorkspaceOpener = {
        let path = path.clone();
        warm_opener(&path)
    };
    let adapters: Vec<Arc<dyn HarnessAdapter>> =
        vec![Arc::new(codex.clone()), Arc::new(claude.clone())];
    let host = ChatHost::new(opener, adapters).unwrap();

    let core = Workspace::open(&path).unwrap();
    host.send(&codex_chat.id, None, "one", SendMode::Auto)
        .await
        .unwrap();
    // Leave Codex working after its start commits, so Claude's send can write.
    eventually(|| core.chat(&codex_chat.id).unwrap().active_turn.is_some()).await;
    host.send(&claude_chat.id, None, "two", SendMode::Auto)
        .await
        .unwrap();
    eventually(|| core.chat(&claude_chat.id).unwrap().active_turn.is_some()).await;

    for (chat, fake) in [(&codex_chat, &codex), (&claude_chat, &claude)] {
        assert!(core.chat(&chat.id).unwrap().active_turn.is_some());
        assert_eq!(fake.opens().len(), 1);
        assert_eq!(fake.written().len(), 1);
    }
}

/// A host that tells the Agent what ticketd really tells it.
fn telling_host(path: &std::path::Path, fake: &FakeAdapter) -> ChatHost {
    let workspace = warm_opener(path);
    let told = workspace.clone();
    ChatHost::with_context(
        workspace,
        vec![Arc::new(fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |chat_id, scratchpad| {
            let workspace = told().map_err(|error| error.to_string())?;
            ticketd_chat_host::context::for_chat(
                &workspace,
                chat_id,
                &crate::support::ready_cli(),
                scratchpad,
            )
            .map(Some)
            .map_err(|error| error.to_string())
        })),
    )
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn every_chat_has_a_scratchpad_its_agent_is_told_and_that_outlasts_the_session() {
    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = telling_host(&f.path, &f.fake);
    f.send("first").await;
    let told = f.wait_for_submissions(1).await.remove(0).text;

    let folder = f.fake.opens()[0].scratchpad.clone().unwrap();
    assert!(folder.is_dir());
    assert!(told.contains(folder.to_str().unwrap()), "{told}");
    let project = std::path::PathBuf::from(&f.chat.execution_folder)
        .canonicalize()
        .unwrap();
    assert!(!folder.starts_with(project));
    std::fs::write(folder.join("draft.html"), "work").unwrap();
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-1"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;

    // Another Chat has its own.
    let other = new_chat(&mut f.core(), "codex", f._dir.path());
    f.host
        .send(&other.id, None, "hello", SendMode::Auto)
        .await
        .unwrap();
    settle(&f.host).await;
    assert_ne!(f.fake.opens()[1].scratchpad.as_ref(), Some(&folder));

    // The same folder after a restart, with what was in it.
    assert!(f.host.quit().await.is_empty());
    // The old host holds the Workspace's Chat journal until it is dropped.
    let elsewhere = temp_workspace().unwrap();
    Workspace::open(&elsewhere.1).unwrap();
    let idle = start_durable_host(&elsewhere.1, &f.storage_up, &f.fake);
    drop(std::mem::replace(&mut f.host, idle));
    settle(&f.host).await;
    f.host = telling_host(&f.path, &f.fake);
    f.send("again").await;
    assert_eq!(f.fake.opens()[2].scratchpad.as_ref(), Some(&folder));
    assert_eq!(
        std::fs::read_to_string(folder.join("draft.html")).unwrap(),
        "work"
    );
}

#[tokio::test(start_paused = true)]
async fn a_cleared_scratchpad_is_made_again_and_goes_with_its_chat() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.wait_for_submissions(1).await;
    let folder = f.fake.opens()[0].scratchpad.clone().unwrap();
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-1"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;

    // The system clears its temporary files while the session is open.
    std::fs::remove_dir_all(&folder).unwrap();
    f.send("second").await;
    f.wait_for_submissions(2).await;
    assert!(folder.is_dir());

    f.host.trash(&f.chat.id).await.unwrap();
    assert!(!folder.exists());
}

/// A Design attempt of one screen whose working copy is in `folder`.
fn design_copy_in(core: &mut Workspace, folder: &std::path::Path, dir: &std::path::Path) -> String {
    let manifest = dir.join("ticketd-design.json");
    std::fs::write(
        &manifest,
        r#"{"screens":[{"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"}]}"#,
    )
    .unwrap();
    let attempt = core
        .start_artifact_attempt(
            "attempt",
            NewArtifactAttempt {
                target: ArtifactAttemptTarget::New {
                    title: "Checkout".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                },
                design: Some(manifest),
                unit: None,
                total: None,
                primary: None,
                note: None,
                agent: None,
            },
        )
        .unwrap();
    core.fill_design_copy(&attempt.id, folder).unwrap();
    attempt.id
}

#[tokio::test(start_paused = true)]
async fn a_stopped_turn_and_a_trashed_chat_save_the_working_copy_first() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("draw it").await;
    f.wait_for_submissions(1).await;
    let folder = f.fake.opens()[0].scratchpad.clone().unwrap();
    let id = design_copy_in(&mut f.core(), &folder, f._dir.path());
    let copy = folder.join(format!("design-{id}"));
    std::fs::write(copy.join("bag.html"), "<p>bag</p>").unwrap();

    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-1"),
        outcome: TurnOutcome::Interrupted,
        submissions: Vec::new(),
    })
    .await;
    // The folder is read off the async threads, which the paused clock does not wait for.
    let mut done = 0;
    for _ in 0..1_000 {
        done = f.core().artifact_attempt(&id).unwrap().attempt.done;
        if done == 1 {
            break;
        }
        tokio::task::yield_now().await;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(done, 1);

    // What was written since is saved before the folder goes with its Chat.
    std::fs::write(copy.join("bag.html"), "<p>bag, last words</p>").unwrap();
    f.host.trash(&f.chat.id).await.unwrap();
    assert!(!folder.exists());
    let core = f.core();
    let (_, preview) = core.open_artifact_attempt_html_preview(&id).unwrap();
    assert_eq!(
        preview.read(&core, "bag.html").unwrap().bytes,
        b"<p>bag, last words</p>"
    );
}

#[tokio::test(start_paused = true)]
async fn a_new_session_gets_the_ticketd_context_once_and_it_is_kept_apart_from_the_input() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(|chat_id, _| {
            Ok(Some(format!("context for {chat_id}")))
        })),
    )
    .unwrap();

    let first = f.send("first").await;
    f.wait_for_submissions(1).await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-1"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.send("second").await;
    let submissions = f.wait_for_submissions(2).await;

    let context = format!("context for {}", f.chat.id);
    assert_eq!(submissions[0].text, format!("{context}\n\nfirst"));
    assert_eq!(submissions[1].text, "second");
    assert_eq!(f.message(&first.id).text, "first");
    let kept: Vec<_> = f
        .items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == CONTEXT_RECORD_NAME => Some(tool.input),
            _ => None,
        })
        .collect();
    assert_eq!(kept, [context]);
}

#[tokio::test(start_paused = true)]
async fn a_chat_without_links_sends_its_frozen_guide_instead_of_the_current_document() {
    use ticketd_core::{DocumentPatch, WriteRequest, WriteResult};

    let f = fixture_with_link_context(FakeAdapter::codex(), || Ok(()));
    let mut core = f.core();
    let WriteResult::Document(guide) = core.write(None, WriteRequest::CreateWorkflowGuide).unwrap()
    else {
        panic!("expected an agent guide");
    };
    let update = |core: &mut Workspace, title: &str, body: &str| {
        core.change_document(
            &guide.id,
            DocumentPatch {
                title: Some(Some(title.into())),
                body: Some(body.into()),
                ..Default::default()
            },
        )
        .unwrap();
    };
    update(
        &mut core,
        "Everyday workflow",
        "Guide text at the first send.",
    );

    let first = f.send("first").await;
    let sent = f.wait_for_submissions(1).await;
    assert!(sent[0].text.contains("linked records: 0"));
    assert!(sent[0].text.contains("Guide text at the first send."));
    assert!(sent[0].text.ends_with("\n\nfirst"));
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let status = core
        .chat_workflow_guide_status(&f.chat.id)
        .unwrap()
        .unwrap();
    assert_eq!(status.document_id, guide.id);
    assert!(!status.changed);
    assert!(status.available);
    update(&mut core, "Renamed workflow", "Edited guide text.");
    let status = core
        .chat_workflow_guide_status(&f.chat.id)
        .unwrap()
        .unwrap();
    assert_eq!(status.title, "Everyday workflow");
    assert!(status.changed);
    let ticket = core.create_ticket("New link").unwrap();
    f.host
        .send_linking(
            &f.chat.id,
            "second",
            SendMode::Auto,
            Vec::new(),
            vec![ChatLink {
                kind: ChatLinkKind::Ticket,
                id: ticket.id,
            }],
        )
        .await
        .unwrap();
    let sent = f.wait_for_submissions(2).await;
    assert!(sent[1].text.contains("linked records: 1"));
    assert!(sent[1].text.contains("Guide text at the first send."));
    assert!(sent[1].text.contains("Everyday workflow"));
    assert!(!sent[1].text.contains("Edited guide text."));
    assert!(sent[1].text.ends_with("\n\nsecond"));

    assert_eq!(f.message(&first.id).text, "first");
    let step = f
        .items()
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == CONTEXT_RECORD_NAME => Some(tool),
            _ => None,
        })
        .unwrap();
    assert!(step.input.contains("linked records: 0"));
    assert!(!step.input.contains("Guide text at the first send."));
    assert_eq!(
        step.output.as_deref(),
        Some("Agent guide: Everyday workflow")
    );
}

#[tokio::test(start_paused = true)]
async fn a_project_no_guide_stays_frozen_when_link_changes_refresh_context() {
    use ticketd_core::{
        DocumentPatch, EffectiveGuideSource, InstructionMode, InstructionTopic,
        ProjectWorkflowGuideChoice, WriteRequest, WriteResult,
    };

    let mut f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let checkout = f._dir.path().join("checkout");
    std::fs::create_dir(&checkout).unwrap();
    let project = core
        .create_project("Billing", checkout.to_str().unwrap())
        .unwrap();
    let project_link = ChatLink {
        kind: ChatLinkKind::Project,
        id: project.id.clone(),
    };
    core.set_chat_link(&f.chat.id, project_link.clone(), true)
        .unwrap();
    core.choose_project_workflow_guide(&project.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();
    core.create_project_topic_instructions(
        &project.id,
        InstructionTopic::Plans,
        "Update the rollout plan.",
        InstructionMode::Append,
    )
    .unwrap();
    let WriteResult::Document(guide) = core.write(None, WriteRequest::CreateWorkflowGuide).unwrap()
    else {
        panic!("expected an agent guide");
    };
    core.change_document(
        &guide.id,
        DocumentPatch {
            body: Some("Workspace handoff details.".into()),
            ..Default::default()
        },
    )
    .unwrap();

    let opener: WorkspaceOpener = {
        let path = f.path.clone();
        warm_opener(&path)
    };
    let context_workspace = opener.clone();
    f.host = ChatHost::with_context(
        opener,
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |chat_id, scratchpad| {
            let workspace = context_workspace().map_err(|error| error.to_string())?;
            ticketd_chat_host::context::for_chat(
                &workspace,
                chat_id,
                &crate::support::ready_cli(),
                scratchpad,
            )
            .map(Some)
            .map_err(|error| error.to_string())
        })),
    )
    .unwrap();
    f.send("first").await;
    let sent = f.wait_for_submissions(1).await;
    let project_command = format!("`ticketd instructions plans --project {}`", project.id);
    assert!(sent[0].text.contains(&project_command), "{}", sent[0].text);
    assert!(!sent[0].text.contains("Workspace handoff details."));
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    core.set_chat_link(&f.chat.id, project_link, false).unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("second").await;
    let sent = f.wait_for_submissions(2).await;
    assert!(
        sent[1]
            .text
            .contains("`ticketd instructions <topic> --workspace`")
    );
    assert!(!sent[1].text.contains(&project_command));
    assert!(!sent[1].text.contains("Workspace handoff details."));
    let frozen = core.chat_workflow_guide_view(&f.chat.id).unwrap();
    assert!(frozen.guide.is_none());
    assert_eq!(
        frozen.source,
        Some(EffectiveGuideSource::ProjectNone {
            project_id: project.id,
            project_name: "Billing".into(),
        })
    );
}

#[tokio::test(start_paused = true)]
async fn live_state_is_readable_without_a_view_and_cleared_when_the_chat_stops() {
    let f = Fixture::new(FakeAdapter::codex());
    let mut changed = f.host.changed();
    changed.borrow_and_update();

    f.send("first").await;

    assert!(changed.has_changed().unwrap());
    assert_eq!(f.host.live()[&f.chat.id].activity, Activity::Working);
    f.host.stop_all(ticketd_chat_host::StopReason::Quit).await;
    assert!(f.host.live().is_empty());
}

/// The journal's stored observation batches, one payload text each.
fn journal_batches(f: &Fixture) -> Vec<String> {
    let journal = f.path.with_extension("sqlite3.chat-journal.sqlite3");
    let connection =
        rusqlite::Connection::open_with_flags(journal, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut rows = connection
        .prepare("SELECT CAST(payload AS TEXT) FROM chat_pending_observations ORDER BY position")
        .unwrap();
    rows.query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_steer_and_its_notice_are_one_journal_batch() {
    // Both loss signals settle through `settle_steers`; this drives the submit result's.
    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    f.send("initial").await;
    let reply = f.fake.hold_next_submit();
    f.send("pending follow-up").await;
    assert_eq!(f.submits().len(), 2);
    // Let what was recorded so far reach the Workspace; from here on, with storage
    // down, the journal keeps every batch so they can be read back.
    settle(&f.host).await;
    std::thread::sleep(Duration::from_millis(300));
    settle(&f.host).await;
    f.storage_up.store(false, Ordering::SeqCst);
    reply.send(SubmitReply::ReportLossBeforeEvent).unwrap();
    let mut uncertain = Vec::new();
    for _ in 0..50 {
        settle(&f.host).await;
        // The journal is written on another thread, in real time.
        std::thread::sleep(Duration::from_millis(20));
        uncertain = journal_batches(&f)
            .into_iter()
            .filter(|batch| batch.contains("\"submission_uncertain\""))
            .collect();
        if !uncertain.is_empty() {
            break;
        }
    }
    assert_eq!(uncertain.len(), 1, "one batch for the unconfirmed steer");
    assert!(
        uncertain[0].contains("\"observation\":\"notice\"")
            && uncertain[0].contains("pending follow-up"),
        "the notice naming the steer is in the same batch"
    );
}

fn notices(f: &Fixture) -> Vec<String> {
    f.items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Notice(notice) => Some(notice.text),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn input_a_turn_only_processed_is_not_uncertain_after_a_restart() {
    let f = Fixture::new(FakeAdapter::codex());
    // As Claude Code does: the write is never acknowledged, only correlated with a turn.
    f.fake.script_submit(SubmitReply::Timeout);
    let input = f.send("first").await;
    let attempt = f.message(&input.id).attempts[0].id.clone();
    f.emit(EventKind::SubmissionEvidence {
        submission: SubmissionId(attempt.clone()),
        evidence: DeliveryEvidence::Processing { turn: turn_1() },
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: turn_1(),
        outcome: TurnOutcome::Completed,
        submissions: vec![SubmissionId(attempt)],
    })
    .await;
    f.host.quit().await;

    start_host(&f.path, &f.storage_up, &f.fake);

    let attempts = f.message(&input.id).attempts;
    assert_eq!(attempts[0].delivery, ChatDelivery::Possible);
    assert!(attempts[0].received());
    assert!(!f.message(&input.id).awaits_decision());
    assert_eq!(f.turns()[0].state, ChatTurnState::Completed);
}

#[tokio::test(start_paused = true)]
async fn a_stop_before_the_turn_is_known_becomes_unconfirmed_and_the_wait_for_it_is_bounded() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.script_submit(SubmitReply::Timeout);
    let input = f.send("first").await;
    f.queue("later").await;

    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    assert_eq!(f.live().await.stop, Some(StopState::Requested));

    tokio::time::sleep(INTERRUPT_TIMEOUT).await;
    let live = f.live().await;
    assert_eq!(live.stop, Some(StopState::Unconfirmed));
    assert_eq!(live.activity, Activity::Working);

    tokio::time::sleep(DELIVERY_CONFIRMATION_TIMEOUT).await;
    let live = f.live().await;
    assert_eq!(live.activity, Activity::Idle);
    assert!(!live.delivery_unconfirmed);
    assert_eq!(live.stop, None);
    assert!(f.message(&input.id).awaits_decision());
    assert_eq!(f.submits().len(), 1, "nothing was sent again");
    assert_eq!(f.queued(), ["later"]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_turn_keeps_its_problem_kind_and_notices_and_settings_reach_later_views() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::Notice {
        turn: None,
        kind: NoticeKind::EffectiveSettings,
        message: "settings".to_owned(),
        detail: Some(ProviderDetail::new("settings", r#"{"model":"m"}"#)),
    })
    .await;
    f.emit(EventKind::Notice {
        turn: Some(turn_1()),
        kind: NoticeKind::Retrying,
        message: "Reconnecting (2/5)".to_owned(),
        detail: None,
    })
    .await;
    f.emit(turn_ended(
        turn_1(),
        TurnOutcome::Failed(Problem {
            kind: ProblemKind::QuotaExhausted,
            message: "You have hit your usage limit".to_owned(),
            detail: None,
            resets_at: Some(1_730_948_100),
        }),
    ))
    .await;

    // Nothing was attached while this happened; it is all in the records.
    let turn = f.turns().remove(0);
    assert_eq!(turn.state, ChatTurnState::Failed);
    assert_eq!(turn.problem.as_deref(), Some("quota_exhausted"));
    assert_eq!(turn.problem_resets_at, Some(1_730_948_100));
    assert_eq!(problem_kind("quota_exhausted"), ProblemKind::QuotaExhausted);
    assert_eq!(notices(&f), ["Reconnecting (2/5)"]);
    let chat = f.core().chat(&f.chat.id).unwrap();
    assert_eq!(chat.effective_settings.as_deref(), Some(r#"{"model":"m"}"#));
}

#[tokio::test(start_paused = true)]
async fn a_trashed_chat_cannot_be_resumed() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.host.trash(&f.chat.id).await.unwrap();

    for mode in [
        ResumeMode::Native,
        ResumeMode::FreshSession {
            history: "earlier".to_owned(),
        },
    ] {
        let refused = f.host.resume(&f.chat.id, mode).await;
        assert!(matches!(
            refused,
            Err(HostError::Core(Error::ChatTrashed(_)))
        ));
    }
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 1, "no runtime was started");
}

#[tokio::test(start_paused = true)]
async fn a_chat_trashed_during_retained_runtime_cleanup_cannot_be_resumed() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "the exit could not be observed".to_owned(),
    });
    let setting = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    setting.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;
    assert!(!f.live().await.running);

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    let cleanup = f.fake.hold_next_close();
    let original = f.fake.opens()[0].generation;
    let (resumed, ()) = tokio::join!(f.host.resume(&f.chat.id, ResumeMode::Native), async {
        settle(&f.host).await;
        let closes = f
            .fake
            .written()
            .into_iter()
            .filter(|command| *command == Written::Close(original))
            .count();
        assert_eq!(closes, 2, "resume is waiting for cleanup");
        assert!(f.core().set_chat_trashed(&f.chat.id, true).unwrap().trashed);
        cleanup.send(()).unwrap();
    });

    assert_eq!(
        f.fake.opens().len(),
        1,
        "no replacement runtime was started"
    );
    assert!(matches!(
        resumed,
        Err(HostError::Core(Error::ChatTrashed(id))) if id == f.chat.id
    ));
}

#[tokio::test(start_paused = true)]
async fn the_feed_of_a_view_ends_when_the_supervisor_of_its_chat_stops() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let (_view, mut subscription) = f.host.attach(&f.chat.id).await.unwrap();

    f.host.stop_all(ticketd_chat_host::StopReason::Quit).await;

    let ended = tokio::time::timeout(Duration::from_secs(60), async {
        while subscription.next().await.is_some() {}
    });
    assert!(ended.await.is_ok(), "the feed must end, not wait forever");
}

/// Asks again while the Chat is still saving, which happens on a thread that paused
/// time does not wait for. A refusal has changed nothing.
async fn once_saved(ask: impl AsyncFn() -> Result<(), HostError>) {
    let mut answer = ask().await;
    for _ in 0..1_000 {
        if !matches!(answer, Err(HostError::Working)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        tokio::time::sleep(Duration::from_millis(1)).await;
        answer = ask().await;
    }
    answer.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_resend_is_a_new_submission_of_that_input_alone_and_only_when_asked() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.script_submit(SubmitReply::LoseProcess);
    let input = f.send("first").await;
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(f.submits().len(), 1, "nothing is resent by itself");
    f.queue("later").await;

    once_saved(async || f.host.resend(&f.chat.id, &input.id).await).await;
    settle(&f.host).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    let sent: Vec<_> = f.submits().into_iter().map(|sent| sent.text).collect();
    assert_eq!(sent, ["first", "first"]);
    let attempts = f.message(&input.id).attempts;
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].delivery, ChatDelivery::Uncertain);
    assert_eq!(attempts[0].decision, Some(ChatDeliveryDecision::Resent));
    assert_ne!(f.submits()[0].submission, f.submits()[1].submission);
    assert_eq!(f.queued(), ["later"], "the queue waits for the person");
    // It was decided once; there is nothing left to resend.
    once_saved(async || f.host.resend(&f.chat.id, &input.id).await).await;
    settle(&f.host).await;
    assert_eq!(f.submits().len(), 2);
    assert_eq!(notices(&f).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_context_that_cannot_be_read_is_said_and_the_session_starts_without_it() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(|_, _| {
            Err("the workspace could not be opened".to_owned())
        })),
    )
    .unwrap();

    f.send("first").await;

    assert_eq!(f.wait_for_submissions(1).await[0].text, "first");
    assert!(notices(&f)[0].contains("the workspace could not be opened"));
}

#[tokio::test(start_paused = true)]
async fn an_early_harness_rejection_keeps_the_attachment_message_editable() {
    let f = Fixture::new(FakeAdapter::without_steering());
    let reply = f.fake.hold_next_submit();
    let message = f.send_file("Read this", SendMode::Auto).await;
    let reason = "This model cannot read the attachment.".to_owned();
    f.emit(EventKind::SubmissionEvidence {
        submission: f.submits()[0].submission.clone(),
        evidence: DeliveryEvidence::Rejected {
            reason: reason.clone(),
        },
    })
    .await;
    reply.send(SubmitReply::Timeout).unwrap();
    settle(&f.host).await;

    let live = f.live().await;
    assert_eq!(
        live.problem,
        Some(ChatProblem::DispatchRefused { detail: reason })
    );
    assert!(!live.delivery_unconfirmed);
    assert_eq!(
        f.message(&message.id).attempts[0].delivery,
        ChatDelivery::Rejected
    );
    assert_eq!(f.submits().len(), 1);
    assert_eq!(
        f.host
            .prepare_queue_edit(&f.chat.id, &message.id)
            .await
            .unwrap(),
        ("Read this".to_owned(), vec![saved_file()])
    );
}

#[tokio::test(start_paused = true)]
async fn a_discarded_message_is_never_sent_even_when_its_rejection_arrives_late() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.script_submit(SubmitReply::Timeout);
    let input = f.send("first").await;
    tokio::time::sleep(DELIVERY_CONFIRMATION_TIMEOUT + Duration::from_secs(1)).await;
    settle(&f.host).await;
    assert!(f.message(&input.id).awaits_decision());
    f.core()
        .discard_uncertain_chat_submission(&f.chat.id, &input.id)
        .unwrap();
    f.host.notify_changed(&f.chat.id).await.unwrap();

    // The harness turns out to have refused it, after the person set it aside.
    f.emit(EventKind::SubmissionEvidence {
        submission: f.submits()[0].submission.clone(),
        evidence: DeliveryEvidence::Rejected {
            reason: "late".to_owned(),
        },
    })
    .await;
    f.wait_for_saved().await;
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    let after = f.message(&input.id);
    assert_eq!(after.attempts[0].delivery, ChatDelivery::Rejected);
    assert_eq!(
        after.attempts[0].decision,
        Some(ChatDeliveryDecision::Discarded)
    );
    assert!(!after.queued && !after.awaits_decision());
    assert_eq!(f.queued(), [] as [&str; 0]);
    assert_eq!(
        f.submits().len(),
        1,
        "a discarded message is not sent again"
    );
}

#[tokio::test(start_paused = true)]
async fn a_refused_resend_returns_the_message_to_the_person_and_keeps_the_uncertainty() {
    let f = Fixture::new(FakeAdapter::codex());
    f.fake.script_submit(SubmitReply::LoseProcess);
    let input = f.send_file("first", SendMode::Auto).await;
    f.fake
        .script_submit(SubmitReply::Reject("not now".to_owned()));

    once_saved(async || f.host.resend(&f.chat.id, &input.id).await).await;
    settle(&f.host).await;
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    let after = f.message(&input.id);
    let deliveries: Vec<_> = after.attempts.iter().map(|a| a.delivery).collect();
    assert_eq!(
        deliveries,
        [ChatDelivery::Uncertain, ChatDelivery::Rejected]
    );
    assert!(after.awaits_decision(), "the person decides again");
    assert_eq!(f.queued(), [] as [&str; 0]);
    assert_eq!(f.submits().len(), 2, "the refused resend is not repeated");

    // Asking again is a new submission of the same message.
    once_saved(async || f.host.resend(&f.chat.id, &input.id).await).await;
    settle(&f.host).await;
    let submits = f.submits();
    assert_eq!(submits.len(), 3);
    for submit in submits {
        assert_eq!(submit.text, "first");
        assert_eq!(submit.attachments, [saved_file()]);
    }
    assert_eq!(f.message(&input.id).attempts.len(), 3);
    assert_eq!(f.message(&input.id).attachments, input.attachments);
}

#[tokio::test(start_paused = true)]
async fn an_unavailable_optional_capability_is_a_stored_notice_and_never_the_chats_problem() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::Notice {
        turn: Some(turn_1()),
        kind: NoticeKind::CapabilityUnavailable,
        message: "The MCP server 'github' did not start".to_owned(),
        detail: None,
    })
    .await;

    let live = f.live().await;
    assert_eq!(live.problem, None, "it is not what stops a Chat");
    assert_eq!(live.activity, Activity::Working, "the turn goes on");
    assert_eq!(notices(&f), ["The MCP server 'github' did not start"]);

    // Other work stays available, and a real problem is reported as before.
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.send("second").await;
    assert_eq!(f.submits().len(), 2);
    f.fake.lose_process().await;
    settle(&f.host).await;
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::RuntimeLost { .. })
    ));
}

#[tokio::test(start_paused = true)]
async fn a_host_handle_taken_before_a_restore_can_start_nothing_during_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let held = f.host.clone();

    assert_eq!(f.host.begin_restore().await.unwrap(), Vec::new());
    assert_eq!(f.fake.opens().len(), 1);
    let refused = held.send(&f.chat.id, None, "during", SendMode::Auto).await;
    assert!(matches!(refused, Err(HostError::Restoring)));
    assert!(matches!(
        held.attach(&f.chat.id).await,
        Err(HostError::Restoring)
    ));
    assert!(matches!(
        held.resume(&f.chat.id, ResumeMode::Native).await,
        Err(HostError::Restoring)
    ));
    assert!(matches!(
        held.notify_changed(&f.chat.id).await,
        Err(HostError::Restoring)
    ));
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(
        f.fake.opens().len(),
        1,
        "no harness starts during a restore"
    );
    assert!(
        held.live().is_empty(),
        "no supervisor runs during a restore"
    );
    assert_eq!(f.queued(), [] as [&str; 0], "nothing was saved either");

    f.host.finish_restore();
    held.send(&f.chat.id, None, "after", SendMode::Auto)
        .await
        .unwrap();
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 2);
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    // Switching Chat off closes the host the same way.
    assert_eq!(f.host.turn_off().await, Vec::new());
    let refused = held.send(&f.chat.id, None, "while off", SendMode::Auto);
    assert!(matches!(refused.await, Err(HostError::TurnedOff)));
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(
        f.fake.opens().len(),
        2,
        "no harness starts while Chat is off"
    );
    f.host.turn_on();
    assert!(held.attach(&f.chat.id).await.is_ok());
}

/// L7: an idle harness that exits ended its session; no turn failed.
#[tokio::test(start_paused = true)]
async fn a_harness_that_exits_while_idle_is_not_a_failed_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    f.fake.lose_process().await;
    settle(&f.host).await;

    let live = f.live().await;
    assert_eq!(live.problem, None);
    assert_eq!(live.activity, Activity::Idle);
    assert!(!live.running);
    assert!(!f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert_eq!(f.turns()[0].state, ChatTurnState::Completed);
    // The next message opens the session again.
    f.send("second").await;
    assert_eq!(f.fake.opens().len(), 2);
    assert_eq!(f.submits().len(), 2);
}

/// L7: ticketd closing an idle runtime itself (trash) is not a lost harness either.
#[tokio::test(start_paused = true)]
async fn closing_an_idle_runtime_leaves_no_problem_behind() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    assert_eq!(f.host.trash(&f.chat.id).await.unwrap(), None);
    f.core().set_chat_trashed(&f.chat.id, false).unwrap();
    f.host.notify_changed(&f.chat.id).await.unwrap();
    settle(&f.host).await;

    assert_eq!(f.live().await.problem, None);
}

/// L6: Resume on a paused queue opens a session when none is live, and the queue goes
/// out in the order it was saved.
#[tokio::test(start_paused = true)]
async fn resuming_the_queue_with_no_session_opens_one_and_sends_in_queue_order() {
    let f = Fixture::new(FakeAdapter::codex());
    f.queue("older").await;
    let core = f.core();
    f.host.stop(&f.chat.id).await.unwrap();
    // Stop accepts the pause before the background writer commits it.
    eventually(|| core.chat(&f.chat.id).unwrap().queue_paused).await;
    f.queue("old").await;
    assert!(f.fake.opens().is_empty(), "queueing starts nothing");

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    let texts =
        |submissions: Vec<Submission>| submissions.into_iter().map(|s| s.text).collect::<Vec<_>>();
    assert_eq!(texts(f.wait_for_submissions(1).await), ["older"]);
    assert_eq!(f.fake.opens().len(), 1);
    // The fake records the submission before the supervisor commits the active turn.
    eventually(|| core.chat(&f.chat.id).unwrap().active_turn.is_some()).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(texts(f.wait_for_submissions(2).await), ["older", "old"]);
}

/// L6: a message sent while older input waits in a queue that is not paused goes after
/// it, and the queue runs.
#[tokio::test(start_paused = true)]
async fn a_message_sent_while_older_input_waits_in_a_running_queue_goes_after_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.queue("older").await;
    f.send("newer").await;

    let texts = |f: &Fixture| f.submits().into_iter().map(|s| s.text).collect::<Vec<_>>();
    assert_eq!(texts(&f), ["older"], "queue order is kept");
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(texts(&f), ["older", "newer"]);
}

/// L8: streamed text is shown without reading the workspace for every fragment, so a
/// fast harness does not leave the view seconds behind it.
#[tokio::test(start_paused = true)]
async fn streamed_text_does_not_read_the_workspace_for_every_fragment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let chat = new_chat(&mut Workspace::open(&path).unwrap(), "codex", dir.path());
    let fake = FakeAdapter::codex();
    let opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = opens.clone();
    let warm = warm_opener(&path);
    let host = ChatHost::new(
        Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            warm()
        }),
        vec![Arc::new(fake.clone()) as Arc<dyn HarnessAdapter>],
    )
    .unwrap();
    host.send(&chat.id, None, "first", SendMode::Auto)
        .await
        .unwrap();
    settle(&host).await;
    let (_view, mut subscription) = host.attach(&chat.id).await.unwrap();
    assert!(fake.emit(text_delta("start ")).await);
    settle(&host).await;

    let before = opens.load(Ordering::SeqCst);
    for _ in 0..200 {
        assert!(fake.emit(text_delta("word ")).await);
    }
    tokio::time::sleep(TEXT_UPDATE_INTERVAL * 2).await;

    let reads = opens.load(Ordering::SeqCst) - before;
    assert!(reads < 10, "{reads} workspace opens for 200 fragments");
    let shown: String = drain(&mut subscription)
        .await
        .into_iter()
        .filter_map(|update| match update {
            ChatUpdate::Text { delta, .. } => Some(delta),
            _ => None,
        })
        .collect();
    assert!(shown.ends_with(&"word ".repeat(200)), "{shown}");
}

/// L5: a notice the harness repeats word for word is kept once per session.
#[tokio::test(start_paused = true)]
async fn a_notice_the_harness_repeats_is_kept_once_per_session() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let repeated = || {
        [
            EventKind::Notice {
                turn: None,
                kind: NoticeKind::Warning,
                message: "Codex reported a warning".to_owned(),
                detail: None,
            },
            EventKind::Unknown {
                summary: "Unrecognized Codex message: thread/new".to_owned(),
                detail: ProviderDetail::new("thread/new", "{}"),
            },
        ]
    };
    for _ in 0..3 {
        for event in repeated() {
            f.emit(event).await;
        }
    }
    assert_eq!(
        notices(&f),
        [
            "Codex reported a warning",
            "Unrecognized Codex message: thread/new"
        ]
    );

    // A new session says it again, once.
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.host.stop_all(ticketd_chat_host::StopReason::Quit).await;
    f.send("second").await;
    for _ in 0..2 {
        for event in repeated() {
            f.emit(event).await;
        }
    }
    assert_eq!(notices(&f).len(), 4);
}

#[tokio::test(start_paused = true)]
async fn an_ordinary_linked_attachment_reaches_a_live_session_with_its_context() {
    linked_attachment_reaches_the_session_with_context(None).await;
}

#[tokio::test(start_paused = true)]
async fn an_auto_linked_attachment_waits_for_a_new_turn_with_its_context() {
    linked_attachment_reaches_the_session_with_context(Some(SendMode::Auto)).await;
}

#[tokio::test(start_paused = true)]
async fn send_now_defers_a_linked_attachment_and_leaves_the_paused_queue_alone() {
    linked_attachment_reaches_the_session_with_context(Some(SendMode::Queue)).await;
}

fn fixture_with_link_context(
    fake: FakeAdapter,
    before_read: impl Fn() -> Result<(), String> + Send + Sync + 'static,
) -> Fixture {
    let mut f = Fixture::new(fake);
    let path = f.path.clone();
    let context_path = path.clone();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |chat_id, _| {
            before_read()?;
            let chat = Workspace::open(&context_path)
                .and_then(|core| core.chat(chat_id))
                .map_err(|error| error.to_string())?;
            Ok(Some(format!("linked records: {}", chat.links.len())))
        })),
    )
    .unwrap();
    f
}

#[tokio::test(start_paused = true)]
async fn a_linked_image_that_needs_a_new_turn_checks_its_model_before_replacing_held_input() {
    let f = fixture_with_link_context(FakeAdapter::codex(), || Ok(()));
    let link = |name| ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket(name).unwrap().id,
    };
    let existing = link("Existing link");
    let added = link("New link");
    f.core()
        .add_chat_links(&f.chat.id, std::slice::from_ref(&existing))
        .unwrap();
    let mut changed = f.host.changed();
    f.send("Start the image-capable turn").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !f
            .host
            .live()
            .get(&f.chat.id)
            .is_some_and(|live| live.steering.is_some() && !live.saving)
        {
            changed.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    f.fake.set_image_input(false);
    f.fake.set_steer_image_input(true);
    let image = ChatAttachmentContent::from_data_url(
        "pixel.png",
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/F9sAAAAASUVORK5CYII=",
        100,
    ).unwrap();

    let steered = f
        .host
        .send_linking(
            &f.chat.id,
            "This image can steer",
            SendMode::Auto,
            vec![image.clone()],
            vec![existing.clone()],
        )
        .await
        .unwrap();
    let submissions = f.wait_for_submissions(2).await;
    assert!(matches!(submissions[1].kind, SubmissionKind::Steer { .. }));
    // The harness write precedes the acknowledgment's Workspace commit.
    eventually(|| {
        f.message(&steered.id)
            .attempts
            .iter()
            .any(|attempt| attempt.delivery == ChatDelivery::Acknowledged)
    })
    .await;

    let original = f.queue("Keep this held input").await;
    assert!(
        f.host
            .confirm_queue_edit(&f.chat.id, &original.id, "hold")
            .await
            .unwrap()
    );
    assert!(matches!(
        f.host.send_with_edit(
            &f.chat.id, Some("image-edit"), "This image needs a new turn", SendMode::Auto,
            vec![image], Some(ChatQueueEdit { replaces: vec![original.id.clone()], links: vec![added] }),
        ).await,
        Err(HostError::Core(Error::Chat(reason)))
            if reason.contains(ticketd_chat_host::Refusal::ImageInputUnsupported.reason())
    ));
    let chat = f.core().chat(&f.chat.id).unwrap();
    assert_eq!(chat.links, [existing]);
    assert!(!chat.queue_paused);
    assert!(f.message(&original.id).editing);
    assert_eq!(f.submits().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn repeated_link_requests_wait_for_context_while_unrelated_input_steers() {
    let f = fixture_with_link_context(FakeAdapter::codex(), || Ok(()));
    f.send("first").await;
    f.wait_for_submissions(1).await;
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Requested twice").unwrap().id,
    };
    let first = f
        .host
        .send_linking(
            &f.chat.id,
            "first linked reply",
            SendMode::Auto,
            vec![saved_file()],
            vec![link.clone()],
        )
        .await
        .unwrap();
    let second = f
        .host
        .send_linking(
            &f.chat.id,
            "second linked reply",
            SendMode::Auto,
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    f.send("ordinary steer").await;
    let submissions = f.wait_for_submissions(2).await;
    assert_eq!(submissions.len(), 2);
    assert_eq!(submissions[1].text, "ordinary steer");
    assert!(matches!(submissions[1].kind, SubmissionKind::Steer { .. }));
    assert!(f.message(&first.id).attempts.is_empty());
    assert!(f.message(&second.id).attempts.is_empty());

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submissions = f.wait_for_submissions(4).await;
    assert_eq!(
        submissions[2].text,
        "linked records: 1\n\nfirst linked reply"
    );
    assert_eq!(submissions[2].kind, SubmissionKind::StartTurn);
    assert_eq!(submissions[3].text, "second linked reply");
    assert_eq!(
        submissions[3].kind,
        SubmissionKind::Steer {
            expected_turn: NativeTurnId::new("turn-2")
        }
    );
}

#[tokio::test(start_paused = true)]
async fn an_existing_link_saved_before_acknowledgement_waits_if_the_turn_cannot_steer() {
    let f = fixture_with_link_context(FakeAdapter::without_steering(), || Ok(()));
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Already linked").unwrap().id,
    };
    f.core()
        .add_chat_links(&f.chat.id, std::slice::from_ref(&link))
        .unwrap();
    let first = f.fake.hold_next_submit();
    f.send("first").await;
    assert_eq!(
        f.wait_for_submissions(1).await[0].text,
        "linked records: 1\n\nfirst"
    );
    let linked = f
        .host
        .send_linking(
            &f.chat.id,
            "Read this too",
            SendMode::Auto,
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    first.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;
    assert!(f.message(&linked.id).attempts.is_empty());
    assert_eq!(f.submits().len(), 1);

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submissions = f.wait_for_submissions(2).await;
    assert_eq!(submissions[1].kind, SubmissionKind::StartTurn);
    assert_eq!(submissions[1].text, "Read this too");
    assert_eq!(submissions[1].attachments, [saved_file()]);
    assert_eq!(f.message(&linked.id).attempts.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_failed_live_link_context_read_retries_before_dispatch() {
    linked_context_recovers_without_an_extra_attempt(LinkedContextSession::Live).await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_initial_link_context_read_retries_before_first_dispatch() {
    linked_context_recovers_without_an_extra_attempt(LinkedContextSession::New).await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_takeover_link_context_read_retries_before_first_dispatch() {
    linked_context_recovers_without_an_extra_attempt(LinkedContextSession::Takeover).await;
}

#[tokio::test(start_paused = true)]
async fn a_reopened_queue_waits_for_context_before_sending_a_saved_takeover_reply() {
    linked_context_recovers_without_an_extra_attempt(LinkedContextSession::TakeoverQueue).await;
}

#[tokio::test(start_paused = true)]
async fn send_now_checks_the_context_of_a_saved_queued_takeover_reply() {
    linked_context_recovers_without_an_extra_attempt(LinkedContextSession::TakeoverSendNow).await;
}

#[tokio::test(start_paused = true)]
async fn resend_checks_stored_link_context_after_restarting_the_supervisor() {
    linked_resend_preserves_context(true).await;
}

#[tokio::test(start_paused = true)]
async fn resend_of_a_live_unconfirmed_linked_input_keeps_its_context() {
    linked_resend_preserves_context(false).await;
}

#[tokio::test(start_paused = true)]
async fn stop_cancels_a_resend_waiting_on_link_context() {
    let hold_read = Arc::new(AtomicBool::new(false));
    let source = hold_read.clone();
    let (reading, mut started) = tokio::sync::mpsc::unbounded_channel();
    let f = fixture_with_link_context(FakeAdapter::codex(), move || {
        if source.swap(false, Ordering::SeqCst) {
            let (release, permit) = std::sync::mpsc::channel();
            let _ = reading.send(release);
            let _ = permit.recv();
        }
        Ok(())
    });
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Link for resend").unwrap().id,
    };
    f.fake.script_submit(SubmitReply::Timeout);
    let original = f
        .host
        .send_linking(
            &f.chat.id,
            "Unconfirmed",
            SendMode::Auto,
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    f.wait_for_submissions(1).await;
    tokio::time::sleep(DELIVERY_CONFIRMATION_TIMEOUT + Duration::from_secs(1)).await;
    assert!(f.message(&original.id).awaits_decision());
    let queued = f.queue("Leave paused").await;

    hold_read.store(true, Ordering::SeqCst);
    f.host.links_changed(&f.chat.id).await.unwrap();
    let release = tokio::time::timeout(Duration::from_secs(10), started.recv())
        .await
        .unwrap()
        .unwrap();
    once_saved(async || f.host.resend(&f.chat.id, &original.id).await).await;
    assert_eq!(f.submits().len(), 1);
    f.host.stop(&f.chat.id).await.unwrap();
    release.send(()).unwrap();

    f.send("Ordinary after Stop").await;
    let submissions = f.wait_for_submissions(2).await;
    assert_eq!(
        submissions[1].text,
        "linked records: 1\n\nOrdinary after Stop"
    );
    assert_eq!(f.message(&original.id).attempts.len(), 1);
    assert!(f.message(&original.id).awaits_decision());
    assert!(f.message(&queued.id).attempts.is_empty());
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);

    let active = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(active) = f
                .turns()
                .into_iter()
                .find(|turn| turn.state == ChatTurnState::Active)
            {
                break active;
            }
            settle(&f.host).await;
        }
    })
    .await
    .unwrap();
    let turn = NativeTurnId::new(active.native_turn_id.unwrap());
    f.emit(turn_ended(turn, TurnOutcome::Completed)).await;
    once_saved(async || f.host.resend(&f.chat.id, &original.id).await).await;
    let submissions = f.wait_for_submissions(3).await;
    assert_eq!(submissions[2].text, "Unconfirmed");
    assert_eq!(submissions[2].attachments, [saved_file()]);
    assert!(f.message(&queued.id).attempts.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_different_linked_input_carries_snapshot_after_an_unconfirmed_attempt() {
    new_input_delivers_an_unconfirmed_context_snapshot(false).await;
}

#[tokio::test(start_paused = true)]
async fn an_intervening_ordinary_turn_delivers_context_for_the_later_linked_input() {
    new_input_delivers_an_unconfirmed_context_snapshot(true).await;
}

async fn new_input_delivers_an_unconfirmed_context_snapshot(ordinary_in_between: bool) {
    let f = fixture_with_link_context(FakeAdapter::codex(), || Ok(()));
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Shared link").unwrap().id,
    };
    f.fake.script_submit(SubmitReply::Timeout);
    let original = f
        .host
        .send_linking(
            &f.chat.id,
            "Unconfirmed A",
            SendMode::Auto,
            vec![saved_file()],
            vec![link.clone()],
        )
        .await
        .unwrap();
    assert_eq!(
        f.wait_for_submissions(1).await[0].text,
        "linked records: 1\n\nUnconfirmed A"
    );
    tokio::time::sleep(DELIVERY_CONFIRMATION_TIMEOUT + Duration::from_secs(1)).await;
    assert!(f.message(&original.id).awaits_decision());
    let queued = f.queue("Leave paused").await;
    let linked_index = if ordinary_in_between {
        f.send("Unrelated B").await;
        assert_eq!(
            f.wait_for_submissions(2).await[1].text,
            "linked records: 1\n\nUnrelated B"
        );
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        2
    } else {
        1
    };

    let next = f
        .host
        .send_linking(
            &f.chat.id,
            "Different linked input",
            SendMode::Auto,
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    let submissions = f.wait_for_submissions(linked_index + 1).await;
    assert_eq!(
        submissions[linked_index].text,
        if ordinary_in_between {
            "Different linked input"
        } else {
            "linked records: 1\n\nDifferent linked input"
        }
    );
    assert_eq!(submissions[linked_index].attachments, [saved_file()]);
    let original = f.message(&original.id);
    assert!(original.awaits_decision());
    assert_eq!(original.attempts.len(), 1);
    assert_eq!(original.attempts[0].delivery, ChatDelivery::Uncertain);
    assert_eq!(original.attempts[0].decision, None);
    assert_eq!(f.message(&next.id).attempts.len(), 1);
    assert!(f.message(&queued.id).attempts.is_empty());
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
}

#[tokio::test(start_paused = true)]
async fn resend_with_already_delivered_link_context_refreshes_once() {
    let reads = Arc::new(AtomicUsize::new(0));
    let source = reads.clone();
    let f = fixture_with_link_context(FakeAdapter::codex(), move || {
        source.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f
            .core()
            .create_ticket("Previously delivered link")
            .unwrap()
            .id,
    };
    f.core()
        .add_chat_links(&f.chat.id, std::slice::from_ref(&link))
        .unwrap();
    f.send("first").await;
    assert_eq!(
        f.wait_for_submissions(1).await[0].text,
        "linked records: 1\n\nfirst"
    );
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.fake.script_submit(SubmitReply::Timeout);
    let saved = f
        .host
        .send_linking(
            &f.chat.id,
            "Unconfirmed",
            SendMode::Auto,
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    assert_eq!(f.wait_for_submissions(2).await[1].text, "Unconfirmed");
    tokio::time::sleep(DELIVERY_CONFIRMATION_TIMEOUT + Duration::from_secs(1)).await;
    assert!(f.message(&saved.id).awaits_decision());
    f.queue("Keep queued").await;

    once_saved(async || f.host.resend(&f.chat.id, &saved.id).await).await;
    let submissions = f.wait_for_submissions(3).await;
    assert_eq!(submissions[2].text, "Unconfirmed");
    assert_eq!(submissions[2].attachments, [saved_file()]);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(
        reads.load(Ordering::SeqCst),
        2,
        "one initial read and one resend reread"
    );
    assert_eq!(f.queued(), ["Keep queued"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
}

async fn linked_resend_preserves_context(restart: bool) {
    let unavailable = Arc::new(AtomicBool::new(false));
    let source = unavailable.clone();
    let f = fixture_with_link_context(FakeAdapter::codex(), move || {
        if source.load(Ordering::SeqCst) {
            Err("context source unavailable".to_owned())
        } else {
            Ok(())
        }
    });
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Linked reply to retry").unwrap().id,
    };
    f.fake.script_submit(SubmitReply::Timeout);
    let saved = f
        .host
        .send_linking(
            &f.chat.id,
            "Read this",
            SendMode::Auto,
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    f.wait_for_submissions(1).await;
    tokio::time::sleep(DELIVERY_CONFIRMATION_TIMEOUT + Duration::from_secs(1)).await;
    assert!(f.message(&saved.id).awaits_decision());
    let later = f.queue("Keep waiting").await;
    if restart {
        assert!(f.host.stop_all(StopReason::Quit).await.is_empty());
        unavailable.store(true, Ordering::SeqCst);
    }

    once_saved(async || f.host.resend(&f.chat.id, &saved.id).await).await;
    if restart {
        wait_for_context_read_failure(&f).await;
        assert_eq!(f.submits().len(), 1);
        assert_eq!(f.message(&saved.id).attempts.len(), 1);
        unavailable.store(false, Ordering::SeqCst);
    }
    let submissions = f.wait_for_submissions(2).await;
    assert_eq!(submissions[1].kind, SubmissionKind::StartTurn);
    assert_eq!(submissions[1].text, "linked records: 1\n\nRead this");
    assert_eq!(submissions[1].attachments, [saved_file()]);
    let attempts = f.message(&saved.id).attempts;
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].delivery, ChatDelivery::Uncertain);
    assert_eq!(attempts[0].decision, Some(ChatDeliveryDecision::Resent));
    assert_ne!(submissions[0].submission, submissions[1].submission);
    assert_eq!(f.queued(), ["Keep waiting"]);
    assert!(f.message(&later.id).attempts.is_empty());
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert_eq!(f.fake.opens().len(), if restart { 2 } else { 1 });
}

async fn wait_for_context_read_failure(f: &Fixture) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !notices(f)
            .iter()
            .any(|notice| notice.contains("context source unavailable"))
        {
            settle(&f.host).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_unrelated_auto_send_starts_while_a_paused_linked_input_cannot_read_context() {
    let unavailable = Arc::new(AtomicBool::new(false));
    let source = unavailable.clone();
    let f = fixture_with_link_context(FakeAdapter::codex(), move || {
        if source.load(Ordering::SeqCst) {
            Err("context source unavailable".to_owned())
        } else {
            Ok(())
        }
    });
    f.send("first").await;
    f.wait_for_submissions(1).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.host.stop(&f.chat.id).await.unwrap();
    unavailable.store(true, Ordering::SeqCst);
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Queued linked record").unwrap().id,
    };
    let linked = f
        .host
        .send_linking(
            &f.chat.id,
            "Keep queued",
            SendMode::Queue,
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    wait_for_context_read_failure(&f).await;

    f.send("unrelated").await;
    let submissions = f.wait_for_submissions(2).await;
    assert_eq!(submissions[1].kind, SubmissionKind::StartTurn);
    assert_eq!(submissions[1].text, "unrelated");
    assert_eq!(f.queued(), ["Keep queued"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert!(f.message(&linked.id).attempts.is_empty());

    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;
    unavailable.store(false, Ordering::SeqCst);
    f.host
        .send_queued_now(&f.chat.id, &linked.id)
        .await
        .unwrap();
    let submissions = f.wait_for_submissions(3).await;
    assert_eq!(submissions[2].text, "linked records: 1\n\nKeep queued");
    assert_eq!(submissions[2].attachments, [saved_file()]);
    assert_eq!(f.message(&linked.id).attempts.len(), 1);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
}

enum LinkedContextSession {
    Live,
    New,
    Takeover,
    TakeoverQueue,
    TakeoverSendNow,
}

async fn linked_context_recovers_without_an_extra_attempt(session: LinkedContextSession) {
    let failing = Arc::new(AtomicBool::new(false));
    let state = failing.clone();
    let mut f = fixture_with_link_context(FakeAdapter::codex(), move || {
        if state.load(Ordering::SeqCst) {
            Err("context source unavailable".to_owned())
        } else {
            Ok(())
        }
    });
    if matches!(
        session,
        LinkedContextSession::Takeover
            | LinkedContextSession::TakeoverQueue
            | LinkedContextSession::TakeoverSendNow
    ) {
        let (chat_id, _) = f.automation_chat();
        f.chat = f.core().chat(&chat_id).unwrap();
    }
    if matches!(session, LinkedContextSession::Live) {
        f.send("first").await;
        f.wait_for_submissions(1).await;
    }
    failing.store(true, Ordering::SeqCst);
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Linked record").unwrap().id,
    };
    let saved = f
        .host
        .send_linking(
            &f.chat.id,
            "Read the linked record",
            match session {
                LinkedContextSession::TakeoverQueue | LinkedContextSession::TakeoverSendNow => {
                    SendMode::Queue
                }
                _ => SendMode::Auto,
            },
            vec![saved_file()],
            vec![link],
        )
        .await
        .unwrap();
    match session {
        LinkedContextSession::TakeoverQueue | LinkedContextSession::TakeoverSendNow => {
            assert!(
                f.fake.opens().is_empty(),
                "saving the queued reply starts no runtime"
            );
            assert!(f.submits().is_empty());
            assert!(f.message(&saved.id).requires_link_context);
            if matches!(session, LinkedContextSession::TakeoverQueue) {
                once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
            } else {
                f.host.send_queued_now(&f.chat.id, &saved.id).await.unwrap();
            }
        }
        _ => {}
    }
    let failed_reads = || {
        notices(&f)
            .into_iter()
            .filter(|notice| notice.contains("context source unavailable"))
            .count()
    };
    wait_for_context_read_failure(&f).await;
    let before = if matches!(session, LinkedContextSession::Live) {
        f.send("ordinary steer").await;
        let submissions = f.wait_for_submissions(2).await;
        assert_eq!(submissions[1].text, "ordinary steer");
        assert!(matches!(submissions[1].kind, SubmissionKind::Steer { .. }));
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        2
    } else {
        0
    };
    assert_eq!(f.submits().len(), before);
    assert!(f.message(&saved.id).attempts.is_empty());
    assert_eq!(failed_reads(), 1);
    assert_eq!(f.queued(), ["Read the linked record"]);

    failing.store(false, Ordering::SeqCst);
    let submissions = f.wait_for_submissions(before + 1).await;
    let sent = &submissions[before];
    assert_eq!(sent.kind, SubmissionKind::StartTurn);
    assert_eq!(sent.text, "linked records: 1\n\nRead the linked record");
    assert_eq!(sent.attachments, [saved_file()]);
    assert_eq!(f.message(&saved.id).attempts.len(), 1);
    assert!(f.queued().is_empty());
    assert_eq!(failed_reads(), 1);
}

async fn linked_attachment_reaches_the_session_with_context(active_mode: Option<SendMode>) {
    let f = fixture_with_link_context(FakeAdapter::codex(), || Ok(()));
    if active_mode.is_some() {
        f.host.stop(&f.chat.id).await.unwrap();
        f.queue("stay paused").await;
    }
    f.send("first").await;
    f.wait_for_submissions(1).await;
    if active_mode.is_none() {
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    }

    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("Attachment context").unwrap().id,
    };
    let file =
        ChatAttachmentContent::from_data_url("notes.txt", "data:text/plain;base64,bm90ZXM=", 100)
            .unwrap();
    let attached = f
        .host
        .send_linking(
            &f.chat.id,
            "Attached",
            active_mode.unwrap_or(SendMode::Auto),
            vec![file.clone()],
            vec![link],
        )
        .await
        .unwrap();
    settle(&f.host).await;

    if active_mode == Some(SendMode::Queue) {
        f.host
            .send_queued_now(&f.chat.id, &attached.id)
            .await
            .unwrap();
    }
    let new_turn = if active_mode.is_some() {
        f.send("ordinary text").await;
        let submissions = f.wait_for_submissions(2).await;
        assert_eq!(submissions.len(), 2);
        assert_eq!(submissions[1].text, "ordinary text");
        assert!(matches!(submissions[1].kind, SubmissionKind::Steer { .. }));
        assert!(f.message(&attached.id).attempts.is_empty());
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        assert_eq!(f.queued(), ["stay paused"]);
        assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
        2
    } else {
        1
    };
    assert_eq!(f.fake.opens().len(), 1);
    let submissions = f.wait_for_submissions(new_turn + 1).await;
    assert_eq!(submissions[new_turn].kind, SubmissionKind::StartTurn);
    assert_eq!(submissions[new_turn].text, "linked records: 1\n\nAttached");
    assert_eq!(submissions[new_turn].attachments, [file]);
}

/// A linked queue edit starts a refresh while the first native session opens.
#[tokio::test]
async fn a_linked_edit_during_open_holds_link_context_but_sends_the_first_turns_guide() {
    use ticketd_core::{DocumentPatch, WriteRequest, WriteResult};

    let mut f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let WriteResult::Document(guide) = core.write(None, WriteRequest::CreateWorkflowGuide).unwrap()
    else {
        panic!("expected an agent guide");
    };
    let update_guide = |core: &mut Workspace, title: &str, body: &str| {
        core.change_document(
            &guide.id,
            DocumentPatch {
                title: Some(Some(title.into())),
                body: Some(body.into()),
                ..Default::default()
            },
        )
        .unwrap();
    };
    update_guide(&mut core, "Everyday workflow", "Original guide text.");
    let path = f.path.clone();
    let context_path = path.clone();
    let (read, mut context_reads) = tokio::sync::mpsc::unbounded_channel();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |chat_id, _| {
            let chat = Workspace::open(&context_path)
                .and_then(|core| core.chat(chat_id))
                .map_err(|error| error.to_string())?;
            let count = chat.links.len();
            let (release, permit) = std::sync::mpsc::channel();
            if read.send((count, release)).is_err() || permit.recv().is_err() {
                return Ok(None);
            }
            Ok(Some(format!("linked records: {count}")))
        })),
    )
    .unwrap();
    f.host.stop(&f.chat.id).await.unwrap();
    let open = f.fake.hold_next_open();
    let first = f.send("first").await;
    let (count, first_read) = tokio::time::timeout(Duration::from_secs(10), context_reads.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(count, 0);
    let original = f.queue("Original").await;
    assert!(
        f.host
            .confirm_queue_edit(&f.chat.id, &original.id, "hold")
            .await
            .unwrap()
    );

    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f
            .core()
            .create_ticket("Link for the edited input")
            .unwrap()
            .id,
    };
    let edited = f
        .host
        .send_with_edit(
            &f.chat.id,
            Some("edit"),
            "Edited",
            SendMode::Queue,
            vec![saved_file()],
            Some(ChatQueueEdit {
                replaces: vec![original.id],
                links: vec![link],
            }),
        )
        .await
        .unwrap();
    first_read.send(()).unwrap();
    open.send(()).unwrap();
    let (count, linked_read) = tokio::time::timeout(Duration::from_secs(10), context_reads.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(count, 1);

    let sent = f.wait_for_submissions(1).await;
    assert!(!sent[0].text.contains("linked records:"));
    assert!(sent[0].text.contains("Original guide text."));
    assert!(sent[0].text.ends_with("\n\nfirst"));
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert_eq!(f.queued(), ["Edited"]);
    assert!(f.message(&edited.id).attempts.is_empty());

    f.emit(EventKind::TurnEnded {
        turn: turn_1(),
        outcome: TurnOutcome::Completed,
        submissions: vec![sent[0].submission.clone()],
    })
    .await;
    assert_eq!(f.message(&first.id).text, "first");
    // The journal writes the turn's end on its own thread: wait for the record to land
    // instead of guessing how long that takes.
    let mut step = None;
    for _ in 0..500 {
        step = f.items().into_iter().find_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == CONTEXT_RECORD_NAME => Some(tool),
            _ => None,
        });
        if step.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let step = step.unwrap();
    assert!(step.input.is_empty());
    assert_eq!(
        step.output.as_deref(),
        Some("Agent guide: Everyday workflow")
    );

    update_guide(&mut core, "Renamed workflow", "Edited guide text.");
    f.send("While links refresh").await;
    let sent = f.wait_for_submissions(2).await;
    assert_eq!(sent[1].kind, SubmissionKind::StartTurn);
    assert_eq!(sent[1].text, "While links refresh");
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;

    linked_read.send(()).unwrap();
    f.host
        .send_queued_now(&f.chat.id, &edited.id)
        .await
        .unwrap();
    let sent = f.wait_for_submissions(3).await;
    assert!(sent[2].text.starts_with("linked records: 1\n\n"));
    assert!(sent[2].text.contains("Original guide text."));
    assert!(!sent[2].text.contains("Edited guide text."));
    assert!(sent[2].text.ends_with("\n\nEdited"));
    assert_eq!(sent[2].attachments, [saved_file()]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
}

#[tokio::test(start_paused = true)]
async fn overlapping_linked_edits_dispatch_with_the_latest_context() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    let context_path = path.clone();
    let (reading, mut reads) = tokio::sync::mpsc::unbounded_channel();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |chat_id, _| {
            let chat = Workspace::open(&context_path)
                .and_then(|core| core.chat(chat_id))
                .map_err(|error| error.to_string())?;
            let count = chat.links.len();
            if count != 0 {
                let (resume, permit) = std::sync::mpsc::channel();
                if reading.send((count, resume)).is_err() || permit.recv().is_err() {
                    return Ok(None);
                }
            }
            Ok(Some(format!("linked records: {count}")))
        })),
    )
    .unwrap();

    f.send("first").await;
    f.wait_for_submissions(1).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.host.stop(&f.chat.id).await.unwrap();
    let older = f.queue("Original one").await;
    let newer = f.queue("Original two").await;
    let mut refreshes = std::collections::VecDeque::new();
    for (original, text, edit_id) in [
        (older, "Edited one", "edit-one"),
        (newer, "Edited two", "edit-two"),
    ] {
        assert!(
            f.host
                .confirm_queue_edit(&f.chat.id, &original.id, &format!("{edit_id}-hold"))
                .await
                .unwrap()
        );
        let link = ChatLink {
            kind: ChatLinkKind::Ticket,
            id: f.core().create_ticket(text).unwrap().id,
        };
        f.host
            .send_with_edit(
                &f.chat.id,
                Some(edit_id),
                text,
                SendMode::Queue,
                Vec::new(),
                Some(ChatQueueEdit {
                    replaces: vec![original.id],
                    links: vec![link],
                }),
            )
            .await
            .unwrap();
        refreshes.push_back(reads.recv().await.unwrap());
    }
    let (count, older) = refreshes.pop_front().unwrap();
    assert_eq!(count, 1);
    let (count, newer) = refreshes.pop_front().unwrap();
    assert_eq!(count, 2);
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;

    older.send(()).unwrap();
    newer.send(()).unwrap();
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(
        f.wait_for_submissions(2).await[1].text,
        "linked records: 2\n\nEdited one"
    );
}

#[tokio::test(start_paused = true)]
async fn links_changed_after_the_session_started_reach_the_agent_with_the_next_message() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    let context = Arc::new(std::sync::Mutex::new("links: none".to_owned()));
    let source = context.clone();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |_, _| {
            Ok(Some(source.lock().unwrap().clone()))
        })),
    )
    .unwrap();
    f.send("first").await;
    f.wait_for_submissions(1).await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    *context.lock().unwrap() = "links: T-KQ1".to_owned();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("second").await;
    f.wait_for_submissions(2).await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;
    f.send("third").await;
    f.wait_for_submissions(3).await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-3"),
        TurnOutcome::Completed,
    ))
    .await;

    let texts = |f: &Fixture| f.submits().into_iter().map(|s| s.text).collect::<Vec<_>>();
    assert_eq!(
        texts(&f),
        ["links: none\n\nfirst", "links: T-KQ1\n\nsecond", "third"]
    );
    let kept: Vec<_> = f
        .items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == CONTEXT_RECORD_NAME => Some(tool.input),
            _ => None,
        })
        .collect();
    assert_eq!(kept, ["links: none", "links: T-KQ1"]);

    // A resumed native session already has what it was given ...
    f.host.stop_all(ticketd_chat_host::StopReason::Quit).await;
    f.send("fourth").await;
    f.wait_for_submissions(4).await;
    assert_eq!(texts(&f)[3], "fourth");
    f.emit(turn_ended(
        NativeTurnId::new("turn-4"),
        TurnOutcome::Completed,
    ))
    .await;
    // ... and is told when the links changed while no session was live.
    f.host.stop_all(ticketd_chat_host::StopReason::Quit).await;
    *context.lock().unwrap() = "links: T-KQ2".to_owned();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("fifth").await;
    f.wait_for_submissions(5).await;
    assert_eq!(texts(&f)[4], "links: T-KQ2\n\nfifth");
}

#[tokio::test(start_paused = true)]
async fn a_failed_explicit_link_refresh_waits_for_retry_before_the_next_turn() {
    let unavailable = Arc::new(AtomicBool::new(false));
    let source = unavailable.clone();
    let f = fixture_with_link_context(FakeAdapter::codex(), move || {
        if source.load(Ordering::SeqCst) {
            Err("context source unavailable".to_owned())
        } else {
            Ok(())
        }
    });
    f.send("first").await;
    f.wait_for_submissions(1).await;
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: f.core().create_ticket("New external link").unwrap().id,
    };
    f.core().add_chat_links(&f.chat.id, &[link]).unwrap();

    unavailable.store(true, Ordering::SeqCst);
    f.host.links_changed(&f.chat.id).await.unwrap();
    wait_for_context_read_failure(&f).await;
    f.send("Steer during backoff").await;
    let submissions = f.wait_for_submissions(2).await;
    assert!(matches!(submissions[1].kind, SubmissionKind::Steer { .. }));
    assert_eq!(submissions[1].text, "Steer during backoff");
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    f.send("After explicit link change").await;
    assert_eq!(
        f.submits().len(),
        2,
        "the new turn waits for the edited links"
    );
    unavailable.store(false, Ordering::SeqCst);
    let submissions = f.wait_for_submissions(3).await;
    assert_eq!(
        submissions[2].text,
        "linked records: 1\n\nAfter explicit link change"
    );
}

/// L3: what the agent changed in ticketd during a turn is kept with the turn when it
/// ends, as one record the Chat view shows.
#[tokio::test(start_paused = true)]
async fn what_the_agent_changed_in_ticketd_is_kept_with_its_turn() {
    let f = Fixture::new(FakeAdapter::codex());
    let ticket = f.core().create_ticket("Reset email").unwrap();
    f.send("first").await;
    // As the agent does, through the CLI under its agent name.
    f.core()
        .add_activity(&ticket.reference, "Drafted the copy", Some("codex"))
        .unwrap();
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    // A turn that changed nothing gets no record.
    f.send("second").await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;

    let kept: Vec<_> = f
        .items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == AGENT_CHANGES_RECORD_NAME => Some(tool.input),
            _ => None,
        })
        .collect();
    let [changes] = kept.as_slice() else {
        panic!("one record, got {kept:?}");
    };
    let changes: Vec<ticketd_core::ChatAgentChange> = serde_json::from_str(changes).unwrap();
    assert_eq!(
        changes,
        [ticketd_core::ChatAgentChange::Update {
            reference: ticket.reference,
            excerpt: "Drafted the copy".to_owned(),
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn a_lost_turn_keeps_only_the_writes_committed_before_its_end() {
    use ticketd_core::ChatAgentChange;

    let mut f = Fixture::new(FakeAdapter::codex());
    let ticket = f.core().create_ticket("Reset email").unwrap();
    // Pin the two observations to one millisecond without depending on wall time.
    let db = rusqlite::Connection::open(&f.path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER pin_receipt_activity_time AFTER INSERT ON activities BEGIN
             UPDATE activities SET reported_at = '2099-01-01T00:00:00.000Z' WHERE id = NEW.id;
         END;
         CREATE TRIGGER pin_receipt_end_time AFTER UPDATE OF ended_at ON chat_turns
             WHEN OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL BEGIN
             UPDATE chat_turns SET ended_at = '2099-01-01T00:00:00.000Z' WHERE id = NEW.id;
         END;",
    )
    .unwrap();
    drop(db);

    let armed = Arc::new(AtomicBool::new(false));
    let (path, chat_id, reference) = (f.path.clone(), f.chat.id.clone(), ticket.reference.clone());
    let inject_write = armed.clone();
    let warm = warm_opener(&path);
    f.host = ChatHost::new(
        Arc::new(move || {
            let workspace = warm()?;
            if inject_write.load(Ordering::SeqCst)
                && workspace.chat(&chat_id)?.active_turn.is_none()
            {
                // The Turn already ended in the host connection. Write through a
                // second connection before the host can do any more persistence.
                let mut writer = Workspace::open(&path)?;
                writer.add_activity(&reference, "Legacy after the end", Some("codex"))?;
                writer.act_for_chat(&chat_id)?;
                writer.add_activity(&reference, "Tagged after the end", Some("codex"))?;
                inject_write.store(false, Ordering::SeqCst);
            }
            Ok(workspace)
        }),
        vec![Arc::new(f.fake.clone())],
    )
    .unwrap();
    f.send("Update the ticket").await;
    let mut writer = f.core();
    writer
        .add_activity(&ticket.reference, "Legacy before the end", Some("codex"))
        .unwrap();
    writer.act_for_chat(&f.chat.id).unwrap();
    writer
        .add_activity(&ticket.reference, "Tagged before the end", Some("codex"))
        .unwrap();
    drop(writer);

    armed.store(true, Ordering::SeqCst);
    f.fake.lose_process().await;
    settle(&f.host).await;

    assert!(!armed.load(Ordering::SeqCst));
    let turn = &f.turns()[0];
    assert_eq!(turn.state, ChatTurnState::Unknown);
    assert_eq!(turn.ended_at.as_deref(), Some("2099-01-01T00:00:00.000Z"));
    let input = f
        .core()
        .chat_latest_tool_input(&f.chat.id, AGENT_CHANGES_RECORD_NAME)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<ChatAgentChange>>(&input).unwrap(),
        [
            ChatAgentChange::Update {
                reference: ticket.reference.clone(),
                excerpt: "Legacy before the end".into(),
            },
            ChatAgentChange::Update {
                reference: ticket.reference,
                excerpt: "Tagged before the end".into(),
            },
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn storage_recovery_after_chat_off_and_on_keeps_the_lost_turns_receipt() {
    use ticketd_core::ChatAgentChange;

    let f = Fixture::new(FakeAdapter::codex());
    let ticket = f.core().create_ticket("Reset email").unwrap();
    let peer = new_chat(&mut f.core(), "codex", f._dir.path());
    let peer_message = f
        .host
        .send(&peer.id, None, "Peer input", SendMode::Queue)
        .await
        .unwrap();
    f.send("Update the ticket").await;
    f.queue("Queued before loss").await;
    let turn_id = f.turns()[0].id.clone();

    let mut writer = f.core();
    writer.act_for_chat(&f.chat.id).unwrap();
    writer
        .add_activity(&ticket.reference, "Before the loss", Some("codex"))
        .unwrap();

    // Fail the actual settlement transaction after it can see the receipt boundary.
    // The rest of the Workspace remains readable and other writes can still commit.
    let db = rusqlite::Connection::open(&f.path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_turn_settlement BEFORE UPDATE OF ended_at ON chat_turns
         WHEN OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL BEGIN
             SELECT RAISE(ABORT, 'temporary failure settling turn');
         END;",
    )
    .unwrap();
    f.fake.lose_process().await;
    settle(&f.host).await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::StorageFailed { .. })
    ));
    assert!(matches!(
        f.host
            .send(&f.chat.id, None, "Refused during failure", SendMode::Queue)
            .await,
        Err(HostError::StorageFailed(_))
    ));
    assert!(
        f.core()
            .chat_latest_tool_input(&f.chat.id, AGENT_CHANGES_RECORD_NAME)
            .unwrap()
            .is_none()
    );

    assert_eq!(f.host.turn_off().await, Vec::new());
    f.host.turn_on();
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);
    let problem_after_enabling = f.live().await.problem;

    writer
        .add_activity(&ticket.reference, "After the loss", Some("codex"))
        .unwrap();
    db.execute_batch("DROP TRIGGER reject_turn_settlement")
        .unwrap();
    f.queue("Queued after recovery").await;
    f.queue("Queued after another send").await;

    let receipts: Vec<_> = f
        .items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == AGENT_CHANGES_RECORD_NAME => Some(tool),
            _ => None,
        })
        .collect();
    let [receipt] = receipts.as_slice() else {
        panic!("expected one Turn receipt, got {receipts:?}");
    };
    assert_eq!(receipt.turn_id.as_deref(), Some(turn_id.as_str()));
    assert!(matches!(
        problem_after_enabling,
        Some(ChatProblem::StorageFailed { .. })
    ));
    assert_eq!(
        serde_json::from_str::<Vec<ChatAgentChange>>(&receipt.input).unwrap(),
        [ChatAgentChange::Update {
            reference: ticket.reference,
            excerpt: "Before the loss".into(),
        },]
    );
    assert_eq!(f.turns()[0].state, ChatTurnState::Unknown);
    assert_eq!(
        f.first_ending(),
        Some(TurnEnding::ContactLost(Some(
            "the harness process ended: fake process lost".into()
        )))
    );
    assert_eq!(f.live().await.problem, None);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert_eq!(
        f.queued(),
        [
            "Queued before loss",
            "Queued after recovery",
            "Queued after another send"
        ]
    );
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.core().chat_queue(&peer.id).unwrap(), [peer_message]);
    assert!(!f.core().chat(&peer.id).unwrap().queue_paused);

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    assert_eq!(f.submits()[1].text, "Queued before loss");
}

fn reject_turn_ending(path: &std::path::Path) -> rusqlite::Connection {
    let journal =
        rusqlite::Connection::open(path.with_extension("sqlite3.chat-journal.sqlite3")).unwrap();
    journal
        .execute_batch(
            "CREATE TRIGGER reject_observed_end BEFORE INSERT ON chat_pending_observations
         WHEN json_type(CAST(NEW.payload AS TEXT), '$.turn_end') = 'object' BEGIN
             SELECT RAISE(ABORT, 'temporary journal failure');
         END;",
        )
        .unwrap();
    journal
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn storage_recovery_retries_a_turn_ending_the_local_journal_rejected() {
    use ticketd_core::ChatAgentChange;

    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    let ticket = f.core().create_ticket("Reset email").unwrap();
    f.send("Update the ticket").await;
    f.queue("keep queued").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
            && !f.host.live()[&f.chat.id].saving
    })
    .await;
    let mut writer = f.core();
    writer.act_for_chat(&f.chat.id).unwrap();
    writer
        .add_activity(&ticket.reference, "Before the ending", Some("codex"))
        .unwrap();

    let journal = reject_turn_ending(&f.path);
    f.emit(text_delta("Final response")).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    eventually(|| {
        let live = &f.host.live()[&f.chat.id];
        matches!(live.problem, Some(ChatProblem::StorageFailed { .. })) && !live.running
    })
    .await;
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);

    writer
        .add_activity(&ticket.reference, "After the ending", Some("codex"))
        .unwrap();
    journal
        .execute_batch("DROP TRIGGER reject_observed_end")
        .unwrap();
    f.host.recover_storage(&f.chat.id).await.unwrap();

    assert_eq!(f.first_ending(), Some(TurnEnding::Completed));
    assert!(f.items().iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.text == "Final response" && message.complete
    )));
    let receipt = f
        .core()
        .chat_latest_tool_input(&f.chat.id, AGENT_CHANGES_RECORD_NAME)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<ChatAgentChange>>(&receipt).unwrap(),
        [ChatAgentChange::Update {
            reference: ticket.reference,
            excerpt: "Before the ending".to_owned(),
        }]
    );
    assert_eq!(f.queued(), ["keep queued"]);
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_automation_chat_can_retry_its_observed_ending_after_the_agent_stops() {
    use ticketd_core::{AutomationRunStatus, ChatAgentChange};

    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    let (chat_id, unattended) = f.automation_chat();
    let run_id = unattended.run_id.clone();
    let run = tokio::spawn({
        let host = f.host.clone();
        let chat_id = chat_id.clone();
        async move {
            host.run_unattended(
                &chat_id,
                "Update linked records",
                unattended,
                Duration::from_secs(60),
            )
            .await
        }
    });
    f.wait_for_submissions(1).await;
    eventually(|| {
        f.core().chat(&chat_id).unwrap().active_turn.is_some()
            && f.host.live().get(&chat_id).is_some_and(|live| !live.saving)
    })
    .await;
    let mut writer = f.core();
    let ticket = writer.create_ticket("Reset email").unwrap();
    writer.act_for_chat(&chat_id).unwrap();
    writer
        .add_activity(&ticket.reference, "Before the ending", Some("codex"))
        .unwrap();
    let journal = reject_turn_ending(&f.path);
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let result = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .unwrap()
        .unwrap();
    let Err(HostError::StorageFailed(detail)) = result else {
        panic!("expected the run to report the storage failure, got {result:?}");
    };
    // The runner ends the failed run before the person retries its Chat storage.
    assert!(writer.fail_automation_run(&run_id, &detail).unwrap());
    assert!(
        f.fake
            .written()
            .iter()
            .any(|entry| matches!(entry, Written::Close(_)))
    );
    writer
        .add_activity(&ticket.reference, "After the ending", Some("codex"))
        .unwrap();
    journal
        .execute_batch("DROP TRIGGER reject_observed_end")
        .unwrap();

    f.host.recover_storage(&chat_id).await.unwrap();

    let items = writer.chat_snapshot(&chat_id, 500).unwrap().items;
    assert!(items.iter().any(|item| matches!(
        item, ChatItem::Turn(turn) if TurnEnding::of(turn) == Some(TurnEnding::Completed)
    )));
    let receipt = writer
        .chat_latest_tool_input(&chat_id, AGENT_CHANGES_RECORD_NAME)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<ChatAgentChange>>(&receipt).unwrap(),
        [ChatAgentChange::Update {
            reference: ticket.reference,
            excerpt: "Before the ending".to_owned(),
        }]
    );
    assert_eq!(
        writer.automation_run(&run_id).unwrap().status,
        AutomationRunStatus::NeedsAttention
    );
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn storage_recovery_keeps_the_observed_turn_ending_and_its_receipt() {
    use ticketd_core::{ChatAgentChange, Status, TicketPatch};

    let failure = Problem {
        kind: ProblemKind::QuotaExhausted,
        message: "Usage limit reached".into(),
        detail: None,
        resets_at: Some(1_800_000_000),
    };
    for (outcome, state, ending) in [
        (
            TurnOutcome::Completed,
            ChatTurnState::Completed,
            TurnEnding::Completed,
        ),
        (
            TurnOutcome::Failed(failure.clone()),
            ChatTurnState::Failed,
            TurnEnding::failed(&failure),
        ),
    ] {
        let f = Fixture::new(FakeAdapter::codex());
        let ticket = f.core().create_ticket("Reset email").unwrap();
        f.send("Update the ticket").await;
        f.emit(text_delta("Final response")).await;
        let turn_id = f.turns()[0].id.clone();

        let mut writer = f.core();
        writer.act_for_chat(&f.chat.id).unwrap();
        writer
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(Status::InProgress),
                    ..Default::default()
                },
            )
            .unwrap();
        writer
            .add_activity(&ticket.reference, "Before the end", Some("codex"))
            .unwrap();

        let db = rusqlite::Connection::open(&f.path).unwrap();
        db.execute_batch(
            "CREATE TRIGGER reject_observed_end BEFORE UPDATE OF ended_at ON chat_turns
             WHEN OLD.ended_at IS NULL AND NEW.ending IN ('completed', 'failed') BEGIN
                 SELECT RAISE(ABORT, 'temporary failure recording observed end');
             END;",
        )
        .unwrap();
        f.emit(turn_ended(turn_1(), outcome)).await;
        assert!(matches!(
            f.live().await.problem,
            Some(ChatProblem::StorageFailed { .. })
        ));
        assert_eq!(f.turns()[0].state, ChatTurnState::Active);
        assert!(matches!(
            f.host
                .send(&f.chat.id, None, "Refused during failure", SendMode::Queue)
                .await,
            Err(HostError::StorageFailed(_))
        ));
        assert_eq!(f.host.turn_off().await, Vec::new());
        f.host.turn_on();
        assert_eq!(f.turns()[0].state, ChatTurnState::Active);
        assert!(
            f.core()
                .chat_latest_tool_input(&f.chat.id, AGENT_CHANGES_RECORD_NAME)
                .unwrap()
                .is_none()
        );

        writer
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(Status::Done),
                    ..Default::default()
                },
            )
            .unwrap();
        writer
            .add_activity(&ticket.reference, "After the end", Some("codex"))
            .unwrap();
        db.execute_batch("DROP TRIGGER reject_observed_end")
            .unwrap();
        f.queue("Queued after recovery").await;
        f.queue("Queued after another send").await;

        assert_eq!(f.turns()[0].state, state);
        assert_eq!(f.first_ending(), Some(ending));
        assert_eq!(
            f.core().chat(&f.chat.id).unwrap().queue_paused,
            state == ChatTurnState::Failed
        );
        assert_eq!(f.live().await.problem, None);
        assert!(f.items().iter().any(|item| matches!(
            item,
            ChatItem::Message(message) if message.turn_id.as_deref() == Some(&turn_id)
                && message.text == "Final response" && message.complete
        )));
        let receipts: Vec<_> = f
            .items()
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Tool(tool) if tool.name == AGENT_CHANGES_RECORD_NAME => Some(tool),
                _ => None,
            })
            .collect();
        let [receipt] = receipts.as_slice() else {
            panic!("expected one Turn receipt, got {receipts:?}");
        };
        assert_eq!(receipt.turn_id.as_deref(), Some(turn_id.as_str()));
        assert_eq!(
            serde_json::from_str::<Vec<ChatAgentChange>>(&receipt.input).unwrap(),
            [
                ChatAgentChange::Status {
                    reference: ticket.reference.clone(),
                    title: ticket.title,
                    from: "Todo".into(),
                    to: "In progress".into(),
                    from_project_status: None,
                    to_project_status: None,
                },
                ChatAgentChange::Update {
                    reference: ticket.reference,
                    excerpt: "Before the end".into(),
                },
            ]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_chat_write_before_the_first_turn_event_is_kept_in_its_transcript() {
    let f = Fixture::new(FakeAdapter::claude());
    let ticket = f.core().create_ticket("Reset email").unwrap();
    f.send("Update the ticket").await;
    assert!(f.turns().is_empty());
    let submission = f.submits()[0].submission.clone();

    let mut cli = f.core();
    cli.act_for_chat(&f.chat.id).unwrap();
    cli.change_ticket(
        &ticket.reference,
        ticketd_core::TicketPatch {
            status: Some(ticketd_core::Status::InProgress),
            ..Default::default()
        },
    )
    .unwrap();

    f.emit(EventKind::TurnEnded {
        turn: turn_1(),
        outcome: TurnOutcome::Completed,
        submissions: vec![submission],
    })
    .await;

    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Completed)
    })
    .await;
    let turn = &f.turns()[0];
    // The first event identifies both boundaries, each with its own SQLite read.
    assert!(turn.ended_at.as_deref().unwrap() >= turn.started_at.as_str());
    cli.add_activity(&ticket.reference, "After the Turn", Some("claude-code"))
        .unwrap();

    let changes = f.items().into_iter().find_map(|item| match item {
        ChatItem::Tool(tool)
            if tool.name == AGENT_CHANGES_RECORD_NAME
                && tool.turn_id.as_deref() == Some(turn.id.as_str()) =>
        {
            Some(serde_json::from_str::<Vec<ticketd_core::ChatAgentChange>>(&tool.input).unwrap())
        }
        _ => None,
    });
    let expected = [ticketd_core::ChatAgentChange::Status {
        reference: ticket.reference,
        title: ticket.title,
        from: "Todo".to_owned(),
        to: "In progress".to_owned(),
        from_project_status: None,
        to_project_status: None,
    }];
    assert_eq!(changes.as_deref(), Some(expected.as_slice()));
    assert_eq!(
        f.core()
            .chat_turn_agent_changes(&f.chat.id, &turn.id)
            .unwrap(),
        expected
    );
}

/// N1: input sent from the queue enters the conversation when it is sent, which is
/// where a live view shows it; read again later it sits before its own reply, not
/// where it was typed.
#[tokio::test(start_paused = true)]
async fn queued_input_is_kept_in_history_where_it_was_sent() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.queue("queued").await;
    f.emit(EventKind::MessageCompleted {
        turn: turn_1(),
        item: NativeItemId::new("m1"),
        text: "one".to_owned(),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.submits().len(), 2, "the queued input was sent");

    let texts: Vec<String> = f
        .items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) => Some(message.text),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["first", "one", "queued"]);
}

/// U21: a harness process alone is not a session that is working yet.
#[tokio::test(start_paused = true)]
async fn work_is_its_session_opening_until_the_sessions_first_turn_starts() {
    let f = Fixture::new(FakeAdapter::codex());
    let reply = f.fake.hold_next_submit();
    f.send("first").await;

    let live = f.live().await;
    assert!(live.running);
    assert_eq!(live.opening, Some(ChatSessionOrigin::New));

    reply.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;
    assert_eq!(f.live().await.opening, None);

    // The next turn of the same session is not its session opening.
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let _reply = f.fake.hold_next_submit();
    f.send("second").await;
    assert_eq!(f.live().await.activity, Activity::Working);
    assert_eq!(f.live().await.opening, None);
}

/// Send now on a queued card: during a turn it steers that input alone; the rest of
/// the queue keeps waiting for the turn to end.
#[tokio::test(start_paused = true)]
async fn send_now_steers_one_queued_input_and_leaves_the_rest_queued() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.queue("later").await;
    let now = f.send_file("this one now", SendMode::Queue).await;

    f.host.send_queued_now(&f.chat.id, &now.id).await.unwrap();
    settle(&f.host).await;

    assert_eq!(
        f.submits()[1].kind,
        SubmissionKind::Steer {
            expected_turn: turn_1()
        }
    );
    assert_eq!(f.submits()[1].text, "this one now");
    assert_eq!(f.submits()[1].attachments, [saved_file()]);
    assert_eq!(f.queued(), ["later"]);
}

#[tokio::test(start_paused = true)]
async fn send_now_waits_to_start_an_image_turn_after_a_text_only_steer_turn() {
    let fake = FakeAdapter::codex();
    fake.set_steer_image_input(false);
    send_now_waits_to_start_an_image_turn_when_steering_is_incompatible(fake, true).await;
}

#[tokio::test(start_paused = true)]
async fn send_now_waits_to_start_an_image_turn_after_a_turn_without_steering() {
    send_now_waits_to_start_an_image_turn_when_steering_is_incompatible(
        FakeAdapter::without_steering(),
        false,
    )
    .await;
}

async fn send_now_waits_to_start_an_image_turn_when_steering_is_incompatible(
    fake: FakeAdapter,
    can_steer_text: bool,
) {
    let f = Fixture::new(fake);
    f.host.stop(&f.chat.id).await.unwrap();
    f.queue("wait in the paused queue").await;
    let image = ChatAttachmentContent::from_image_data_url(
        "Screenshot.png",
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    )
    .unwrap();
    let now = f
        .host
        .send_with_attachments(
            &f.chat.id,
            None,
            "Look at this",
            SendMode::Queue,
            vec![image.clone()],
        )
        .await
        .unwrap();
    let first = f.fake.hold_next_submit();
    f.send("Start this turn").await;
    // The first submission has been written, but the actor has no active turn yet.
    f.host.send_queued_now(&f.chat.id, &now.id).await.unwrap();
    first.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;

    assert_eq!(f.submits().len(), 1);
    assert!(f.message(&now.id).attempts.is_empty());
    assert!(f.live().await.sending.contains(&now.id));

    if can_steer_text {
        f.send("Text can steer").await;
        assert!(matches!(f.submits()[1].kind, SubmissionKind::Steer { .. }));
    }
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let submits = f.submits();
    let expected_submissions = if can_steer_text { 3 } else { 2 };
    assert_eq!(submits.len(), expected_submissions);
    let image_turn = submits.last().unwrap();
    assert_eq!(image_turn.kind, SubmissionKind::StartTurn);
    assert_eq!(image_turn.attachments, [image]);
    assert_eq!(f.message(&now.id).attempts.len(), 1);
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;
    assert_eq!(f.submits().len(), expected_submissions);
    assert_eq!(f.queued(), ["wait in the paused queue"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
}

/// Send now on a paused queue starts a turn with that input only; the queue stays
/// paused until the person resumes it.
#[tokio::test(start_paused = true)]
async fn send_now_on_a_paused_queue_sends_only_that_input() {
    let f = Fixture::new(FakeAdapter::codex());
    f.host.stop(&f.chat.id).await.unwrap();
    f.queue("older").await;
    let now = f.send_file("this one now", SendMode::Queue).await;
    assert_eq!(
        f.host
            .prepare_queue_edit(&f.chat.id, &now.id)
            .await
            .unwrap(),
        ("this one now".to_owned(), vec![saved_file()])
    );

    f.host.send_queued_now(&f.chat.id, &now.id).await.unwrap();
    settle(&f.host).await;
    assert!(
        !f.host
            .confirm_queue_edit(&f.chat.id, &now.id, "late-edit")
            .await
            .unwrap()
    );

    let texts = |f: &Fixture| f.submits().into_iter().map(|s| s.text).collect::<Vec<_>>();
    assert_eq!(texts(&f), ["this one now"]);
    assert_eq!(f.submits()[0].attachments, [saved_file()]);
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(texts(&f), ["this one now"], "the paused queue stays paused");
    assert_eq!(f.queued(), ["older"]);
}

#[tokio::test(start_paused = true)]
async fn an_auto_send_replay_keeps_prepared_and_confirmed_queue_edits_held() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let chat_id = &f.chat.id;
    let saved = f
        .host
        .send(chat_id, Some("original"), "Held input", SendMode::Queue)
        .await
        .unwrap();
    f.host.prepare_queue_edit(chat_id, &saved.id).await.unwrap();

    for confirmed in [false, true] {
        if confirmed {
            assert!(
                f.host
                    .confirm_queue_edit(chat_id, &saved.id, "edit")
                    .await
                    .unwrap()
            );
        }
        let replay = f
            .host
            .send(chat_id, Some("original"), "Held input", SendMode::Auto)
            .await
            .unwrap();
        settle(&f.host).await;

        assert_eq!(replay.id, saved.id);
        assert_eq!(replay.editing, confirmed);
        assert_eq!(f.submits().len(), 1);
        assert!(!f.core().chat(chat_id).unwrap().queue_paused);
    }
}

#[tokio::test(start_paused = true)]
async fn a_dropped_native_prepare_reply_leaves_the_queue_eligible_for_dispatch() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let saved = f.queue("Queued next").await;
    let mut prepare = Box::pin(f.host.prepare_queue_edit(&f.chat.id, &saved.id));
    // Enqueue the command on the active supervisor before dropping its reply.
    poll_fn(|context| {
        assert!(prepare.as_mut().poll(context).is_pending());
        Poll::Ready(())
    })
    .await;
    drop(prepare);

    assert!(f.live().await.prepared_queue_edits.is_empty());
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let sent = f.submits();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].text, "Queued next");
}

#[tokio::test(start_paused = true)]
async fn an_unadopted_queue_edit_keeps_original_snapshots_through_host_restart() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let queued = f.send_file("Recover this draft", SendMode::Queue).await;

    // The prepared response never reaches a composer that can adopt it.
    let ignored = f
        .host
        .prepare_queue_edit(&f.chat.id, &queued.id)
        .await
        .unwrap();
    drop(ignored);
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(
        f.submits().len(),
        1,
        "the prepared edit must not flow into dispatch"
    );
    assert_eq!(f.queued(), ["Recover this draft"]);
    f.host.quit().await;

    let after_restart = start_host(&f.path, &f.storage_up, &f.fake);
    let snapshot = after_restart
        .prepare_queue_edit(&f.chat.id, &queued.id)
        .await
        .unwrap();
    assert_eq!(snapshot.0, "Recover this draft");
    assert_eq!(snapshot.1[0].bytes(), b"snapshot");
    assert_eq!(f.queued(), ["Recover this draft"]);

    assert!(
        after_restart
            .confirm_queue_edit(&f.chat.id, &queued.id, "renderer-adopted")
            .await
            .unwrap()
    );
    assert!(
        after_restart
            .confirm_queue_edit(&f.chat.id, &queued.id, "renderer-adopted")
            .await
            .unwrap()
    );
    assert_eq!(f.queued(), ["Recover this draft"]);
    after_restart.quit().await;
    let reopened = start_host(&f.path, &f.storage_up, &f.fake);
    assert!(
        reopened
            .send_queued_now(&f.chat.id, &queued.id)
            .await
            .is_err()
    );
    once_saved(async || reopened.resume_queue(&f.chat.id).await).await;
    settle(&reopened).await;
    assert_eq!(
        f.submits().len(),
        1,
        "neither queue action sent the held original"
    );
    assert_eq!(
        reopened
            .prepare_queue_edit(&f.chat.id, &queued.id)
            .await
            .unwrap(),
        ("Recover this draft".to_owned(), vec![saved_file()])
    );
    let saved = reopened
        .send_replacing(
            &f.chat.id,
            Some("save-edit"),
            "Edited",
            SendMode::Queue,
            vec![saved_file()],
            vec![queued.id.clone()],
        )
        .await
        .unwrap();
    let duplicate = reopened
        .send_replacing(
            &f.chat.id,
            Some("save-edit"),
            "Edited",
            SendMode::Queue,
            vec![saved_file()],
            vec![queued.id.clone()],
        )
        .await
        .unwrap();
    assert_eq!(duplicate.id, saved.id);
    assert_eq!(f.queued(), ["Edited"]);

    f.core().withdraw_chat_input(&f.chat.id, &saved.id).unwrap();
    let retired = reopened
        .send_replacing(
            &f.chat.id,
            Some("save-edit"),
            "Edited",
            SendMode::Auto,
            vec![saved_file()],
            vec![queued.id],
        )
        .await
        .unwrap();
    settle(&reopened).await;
    assert_eq!(retired.id, saved.id);
    assert!(retired.message.is_none());
    assert!(f.queued().is_empty());
    assert_eq!(f.submits().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unadopted_queue_edit_reports_its_hold_and_resume_sends_the_original() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let queued = f.send_file("Unadopted edit", SendMode::Queue).await;
    f.queue("Next").await;

    // The request reached the host, but its reply never reached a composer.
    drop(
        f.host
            .prepare_queue_edit(&f.chat.id, &queued.id)
            .await
            .unwrap(),
    );
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.submits().len(), 1);
    assert!(f.live().await.prepared_queue_edits.contains(&queued.id));

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    assert!(f.live().await.prepared_queue_edits.is_empty());
    let submissions = f.submits();
    assert_eq!(submissions.len(), 2);
    assert_eq!(submissions[1].text, "Unadopted edit");
    assert_eq!(submissions[1].attachments, [saved_file()]);
    assert_eq!(f.queued(), ["Next"]);
}

#[tokio::test(start_paused = true)]
async fn removing_an_abandoned_edit_releases_the_following_queue_entry() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let abandoned = f.send_file("Abandoned edit", SendMode::Queue).await;
    f.queue("Next").await;
    f.host
        .prepare_queue_edit(&f.chat.id, &abandoned.id)
        .await
        .unwrap();
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.submits().len(), 1);

    f.core()
        .withdraw_chat_input(&f.chat.id, &abandoned.id)
        .unwrap();
    f.host.notify_changed(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    assert_eq!(
        f.submits()
            .into_iter()
            .map(|submission| submission.text)
            .collect::<Vec<_>>(),
        ["first", "Next"]
    );
}

/// Without steering, a turn in progress cannot take it now: it stays in the queue.
#[tokio::test(start_paused = true)]
async fn send_now_is_refused_during_a_turn_that_cannot_be_steered() {
    let f = Fixture::new(FakeAdapter::without_steering());
    f.send("first").await;
    let later = f.queue("later").await;

    let refused = f.host.send_queued_now(&f.chat.id, &later.id).await;

    assert!(matches!(refused, Err(HostError::Working)));
    assert_eq!(f.queued(), ["later"]);
}

/// The tool records of the history whose name is `name`, as their stored JSON.
fn records(f: &Fixture, name: &str) -> Vec<(String, ChatToolState, serde_json::Value)> {
    f.items()
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) if tool.name == name => Some((
                tool.id,
                tool.state,
                serde_json::from_str(&tool.input).unwrap(),
            )),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn reasoning_plan_and_files_are_kept_with_their_turn_each_replacing_the_last() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("Add a limiter").await;
    let reasoning = |running, text: Option<&str>| EventKind::ReasoningUpdated {
        turn: turn_1(),
        item: NativeItemId::new("rs-1"),
        running,
        started_at: Some(1_000),
        ended_at: (!running).then_some(13_000),
        text: text.map(str::to_owned),
        heading: None,
    };
    let plan = |done| EventKind::PlanUpdated {
        turn: turn_1(),
        plan: Plan {
            steps: vec![PlanStep {
                text: "Add the limiter".to_owned(),
                status: if done {
                    PlanStepStatus::Completed
                } else {
                    PlanStepStatus::InProgress
                },
                active_label: None,
            }],
            explanation: None,
        },
    };
    let files = |confirmed| EventKind::FilesChanged {
        turn: turn_1(),
        files: vec![FileChange {
            path: "/work/app/src/limiter.ts".to_owned(),
            kind: FileChangeKind::Added,
            added_lines: Some(48),
            removed_lines: Some(0),
            confirmed,
        }],
    };

    for event in [
        reasoning(true, None),
        reasoning(false, Some("The handler has no limit.")),
        plan(false),
        plan(true),
        files(false),
        files(true),
    ] {
        f.emit(event).await;
    }

    let [(_, state, kept)] = records(&f, REASONING_RECORD_NAME).try_into().unwrap();
    assert_eq!(state, ChatToolState::Completed);
    assert_eq!(kept["text"], "The handler has no limit.");
    assert_eq!(kept["ended_at"], 13_000);
    let [(_, _, kept)] = records(&f, PLAN_RECORD_NAME).try_into().unwrap();
    assert_eq!(kept["steps"][0]["status"], "completed");
    let [(_, _, kept)] = records(&f, FILES_RECORD_NAME).try_into().unwrap();
    assert_eq!(kept["files"][0]["kind"], "added");
    assert_eq!(kept["files"][0]["confirmed"], true);
}

pub(crate) fn settings(permission: &str) -> HarnessSettings {
    let option = |id: &str, kind| SettingOption {
        resolved: None,
        id: id.to_owned(),
        label: id.to_owned(),
        description: None,
        is_default: false,
        permission: kind,
        allowed: true,
    };
    HarnessSettings {
        model: Some(Setting {
            current: Some("gpt-a".to_owned()),
            options: vec![option("gpt-a", None), option("gpt-b", None)],
            unchangeable: None,
            applies_from: AppliesFrom::NextTurn,
            answered_by: None,
        }),
        effort: Some(Setting {
            current: Some("low".to_owned()),
            options: vec![option("low", None), option("high", None)],
            unchangeable: None,
            applies_from: AppliesFrom::NextTurn,
            answered_by: None,
        }),
        permission: Some(Setting {
            current: Some(permission.to_owned()),
            options: vec![
                option("ask", Some(PermissionKind::Ask)),
                option("full", Some(PermissionKind::FullAccess)),
            ],
            unchangeable: None,
            applies_from: AppliesFrom::NextTurn,
            answered_by: None,
        }),
    }
}

fn setting_changes(f: &Fixture) -> Vec<SettingChange> {
    f.fake
        .written()
        .into_iter()
        .filter_map(|written| match written {
            Written::Setting(change) => Some(change),
            _ => None,
        })
        .collect()
}

/// A held permission change makes steering unavailable, but a steer already running
/// keeps what it does, so the Transcript still says it switches tools.
#[tokio::test(start_paused = true)]
async fn a_held_permission_change_keeps_what_a_running_steer_does() {
    let f = Fixture::new(FakeAdapter::new(
        &ticketd_core::harnesses::CODEX,
        Capabilities {
            steering: Capability::Supported {
                behavior: SteeringBehavior {
                    interrupts_tools: true,
                },
                evidence: "fake".to_owned(),
            },
        },
    ));
    f.send("Start under the current permissions").await;
    assert!(f.live().await.steering_interrupts_tools);
    f.emit(EventKind::SettingsState(settings("ask"))).await;
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "full")
        .await
        .unwrap();

    let live = f.live().await;
    assert_eq!(live.steering, None);
    assert!(live.steering_interrupts_tools);
}

#[tokio::test(start_paused = true)]
async fn a_message_sent_after_picking_full_access_starts_a_new_turn_with_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("Start under the current permissions").await;
    f.emit(EventKind::SettingsState(settings("ask"))).await;
    let held = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "full")
        .await
        .unwrap();
    assert_eq!(held, SettingChangeState::Held);
    assert_eq!(f.live().await.steering, None);

    let follow_up = f.send("Continue with Full access").await;
    assert_eq!(
        f.submits().len(),
        1,
        "the follow-up must wait for a new turn"
    );
    assert_eq!(f.queued(), ["Continue with Full access"]);
    assert!(matches!(
        f.host.send_queued_now(&f.chat.id, &follow_up.id).await,
        Err(HostError::Working)
    ));

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let written = f.fake.written();
    let [Written::Setting(change), Written::Submit(submitted)] = &written[1..] else {
        panic!("the permission change must precede the follow-up: {written:?}");
    };
    assert_eq!(change.setting, SettingKey::Permission);
    assert_eq!(change.value, "full");
    assert_eq!(submitted.kind, SubmissionKind::StartTurn);
    assert_eq!(submitted.text, "Continue with Full access");
}

#[tokio::test(start_paused = true)]
async fn a_setting_changed_during_a_turn_is_held_until_it_ends() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("Start").await;
    f.emit(EventKind::SettingsState(settings("ask"))).await;
    f.emit(EventKind::ContextUsage(ContextUsage {
        used: 124_000,
        window: 200_000,
        categories: Vec::new(),
        compacts_at: None,
    }))
    .await;
    assert_eq!(f.live().await.context.unwrap().usage.used, 124_000);
    let queued = f.send_file("Read this", SendMode::Queue).await;

    let full = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "full")
        .await
        .unwrap();
    let unknown = f
        .host
        .change_setting(&f.chat.id, SettingKey::Model, "gpt-z")
        .await
        .unwrap();
    let held = f
        .host
        .change_setting(&f.chat.id, SettingKey::Model, "gpt-b")
        .await
        .unwrap();
    settle(&f.host).await;

    // Full access is held like any other choice.
    assert_eq!(full, SettingChangeState::Held);
    assert!(matches!(
        unknown,
        SettingChangeState::Done(SettingOutcome::Refused { .. })
    ));
    assert_eq!(held, SettingChangeState::Held);
    // Nothing reaches the harness while the turn runs.
    assert!(setting_changes(&f).is_empty());

    f.fake.script_submit(SubmitReply::Reject(
        "the selected settings cannot read the file".into(),
    ));
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let written = f.fake.written();
    let Some(
        [
            Written::Setting(_),
            Written::Setting(_),
            Written::Submit(submitted),
        ],
    ) = written.get(1..)
    else {
        panic!("both setting changes should precede the queued message: {written:?}");
    };
    assert_eq!(submitted.text, "Read this");
    assert_eq!(submitted.attachments, [saved_file()]);
    assert_eq!(f.queued(), ["Read this"]);
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::DispatchRefused { .. })
    ));
    assert_eq!(
        f.host
            .prepare_queue_edit(&f.chat.id, &queued.id)
            .await
            .unwrap(),
        ("Read this".to_owned(), vec![saved_file()])
    );
    // An interrupted edit can abandon the response. Its saved entry and
    // original bytes are still available to the next composer.
    assert_eq!(f.queued(), ["Read this"]);
    assert_eq!(
        f.host
            .prepare_queue_edit(&f.chat.id, &queued.id)
            .await
            .unwrap(),
        ("Read this".to_owned(), vec![saved_file()])
    );
    assert!(
        f.host
            .confirm_queue_edit(&f.chat.id, &queued.id, "accepted-edit")
            .await
            .unwrap()
    );
    assert_eq!(f.queued(), ["Read this"]);
    assert!(
        f.host
            .confirm_queue_edit(&f.chat.id, &queued.id, "accepted-edit")
            .await
            .unwrap()
    );
    assert!(
        f.host
            .confirm_queue_edit(&f.chat.id, &queued.id, "other-edit")
            .await
            .unwrap()
    );

    let mut sent: Vec<String> = setting_changes(&f)
        .into_iter()
        .map(|change| change.value)
        .collect();
    sent.sort();
    assert_eq!(sent, ["full", "gpt-b"]);
    let live = f.live().await;
    let settings = live.settings.unwrap();
    assert_eq!(
        settings.reported.model.unwrap().current.as_deref(),
        Some("gpt-b")
    );
    assert!(settings.changes.iter().any(|change| change.value == "gpt-b"
        && change.state == SettingChangeState::Done(SettingOutcome::Applied)));
}

/// T-QZ66: with no session running, a Chat shows the permission its next session opens
/// with, as its record says, and a change then goes to that session, resumed too.
#[tokio::test(start_paused = true)]
async fn an_idle_chat_shows_its_next_permission_and_a_pick_goes_to_the_resumed_session() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(EventKind::Notice {
        turn: None,
        kind: NoticeKind::EffectiveSettings,
        message: String::new(),
        detail: Some(ProviderDetail::new("settings", r#"{"permission":"full"}"#)),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.fake.lose_process().await;
    settle(&f.host).await;

    let idle = f
        .live()
        .await
        .settings
        .unwrap_or_else(|| panic!("shown with no session running"));
    assert_eq!(
        idle.reported.permission.and_then(|p| p.current).as_deref(),
        Some("full")
    );
    assert!(idle.reported.model.is_none(), "models wait for a session");

    let picked = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    assert_eq!(picked, SettingChangeState::Held);
    let shown = f
        .live()
        .await
        .settings
        .unwrap()
        .reported
        .permission
        .unwrap();
    assert_eq!(shown.current.as_deref(), Some("ask"));
    // The Workspace catches up without needing a new message or an open Harness.
    eventually(|| {
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref()
            == Some(r#"{"permission":"ask"}"#)
    })
    .await;
    let model = f
        .host
        .change_setting(&f.chat.id, SettingKey::Model, "gpt-b")
        .await
        .unwrap();
    assert!(matches!(
        model,
        SettingChangeState::Done(SettingOutcome::Refused { .. })
    ));

    f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();
    let reopened = f.fake.opens()[1].clone();
    assert_eq!(
        reopened.session,
        SessionStart::Resume(NativeSessionId::new("native-1"))
    );
    assert_eq!(reopened.settings.permission.as_deref(), Some("ask"));
    assert_eq!(
        reopened.recorded_settings.as_deref(),
        Some(r#"{"permission":"ask"}"#)
    );
}

pub(crate) fn recorded(permission: &str) -> EventKind {
    EventKind::Notice {
        turn: None,
        kind: NoticeKind::EffectiveSettings,
        message: String::new(),
        detail: Some(ProviderDetail::new(
            "settings",
            &format!(r#"{{"permission":"{permission}"}}"#),
        )),
    }
}

/// A permission change the live session accepts is saved with the Chat at once, not at
/// its next turn: quitting before another message must not bring Full access back.
#[tokio::test(start_paused = true)]
async fn an_accepted_permission_change_is_recorded_at_once() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let changed = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    settle(&f.host).await;

    assert_eq!(changed, SettingChangeState::Sent);
    assert_eq!(
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref(),
        Some(r#"{"permission":"ask"}"#)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_permission_choice_follows_pending_harness_settings() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let (locked, attempts) = checkout_gate(&mut f);
    f.send("first").await;
    f.wait_for_submissions(1).await;
    eventually(|| f.core().chat(&f.chat.id).unwrap().active_turn.is_some()).await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    eventually(|| {
        let live = &f.host.live()[&f.chat.id];
        live.activity == Activity::Idle
            && !live.saving
            && live
                .settings
                .as_ref()
                .and_then(|settings| settings.reported.permission.as_ref())
                .and_then(|permission| permission.current.as_deref())
                == Some("full")
            && f.turns()
                .first()
                .is_some_and(|turn| turn.state == ChatTurnState::Completed)
    })
    .await;

    let answered = f.fake.hold_next_setting();
    assert_eq!(
        f.host
            .change_setting(&f.chat.id, SettingKey::Permission, "ask")
            .await
            .unwrap(),
        SettingChangeState::Sent
    );
    eventually(|| {
        f.fake.written().iter().any(|written| {
            matches!(
                written,
                Written::Setting(change) if change.setting == SettingKey::Permission
                    && change.value == "ask"
            )
        })
    })
    .await;
    locked.store(true, Ordering::SeqCst);
    f.emit_without_waiting_for_save(EventKind::Notice {
        turn: None,
        kind: NoticeKind::EffectiveSettings,
        message: r#"{"permission":"full","model":"new-model"}"#.to_owned(),
        detail: None,
    })
    .await;
    eventually(|| attempts.load(Ordering::SeqCst) > 0 && f.host.live()[&f.chat.id].saving).await;
    answered.send(SettingOutcome::Applied).unwrap();
    eventually(|| {
        let live = &f.host.live()[&f.chat.id];
        live.settings.as_ref().is_some_and(|settings| {
            settings
                .changes
                .iter()
                .any(|change| change.state == SettingChangeState::Done(SettingOutcome::Applied))
        })
    })
    .await;
    assert!(f.host.live()[&f.chat.id].running);
    assert_eq!(f.host.live()[&f.chat.id].problem, None);
    assert_eq!(
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref(),
        Some(r#"{"permission":"full"}"#)
    );

    locked.store(false, Ordering::SeqCst);
    eventually(|| !f.host.live()[&f.chat.id].saving).await;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(
            &f.core()
                .chat(&f.chat.id)
                .unwrap()
                .effective_settings
                .unwrap()
        )
        .unwrap(),
        serde_json::json!({"permission": "ask", "model": "new-model"})
    );
}

fn written_kinds(f: &Fixture) -> Vec<&'static str> {
    f.fake
        .written()
        .iter()
        .filter_map(|written| match written {
            Written::Submit(_) => Some("submit"),
            Written::Setting(_) => Some("setting"),
            _ => None,
        })
        .collect()
}

/// A permission change held during a turn reaches the harness before the queued message
/// after it: that message runs on the mode the person last chose, never the one they left.
#[tokio::test(start_paused = true)]
async fn a_queued_message_waits_for_a_permission_change_on_its_way() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    let held = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    assert_eq!(held, SettingChangeState::Held);
    f.queue("second").await;

    let answer = f.fake.hold_next_setting();
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    settle(&f.host).await;
    assert_eq!(
        written_kinds(&f),
        ["submit", "setting"],
        "the message waits"
    );

    answer.send(SettingOutcome::Applied).unwrap();
    settle(&f.host).await;
    assert_eq!(written_kinds(&f), ["submit", "setting", "submit"]);
}

/// A permission change the harness did not confirm pauses the queue: nothing runs until
/// the person, told why in the dock, resumes it.
#[tokio::test(start_paused = true)]
async fn an_unconfirmed_permission_change_pauses_the_queue() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    f.queue("second").await;

    drop(f.fake.hold_next_setting());
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    settle(&f.host).await;

    assert_eq!(written_kinds(&f), ["submit", "setting"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert_eq!(f.queued(), ["second"]);
}

/// A harness lost while a permission change is on its way stops the queue, and its next
/// session opens with that change: nothing runs on the mode the person left.
#[tokio::test(start_paused = true)]
async fn a_harness_lost_with_a_permission_change_on_its_way_pauses_and_keeps_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    let changed = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    assert_eq!(changed, SettingChangeState::Sent);
    f.fake.lose_process().await;
    settle(&f.host).await;
    drop(answer);
    settle(&f.host).await;

    let chat = f.core().chat(&f.chat.id).unwrap();
    assert!(
        chat.queue_paused,
        "a loss with a change in flight is not quiet"
    );
    assert_eq!(
        chat.effective_settings.as_deref(),
        Some(r#"{"permission":"ask"}"#)
    );
    let live = f.live().await;
    assert!(matches!(
        live.problem,
        Some(ChatProblem::RuntimeLost { .. })
    ));
    assert_eq!(
        live.settings
            .and_then(|settings| settings.reported.permission)
            .and_then(|permission| permission.current)
            .as_deref(),
        Some("ask")
    );
}

async fn chat_with_saved_full_access() -> Fixture {
    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = start_durable_host(&f.path, &f.storage_up, &f.fake);
    f.send("first").await;
    f.wait_for_submissions(1).await;
    eventually(|| f.core().chat(&f.chat.id).unwrap().active_turn.is_some()).await;
    f.emit(recorded("full")).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    eventually(|| {
        let saved = f.core().chat(&f.chat.id).unwrap();
        saved.effective_settings.as_deref() == Some(r#"{"permission":"full"}"#)
            && saved.active_turn.is_none()
            && !f.host.live()[&f.chat.id].saving
    })
    .await;
    f
}

fn reject_settings_observations(workspace: &std::path::Path) {
    rusqlite::Connection::open(workspace.with_extension("sqlite3.chat-journal.sqlite3"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_settings BEFORE INSERT ON chat_pending_observations
         WHEN EXISTS (
             SELECT 1 FROM json_each(CAST(NEW.payload AS TEXT), '$.observations')
             WHERE json_extract(value, '$.observation') = 'effective_settings'
         ) BEGIN
             SELECT RAISE(ABORT, 'temporary journal failure recording settings');
         END;",
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_pick_that_cannot_be_saved_is_refused() {
    let f = chat_with_saved_full_access().await;
    f.fake.lose_process().await;
    eventually(|| !f.host.live()[&f.chat.id].running).await;

    reject_settings_observations(&f.path);
    let picked = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await;

    // The journal refuses the save either when the pick is recorded (a refusal) or, when
    // it was busy at that moment, while the pick waits for admission (a storage error).
    // Either way the pick is not applied and the problem is shown.
    assert!(
        matches!(
            picked,
            Ok(SettingChangeState::Done(SettingOutcome::Refused { .. }))
                | Err(HostError::StorageFailed(_))
        ),
        "{picked:?}"
    );
    let live = f.live().await;
    assert!(matches!(
        live.problem,
        Some(ChatProblem::StorageFailed { detail })
            if detail.contains("temporary journal failure recording settings")
    ));
    let shown = live.settings.unwrap().reported.permission.unwrap();
    assert_eq!(shown.current.as_deref(), Some("full"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_permission_pick_behind_a_busy_journal_is_held() {
    let f = chat_with_saved_full_access().await;
    f.fake.lose_process().await;
    eventually(|| !f.host.live()[&f.chat.id].running).await;

    let journal =
        rusqlite::Connection::open(f.path.with_extension("sqlite3.chat-journal.sqlite3")).unwrap();
    journal.execute_batch("BEGIN IMMEDIATE").unwrap();
    let picked = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    assert_eq!(picked, SettingChangeState::Held);

    journal.execute_batch("COMMIT").unwrap();
    eventually(|| {
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref()
            == Some(r#"{"permission":"ask"}"#)
    })
    .await;
}

/// A runtime closed for an explicit resume while a permission change waits for its turn
/// to end: the replacement session opens with that change, saved with the Chat.
#[tokio::test(start_paused = true)]
async fn a_resume_opens_with_a_permission_change_the_closed_runtime_never_answered() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    let held = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    assert_eq!(held, SettingChangeState::Held);

    f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();

    let reopened = f.fake.opens()[1].clone();
    assert_eq!(reopened.settings.permission.as_deref(), Some("ask"));
    assert_eq!(
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref(),
        Some(r#"{"permission":"ask"}"#)
    );
}

/// A request refused while an earlier change is still on its way leaves that change
/// tracked: nothing is dispatched until the harness answers it.
#[tokio::test(start_paused = true)]
async fn a_refused_request_keeps_a_change_on_its_way_holding_dispatch() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    let sent = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    assert_eq!(sent, SettingChangeState::Sent);
    let refused = f
        .host
        .change_setting(&f.chat.id, SettingKey::Permission, "nope")
        .await
        .unwrap();
    assert!(matches!(
        refused,
        SettingChangeState::Done(SettingOutcome::Refused { .. })
    ));
    f.send("second").await;
    assert_eq!(
        written_kinds(&f),
        ["submit", "setting"],
        "the message waits"
    );

    answer.send(SettingOutcome::Applied).unwrap();
    settle(&f.host).await;
    assert_eq!(written_kinds(&f), ["submit", "setting", "submit"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_permission_record_rejected_by_the_journal_is_not_shown_on_the_idle_chat() {
    let f = chat_with_saved_full_access().await;
    reject_settings_observations(&f.path);
    f.emit(recorded("ask")).await;
    eventually(|| {
        let live = &f.host.live()[&f.chat.id];
        !live.running
            && matches!(
                &live.problem,
                Some(ChatProblem::StorageFailed { detail })
                    if detail.contains("temporary journal failure recording settings")
            )
    })
    .await;

    let shown = f.live().await.settings.unwrap();
    assert_eq!(
        shown.reported.permission.and_then(|p| p.current).as_deref(),
        Some("full")
    );
    assert_eq!(
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref(),
        Some(r#"{"permission":"full"}"#)
    );
}

#[tokio::test(start_paused = true)]
async fn trash_returns_the_cleanup_outcome_when_the_trash_has_already_committed() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;
    f.fake
        .script_interrupt(ticketd_chat_host::InterruptOutcome::Unconfirmed);
    let reason = "the harness did not exit".to_owned();
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: reason.clone(),
    });
    let database = rusqlite::Connection::open(&f.path).unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER reject_trash_cleanup BEFORE UPDATE OF ended_at ON chat_turns
         WHEN OLD.ended_at IS NULL BEGIN
             SELECT RAISE(ABORT, 'temporary failure recording cleanup');
         END;",
        )
        .unwrap();

    let cleanup = f.host.trash(&f.chat.id).await;

    assert_eq!(cleanup.unwrap().as_deref(), Some(reason.as_str()));
    assert!(f.core().chat(&f.chat.id).unwrap().trashed);
    assert_eq!(f.turns()[0].state, ChatTurnState::Active);
    database
        .execute_batch("DROP TRIGGER reject_trash_cleanup")
        .unwrap();
    f.host.recover_storage(&f.chat.id).await.unwrap();
    assert_eq!(
        f.first_ending(),
        Some(TurnEnding::StoppedByTicketd(StopReason::Trashed))
    );
}

/// How a turn ended is stored as a typed fact, one per reason ticketd has to stop a
/// Chat's harness (the Automation reasons are in the runner's tests).
#[tokio::test(start_paused = true)]
async fn a_turn_ticketd_stops_records_why_for_each_reason() {
    let stopped = |reason| Some(TurnEnding::StoppedByTicketd(reason));

    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.host.stop_all(StopReason::Quit).await;
    assert_eq!(f.first_ending(), stopped(StopReason::Quit));

    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.host.turn_off().await;
    assert_eq!(f.first_ending(), stopped(StopReason::TurnedOff));

    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.host.begin_restore().await.unwrap();
    assert_eq!(f.first_ending(), stopped(StopReason::Restore));

    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.host.trash(&f.chat.id).await.unwrap();
    assert_eq!(f.first_ending(), stopped(StopReason::Trashed));

    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();
    assert_eq!(f.first_ending(), stopped(StopReason::ExplicitResume));
}

/// The other endings a supervisor records: what the harness reported, what the person
/// did, and contact that was lost.
#[tokio::test(start_paused = true)]
async fn a_turn_records_how_the_harness_or_the_person_ended_it() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.first_ending(), Some(TurnEnding::Completed));

    f.send("second").await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Failed(Problem {
            kind: ProblemKind::QuotaExhausted,
            message: "Usage limit reached".to_owned(),
            detail: None,
            resets_at: Some(1_800_000_000),
        }),
    ))
    .await;
    assert_eq!(
        TurnEnding::of(&f.turns()[1]),
        Some(TurnEnding::Failed {
            kind: ProblemKind::QuotaExhausted,
            message: Some("Usage limit reached".to_owned()),
            resets_at: Some(1_800_000_000),
        })
    );

    f.send("third").await;
    f.host.stop(&f.chat.id).await.unwrap();
    f.emit(turn_ended(
        NativeTurnId::new("turn-3"),
        TurnOutcome::Interrupted,
    ))
    .await;
    assert_eq!(
        TurnEnding::of(&f.turns()[2]),
        Some(TurnEnding::StoppedByPerson)
    );

    f.send("fourth").await;
    f.fake.lose_process().await;
    settle(&f.host).await;
    assert!(matches!(
        TurnEnding::of(&f.turns()[3]),
        Some(TurnEnding::ContactLost(Some(reason))) if reason.starts_with("the harness process ended")
    ));
}

/// What the adapter reported about how a turn ended is read by the supervisor's rules
/// alone, so every harness's turns read the same way and are stored as before.
mod evidence {
    use super::*;
    use ticketd_chat_host::TurnEvidence;

    async fn ended_with(
        evidence: TurnEvidence,
        outcome: TurnOutcome,
    ) -> (Fixture, Option<TurnEnding>) {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        f.emit(EventKind::TurnEvidence {
            turn: turn_1(),
            evidence,
        })
        .await;
        f.emit(turn_ended(turn_1(), outcome)).await;
        let ending = f.first_ending();
        (f, ending)
    }

    fn failed(kind: ProblemKind, message: &str) -> TurnOutcome {
        TurnOutcome::Failed(Problem {
            kind,
            message: message.to_owned(),
            detail: None,
            resets_at: None,
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_denial_fails_a_turn_the_harness_called_completed_and_names_it() {
        let evidence = TurnEvidence {
            denied: Some("Claude Code was denied: Write.".to_owned()),
            ..TurnEvidence::default()
        };

        let (f, ending) = ended_with(evidence, TurnOutcome::Completed).await;

        assert_eq!(
            ending,
            Some(TurnEnding::Failed {
                kind: ProblemKind::ToolDenied,
                message: Some("Claude Code was denied: Write.".to_owned()),
                resets_at: None,
            })
        );
        assert_eq!(f.turns()[0].state, ChatTurnState::Failed);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_after_an_interrupt_was_written_is_a_stop_not_a_failure() {
        let evidence = TurnEvidence {
            interrupt_written: true,
            ..TurnEvidence::default()
        };

        let (f, ending) = ended_with(evidence, failed(ProblemKind::Other, "aborted")).await;

        assert_eq!(ending, Some(TurnEnding::StoppedByPerson));
        assert_eq!(f.turns()[0].state, ChatTurnState::Interrupted);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_without_that_evidence_stays_a_failure() {
        let (_, ending) = ended_with(
            TurnEvidence::default(),
            failed(ProblemKind::Other, "it broke"),
        )
        .await;

        assert!(
            matches!(ending, Some(TurnEnding::Failed { .. })),
            "{ending:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn evidence_belongs_to_the_turn_it_names() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        f.emit(EventKind::TurnEvidence {
            turn: NativeTurnId::new("another-turn"),
            evidence: TurnEvidence {
                denied: Some("Write was denied.".to_owned()),
                ..TurnEvidence::default()
            },
        })
        .await;

        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

        assert_eq!(f.first_ending(), Some(TurnEnding::Completed));
    }

    #[tokio::test(start_paused = true)]
    async fn a_tool_that_failed_after_an_interrupt_is_stored_unfinished() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        let tool = |item: &str, status| EventKind::ToolUpdated {
            turn: turn_1(),
            item: NativeItemId::new(item),
            title: "ticketd list".to_owned(),
            status,
            output: None,
            detail: None,
        };

        f.emit(tool("cut", ToolStatus::FailedAfterInterrupt)).await;
        f.emit(tool("broken", ToolStatus::Failed)).await;

        let states: Vec<ChatToolState> = f
            .items()
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Tool(tool) => Some(tool.state),
                _ => None,
            })
            .collect();
        assert_eq!(states, [ChatToolState::Running, ChatToolState::Failed]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_permission_restart_resumes_the_same_session_before_releasing_the_queue() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let native_session = NativeSessionId::new("native-1");
    f.emit(EventKind::SessionIdentified {
        native_session: native_session.clone(),
    })
    .await;
    f.emit(recorded("full")).await;
    let mut current = settings("full");
    current.model.as_mut().unwrap().current = Some("gpt-b".to_owned());
    current.effort.as_mut().unwrap().current = Some("high".to_owned());
    f.emit(EventKind::SettingsState(current)).await;

    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    f.queue("second").await;
    let answer = f.fake.hold_next_setting();
    let replacement = f.fake.hold_next_open();
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    settle(&f.host).await;
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;

    assert_eq!(written_kinds(&f), ["submit", "setting"]);
    assert_eq!(f.queued(), ["second"]);

    replacement.send(()).unwrap();
    settle(&f.host).await;
    let opens = f.fake.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].session, SessionStart::Resume(native_session));
    assert_ne!(opens[1].generation, opens[0].generation);
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
    assert_eq!(opens[1].settings.model.as_deref(), Some("gpt-b"));
    assert_eq!(opens[1].settings.effort.as_deref(), Some("high"));
    assert_eq!(written_kinds(&f), ["submit", "setting", "submit"]);
}

#[tokio::test(start_paused = true)]
async fn a_permission_restart_without_a_native_session_retires_the_old_runtime() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("late-approval"),
        turn: Some(turn_1()),
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "Approve the old runtime's request".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow],
        },
        detail: None,
    }))
    .await;
    let interaction = f.live().await.interactions[0].interaction_id.clone();

    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;
    f.wait_for_saved().await;

    f.send("second").await;
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.queued(), ["second"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert!(!f.live().await.running);
    assert_eq!(f.fake.opens().len(), 1);
    let response = f
        .host
        .respond(
            &f.chat.id,
            &interaction,
            InteractionAnswer::Approval(ApprovalDecision::Allow),
        )
        .await;
    assert!(matches!(response, Err(HostError::InteractionExpired)));
    assert_eq!(f.fake.respond_calls(), 0);

    f.host
        .resume(
            &f.chat.id,
            ResumeMode::FreshSession {
                history: String::new(),
            },
        )
        .await
        .unwrap();
    let opens = f.fake.opens();
    assert_eq!(opens[1].session, SessionStart::New);
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    let submits = f.submits();
    assert_eq!(submits[1].text, "second");
    assert_eq!(submits[1].generation, opens[1].generation);
}

#[tokio::test(start_paused = true)]
async fn a_permission_restart_after_storage_loss_uses_the_selected_mode_on_retry() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let native_session = NativeSessionId::new("native-1");
    f.emit(EventKind::SessionIdentified {
        native_session: native_session.clone(),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    f.queue("next").await;
    f.storage_up.store(false, Ordering::SeqCst);
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;

    let original = f.fake.opens()[0].generation;
    assert!(f.fake.written().contains(&Written::Close(original)));
    assert_eq!(f.submits().len(), 1);

    f.storage_up.store(true, Ordering::SeqCst);
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    let opens = f.fake.opens();
    assert_eq!(opens[1].session, SessionStart::Resume(native_session));
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
    let submits = f.submits();
    assert_eq!(submits[1].text, "next");
    assert_eq!(submits[1].generation, opens[1].generation);
    assert_eq!(
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref(),
        Some(r#"{"permission":"ask"}"#)
    );
}

#[tokio::test(start_paused = true)]
async fn a_permission_restart_retry_keeps_waiting_for_the_same_native_session() {
    let f = Fixture::new(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unsupported {
                reason: String::new(),
            },
        },
    ));
    f.send("first").await;
    let native_session = NativeSessionId::new("native-1");
    f.emit(EventKind::SessionIdentified {
        native_session: native_session.clone(),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    assert_eq!(
        f.host
            .change_setting(&f.chat.id, SettingKey::Model, "gpt-b")
            .await
            .unwrap(),
        SettingChangeState::Held
    );
    assert_eq!(
        f.host
            .change_setting(&f.chat.id, SettingKey::Effort, "high")
            .await
            .unwrap(),
        SettingChangeState::Held
    );
    f.queue("next").await;
    let missing_history = Problem {
        kind: ProblemKind::NativeHistoryUnavailable,
        message: "the session is missing".to_owned(),
        detail: None,
        resets_at: None,
    };
    f.fake.fail_next_open(missing_history.clone());
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);

    f.fake.fail_next_open(missing_history.clone());
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.queued(), ["next"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);

    f.fake.fail_next_open(missing_history.clone());
    let requested = f.host.resume(&f.chat.id, ResumeMode::Native).await;
    assert!(matches!(requested, Err(HostError::Harness(problem)) if problem == missing_history));

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    let opens = f.fake.opens();
    assert_eq!(opens[1].session, SessionStart::Resume(native_session));
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
    assert_eq!(opens[1].settings.model.as_deref(), Some("gpt-b"));
    assert_eq!(opens[1].settings.effort.as_deref(), Some("high"));
    let submits = f.submits();
    assert_eq!(submits[1].text, "next");
    assert_eq!(submits[1].generation, opens[1].generation);
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_permission_restart_rechecks_the_old_runtime_before_recovery() {
    let f = Fixture::new(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unsupported {
                reason: String::new(),
            },
        },
    ));
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    let queued = f.queue("next").await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("late-approval"),
        turn: Some(turn_1()),
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "Approve the previous runtime's request".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow],
        },
        detail: None,
    }))
    .await;
    let interaction = f.live().await.interactions[0].interaction_id.clone();
    let original = f.fake.opens()[0].generation;
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "the exit could not be observed".to_owned(),
    });
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;
    assert!(!f.live().await.running);
    assert!(f.live().await.interactions.is_empty());
    let response = f
        .host
        .respond(
            &f.chat.id,
            &interaction,
            InteractionAnswer::Approval(ApprovalDecision::Allow),
        )
        .await;
    assert!(matches!(response, Err(HostError::InteractionExpired)));
    assert_eq!(f.fake.respond_calls(), 0);
    assert!(f.items().iter().any(|item| matches!(
        item,
        ChatItem::Interaction(saved)
            if saved.id == interaction && saved.state == ChatInteractionState::Expired
    )));
    eventually(|| {
        f.core()
            .chat(&f.chat.id)
            .unwrap()
            .effective_settings
            .as_deref()
            == Some(r#"{"permission":"ask"}"#)
    })
    .await;

    assert!(f.send("also queued").await.queued);
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.queued(), ["next", "also queued"]);
    assert_eq!(written_kinds(&f), ["submit", "setting"]);

    let native_retry = f.host.resume(&f.chat.id, ResumeMode::Native).await;
    assert!(matches!(
        native_retry,
        Err(HostError::PermissionRestartCleanupUnconfirmed)
    ));
    let fresh_retry = f
        .host
        .resume(
            &f.chat.id,
            ResumeMode::FreshSession {
                history: String::new(),
            },
        )
        .await;
    assert!(matches!(
        fresh_retry,
        Err(HostError::PermissionRestartCleanupUnconfirmed)
    ));
    assert!(matches!(
        f.host.send_queued_now(&f.chat.id, &queued.id).await,
        Err(HostError::PermissionRestartCleanupUnconfirmed)
    ));
    assert!(matches!(
        f.host.resume_queue(&f.chat.id).await,
        Err(HostError::PermissionRestartCleanupUnconfirmed)
    ));
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.queued(), ["next", "also queued"]);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::CleanupUnconfirmed { reason })
            if reason.contains("Tools it started may still be running")
    ));
    let close_attempts = || {
        f.fake
            .written()
            .into_iter()
            .filter_map(|command| match command {
                Written::Close(generation) => Some(generation),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(close_attempts(), [original; 5]);

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    let missing_history = Problem {
        kind: ProblemKind::NativeHistoryUnavailable,
        message: "the session is missing".to_owned(),
        detail: None,
        resets_at: None,
    };
    f.fake.fail_next_open(missing_history.clone());
    let result = f.host.resume(&f.chat.id, ResumeMode::Native).await;
    assert!(matches!(result, Err(HostError::Harness(problem)) if problem == missing_history));
    assert!(matches!(
        f.live().await.problem,
        Some(ChatProblem::OpenFailed {
            native_resume: true,
            ..
        })
    ));
    assert_eq!(f.fake.opens().len(), 1);
    assert!(f.core().chat(&f.chat.id).unwrap().queue_paused);

    f.host
        .resume(
            &f.chat.id,
            ResumeMode::FreshSession {
                history: String::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(close_attempts(), [original; 6]);
    assert_eq!(f.submits().len(), 1);
    assert!(f.items().iter().any(|item| matches!(
        item,
        ChatItem::Notice(notice) if notice.text.contains("Tools it started may still be running")
    )));

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    let opens = f.fake.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].session, SessionStart::New);
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
    let submits = f.submits();
    assert_eq!(submits.len(), 2);
    assert_eq!(submits[1].text, "next");
    assert_eq!(submits[1].generation, opens[1].generation);
    assert_eq!(f.queued(), ["also queued"]);
}

#[tokio::test(start_paused = true)]
async fn a_restore_keeps_only_the_unconfirmed_permission_cleanup() {
    let f = Fixture::new(FakeAdapter::codex());
    let backup = f._dir.path().join("backup.sqlite3");
    f.core()
        .save_chat_input(None, &f.chat.id, "from the backup")
        .unwrap();
    f.core().set_chat_queue_paused(&f.chat.id, true).unwrap();
    f.core().backup(&backup).unwrap();

    f.send("old Turn").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("old-session"),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    let reason = "the exit could not be observed".to_owned();
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: reason.clone(),
    });
    let close = f.fake.hold_next_close();
    let original = f.fake.opens()[0].generation;
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;
    assert!(f.fake.written().contains(&Written::Close(original)));
    let (unconfirmed, ()) = tokio::join!(f.host.begin_restore(), async {
        assert!(matches!(f.host.serving(), Err(HostError::Restoring)));
        close.send(()).unwrap();
    });
    let warning = UnconfirmedCleanup {
        chat_id: f.chat.id.clone(),
        reason,
    };
    assert_eq!(
        unconfirmed.unwrap().as_slice(),
        std::slice::from_ref(&warning)
    );
    assert!(f.host.live().is_empty());

    // A failed replacement also releases the restore gate.
    f.host.finish_restore();
    assert!(matches!(
        f.host.resume(&f.chat.id, ResumeMode::Native).await,
        Err(HostError::PermissionRestartCleanupUnconfirmed)
    ));
    assert_eq!(f.host.begin_restore().await.unwrap(), [warning]);
    Workspace::restore(&f.path, &backup).unwrap();
    f.host.finish_restore();

    let view = f.host.attach(&f.chat.id).await.unwrap().0;
    assert!(matches!(
        view.live.problem,
        Some(ChatProblem::CleanupUnconfirmed { .. })
    ));
    assert_eq!(view.snapshot.chat.effective_settings, None);
    assert!(f.turns().is_empty());
    assert!(f.send("sent after restore").await.queued);
    assert_eq!(f.queued(), ["from the backup", "sent after restore"]);
    assert!(matches!(
        f.host.resume_queue(&f.chat.id).await,
        Err(HostError::PermissionRestartCleanupUnconfirmed)
    ));
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.submits().len(), 1);

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    let opens = f.fake.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].session, SessionStart::New);
    assert_eq!(opens[1].settings.permission, None);
    assert_eq!(f.submits()[1].text, "from the backup");
    assert_eq!(f.queued(), ["sent after restore"]);
    assert!(!f.items().iter().any(|item| matches!(
        item,
        ChatItem::Message(message) if message.text == "old Turn"
    )));
}

#[tokio::test(start_paused = true)]
async fn a_permission_restart_does_not_open_when_chat_turns_off_during_close() {
    let f = Fixture::new(FakeAdapter::codex());
    let session = NativeSessionId::new("native-session");
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: session.clone(),
    })
    .await;
    f.emit(recorded("full")).await;
    f.emit(EventKind::SettingsState(settings("full"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    f.queue("queued before turning off").await;
    let next = f.queue("send this first").await;
    f.host.send_queued_now(&f.chat.id, &next.id).await.unwrap();
    let close = f.fake.hold_next_close();
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;
    assert!(
        f.fake
            .written()
            .contains(&Written::Close(f.fake.opens()[0].generation))
    );

    let (unconfirmed, ()) = tokio::join!(f.host.turn_off(), async {
        assert!(matches!(f.host.serving(), Err(HostError::TurnedOff)));
        close.send(()).unwrap();
    });
    assert!(unconfirmed.is_empty());
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.queued(), ["queued before turning off", "send this first"]);
    let chat = f.core().chat(&f.chat.id).unwrap();
    assert!(chat.queue_paused);
    assert_eq!(
        chat.effective_settings.as_deref(),
        Some(r#"{"permission":"ask"}"#)
    );

    f.host.turn_on();
    f.host.attach(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.queued(), ["queued before turning off", "send this first"]);

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    let opens = f.fake.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].session, SessionStart::Resume(session));
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
    assert_eq!(f.submits()[1].text, "send this first");
    assert_eq!(f.queued(), ["queued before turning off"]);
}

#[tokio::test(start_paused = true)]
async fn chat_off_declines_an_open_that_finishes_while_storage_recovery_is_pending() {
    let f = Fixture::new(FakeAdapter::codex());
    let release_open = f.fake.hold_next_open();
    f.send("first").await;
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_open_attempts(1))
        .await
        .unwrap();
    assert!(f.fake.opens().is_empty());
    f.storage_up.store(false, Ordering::SeqCst);

    let warnings = f.host.turn_off().await;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].reason.contains("still starting"));
    assert!(f.fake.written().is_empty());

    release_open.send(()).unwrap();
    settle(&f.host).await;
    let late = f.fake.opens()[0].generation;
    assert_eq!(f.fake.written(), [Written::Close(late)]);
    assert!(!f.host.live()[&f.chat.id].running);

    f.storage_up.store(true, Ordering::SeqCst);
    f.host.turn_on();
    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    assert_eq!(f.fake.opens().len(), 2);
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.submits()[0].text, "first");
}

#[tokio::test(start_paused = true)]
async fn chat_off_keeps_a_delayed_context_completion_for_recovery() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let (path, storage) = (f.path.clone(), f.storage_up.clone());
    let hold_refresh = Arc::new(AtomicBool::new(false));
    let source_holds = hold_refresh.clone();
    let (started, refreshing) = tokio::sync::oneshot::channel();
    let (release, permit) = std::sync::mpsc::channel();
    let pending = std::sync::Mutex::new(Some((started, permit)));
    let warm = warm_opener(&path);
    f.host = ChatHost::with_context(
        Arc::new(move || {
            if storage.load(Ordering::SeqCst) {
                warm()
            } else {
                Err(Error::NoDataDirectory)
            }
        }),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |_, _| {
            if source_holds.load(Ordering::SeqCst)
                && let Some((started, permit)) = pending.lock().unwrap().take()
            {
                let _ = started.send(());
                permit.recv().unwrap();
            }
            Ok(Some("ticketd context".to_owned()))
        })),
    )
    .unwrap();

    f.send("first").await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    hold_refresh.store(true, Ordering::SeqCst);
    f.host.links_changed(&f.chat.id).await.unwrap();
    refreshing.await.unwrap();
    f.storage_up.store(false, Ordering::SeqCst);
    assert!(f.host.turn_off().await.is_empty());

    release.send(()).unwrap();
    settle(&f.host).await;
    f.storage_up.store(true, Ordering::SeqCst);
    f.host.turn_on();
    f.host.attach(&f.chat.id).await.unwrap();
    f.send("after enabling").await;
    assert_eq!(f.fake.opens().len(), 2);
    assert_eq!(f.submits().len(), 2);
    assert!(f.submits()[1].text.ends_with("after enabling"));
}

#[tokio::test(start_paused = true)]
async fn chat_off_keeps_the_pending_dispatch_result_for_recovery() {
    let f = Fixture::new(FakeAdapter::codex());
    let pending = f.fake.hold_next_submit();
    let first = f.send("first").await;
    let attempt = f.message(&first.id).attempts[0].id.clone();
    f.storage_up.store(false, Ordering::SeqCst);
    assert!(f.host.turn_off().await.is_empty());

    pending.send(SubmitReply::Acknowledge).unwrap();
    settle(&f.host).await;
    f.storage_up.store(true, Ordering::SeqCst);
    f.host.turn_on();
    f.host.attach(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    f.send("after enabling").await;

    let original = f.message(&first.id);
    assert_eq!(original.attempts.len(), 1);
    assert_eq!(original.attempts[0].id, attempt);
    assert_eq!(original.attempts[0].delivery, ChatDelivery::Uncertain);
    assert_eq!(f.fake.opens().len(), 2);
    assert_eq!(f.submits().len(), 2);
    assert_eq!(f.submits()[1].text, "after enabling");
}

#[tokio::test(start_paused = true)]
async fn turning_chat_off_and_on_keeps_waiting_for_the_previous_permission_runtime() {
    let f = Fixture::new(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unsupported {
                reason: String::new(),
            },
        },
    ));
    let native_session = NativeSessionId::new("native-1");
    f.send("first").await;
    f.emit(EventKind::SessionIdentified {
        native_session: native_session.clone(),
    })
    .await;
    f.emit(recorded("full")).await;
    let mut current = settings("full");
    current.model.as_mut().unwrap().current = Some("gpt-b".to_owned());
    current.effort.as_mut().unwrap().current = Some("high".to_owned());
    f.emit(EventKind::SettingsState(current)).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let answer = f.fake.hold_next_setting();
    f.host
        .change_setting(&f.chat.id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    f.queue("before disabling").await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("late-approval"),
        turn: Some(turn_1()),
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "Approve the previous runtime's request".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow],
        },
        detail: None,
    }))
    .await;
    let interaction_id = f.live().await.interactions[0].interaction_id.clone();
    let original = f.fake.opens()[0].generation;
    let reason = "the exit could not be observed".to_owned();
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: reason.clone(),
    });
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle(&f.host).await;

    for _ in 0..2 {
        assert_eq!(
            f.host.turn_off().await,
            [UnconfirmedCleanup {
                chat_id: f.chat.id.clone(),
                reason: reason.clone(),
            }]
        );
        assert!(matches!(
            f.host.resume(&f.chat.id, ResumeMode::Native).await,
            Err(HostError::TurnedOff)
        ));
        f.host.turn_on();
        assert!(matches!(
            f.host.resume(&f.chat.id, ResumeMode::Native).await,
            Err(HostError::PermissionRestartCleanupUnconfirmed)
        ));
    }

    assert!(f.send("after enabling").await.queued);
    assert_eq!(f.submits().len(), 1);
    assert_eq!(f.fake.opens().len(), 1);
    assert_eq!(f.queued(), ["before disabling", "after enabling"]);
    let view = f.host.attach(&f.chat.id).await.unwrap().0;
    assert!(view.snapshot.chat.queue_paused);
    assert!(!view.live.running);
    assert!(view.live.interactions.is_empty());
    assert!(matches!(
        view.live.problem,
        Some(ChatProblem::CleanupUnconfirmed { .. })
    ));
    assert!(view.snapshot.items.iter().any(|item| matches!(
        item,
        ChatItem::Interaction(saved)
            if saved.id == interaction_id && saved.state == ChatInteractionState::Expired
    )));
    assert!(matches!(
        f.host
            .respond(
                &f.chat.id,
                &interaction_id,
                InteractionAnswer::Approval(ApprovalDecision::Allow),
            )
            .await,
        Err(HostError::InteractionExpired)
    ));
    assert_eq!(f.fake.respond_calls(), 0);

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();
    let opens = f.fake.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].session, SessionStart::Resume(native_session));
    assert_ne!(opens[1].generation, original);
    assert_eq!(opens[1].settings.permission.as_deref(), Some("ask"));
    assert_eq!(opens[1].settings.model.as_deref(), Some("gpt-b"));
    assert_eq!(opens[1].settings.effort.as_deref(), Some("high"));
    assert_eq!(f.live().await.problem, None);
    assert_eq!(f.submits().len(), 1);

    once_saved(async || f.host.resume_queue(&f.chat.id).await).await;
    settle(&f.host).await;
    let submits = f.submits();
    assert_eq!(submits.len(), 2);
    assert_eq!(submits[1].text, "before disabling");
    assert_eq!(submits[1].generation, opens[1].generation);
    assert_eq!(f.queued(), ["after enabling"]);
    let closed = f
        .fake
        .written()
        .into_iter()
        .filter_map(|written| match written {
            Written::Close(generation) => Some(generation),
            _ => None,
        });
    assert_eq!(closed.collect::<Vec<_>>(), [original; 6]);
}

#[tokio::test(start_paused = true)]
async fn a_chat_resumes_its_native_session_in_the_replacement_folder() {
    let f = Fixture::new(FakeAdapter::codex());
    let original = f._dir.path().join("original");
    let replacement = f._dir.path().join("replacement");
    std::fs::create_dir(&original).unwrap();
    std::fs::create_dir(&replacement).unwrap();
    f.core()
        .set_chat_execution_folder(&f.chat.id, original.to_str().unwrap(), false)
        .unwrap();

    f.send("first input").await;
    let first = f.wait_for_submissions(1).await.remove(0);
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(EventKind::SettingsState(settings("ask"))).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    let picks = [(SettingKey::Model, "gpt-b"), (SettingKey::Effort, "high")];
    for (setting, value) in picks {
        f.host
            .change_setting(&f.chat.id, setting, value)
            .await
            .unwrap();
    }
    eventually(|| {
        f.host.live()[&f.chat.id]
            .settings
            .as_ref()
            .is_some_and(|settings| {
                picks.iter().all(|&(key, value)| {
                    settings
                        .reported
                        .get(key)
                        .and_then(|setting| setting.current.as_deref())
                        == Some(value)
                })
            })
    })
    .await;
    f.core().set_chat_queue_paused(&f.chat.id, true).unwrap();
    f.queue("keep held").await;
    std::fs::remove_dir(&original).unwrap();
    f.core()
        .set_chat_execution_folder(&f.chat.id, replacement.to_str().unwrap(), false)
        .unwrap();
    f.host.notify_changed(&f.chat.id).await.unwrap();

    f.send("after recovery").await;
    let submits = f.wait_for_submissions(2).await;
    let opens = f.fake.opens();
    assert_eq!(
        opens.len(),
        2,
        "the old directory's runtime must be replaced"
    );
    assert_eq!(
        opens[1].working_directory.canonicalize().unwrap(),
        replacement.canonicalize().unwrap()
    );
    assert_eq!(
        opens[1].session,
        SessionStart::Resume(NativeSessionId::new("native-1"))
    );
    assert_eq!(
        (
            opens[1].settings.model.as_deref(),
            opens[1].settings.effort.as_deref()
        ),
        (Some("gpt-b"), Some("high"))
    );
    assert_eq!(submits[1].generation, opens[1].generation);
    assert_ne!(submits[1].generation, first.generation);
    assert_eq!(
        submits
            .iter()
            .map(|input| input.text.as_str())
            .collect::<Vec<_>>(),
        ["first input", "after recovery"]
    );
    assert_eq!(f.queued(), ["keep held"]);
    assert_eq!(f.first_ending(), Some(TurnEnding::Completed));
}

#[tokio::test(start_paused = true)]
async fn native_only_recovery_opens_an_empty_session_when_native_history_is_missing() {
    let f = Fixture::new(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unsupported {
                reason: String::new(),
            },
        },
    ));
    f.send("prior input").await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    let replay = f
        .host
        .resume(
            &f.chat.id,
            ResumeMode::FreshSession {
                history: "prior input".to_owned(),
            },
        )
        .await;
    assert!(matches!(replay, Err(HostError::Core(Error::Chat(_)))));
    f.fake.fail_next_open(Problem {
        kind: ProblemKind::NativeHistoryUnavailable,
        message: "the session is missing".to_owned(),
        detail: None,
        resets_at: None,
    });
    f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();
    let opened = f.fake.opens();
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[1].session, SessionStart::New);
    assert_eq!(f.submits().len(), 1);

    // Opening the new session can finish before the fallback notice commits.
    eventually(|| {
        !f.host.live()[&f.chat.id].saving
            && f.items().iter().any(
                |item| matches!(item, ChatItem::Notice(notice) if notice.text.contains("could not resume")),
            )
    })
    .await;
    f.send("next input").await;
    let submits = f.submits();
    let texts = submits
        .iter()
        .map(|submission| submission.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(texts, ["prior input", "next input"]);
}

#[tokio::test(start_paused = true)]
async fn sending_in_an_existing_chat_recreates_its_removed_worktree() {
    for storage_removed in [true, false] {
        let f = Fixture::new(FakeAdapter::codex());
        let mut core = f.core();
        let checkout = managed_checkout(&mut core, f._dir.path());
        let chat = core
            .create_chat_for_first_message_in_worktree(
                "recovery-chat",
                ticketd_core::NewChat {
                    title: Some("Continue where I worked".into()),
                    harness: "codex".into(),
                    execution_folder: checkout.path.to_str().unwrap().into(),
                    folder_managed: false,
                    links: vec![],
                },
                ticketd_core::ChatStartPicks::default(),
                "First message",
                &[],
                checkout.id,
            )
            .unwrap();
        f.host
            .send(&chat.id, None, "First message", SendMode::Auto)
            .await
            .unwrap();
        f.wait_for_submissions(1).await;
        f.emit(EventKind::SessionIdentified {
            native_session: NativeSessionId::new("recovery-session"),
        })
        .await;
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        f.fake.lose_process().await;
        eventually(|| !core.managed_worktree_in_use(checkout.id).unwrap()).await;
        let commit = worktree_git::git(&checkout.path, &["rev-parse", "HEAD"]);
        if storage_removed {
            let preview = core.preview_managed_worktree_removal(checkout.id).unwrap();
            core.remove_managed_worktree(checkout.id, &preview.review.unwrap(), false)
                .unwrap();
        } else {
            std::fs::remove_dir_all(&checkout.path).unwrap();
        }
        assert!(!checkout.path.exists());
        assert!(core.chat_can_request_execution_folder(&chat).unwrap());

        f.host
            .send(
                &chat.id,
                None,
                "Continue in the same folder",
                SendMode::Auto,
            )
            .await
            .unwrap();
        let submitted = f.wait_for_submissions(2).await;
        assert_eq!(submitted[1].text, "Continue in the same folder");
        let opened = f.fake.opens();
        assert_eq!(opened[1].chat_id, chat.id);
        assert_eq!(
            opened[1].session,
            SessionStart::Resume(NativeSessionId::new("recovery-session"))
        );
        assert_eq!(
            opened[1].working_directory.canonicalize().unwrap(),
            checkout.path
        );
        assert_eq!(
            worktree_git::git(&checkout.path, &["rev-parse", "HEAD"]),
            commit
        );
        assert_eq!(
            worktree_git::git(&checkout.path, &["branch", "--show-current"]),
            checkout.branch
        );
        assert!(core.chat_execution_folder_available(&chat).unwrap());
    }
}

#[tokio::test(start_paused = true)]
async fn a_worktree_stop_warning_clears_when_the_harness_exits_in_the_background() {
    let f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let checkout = managed_checkout(&mut core, f._dir.path());
    core.set_chat_execution_folder(&f.chat.id, checkout.path.to_str().unwrap(), false)
        .unwrap();
    f.send("Start a sub-agent").await;
    f.emit(EventKind::SubAgentStarted(
        ticketd_chat_host::SubAgentStart {
            sub_agent: ticketd_chat_host::NativeSubAgentId::new("child"),
            run: None,
            parent: None,
            tool: None,
            started_by_person: false,
            background: true,
            native: serde_json::json!({"description": "Slow check"}),
        },
    ))
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(f.live().await.sub_agents, 1);
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "the process did not exit".to_owned(),
    });
    assert!(matches!(
        f.host.stop(&f.chat.id).await,
        Err(HostError::SubAgentNotStopped(_))
    ));
    let (view, mut subscription) = f.host.attach(&f.chat.id).await.unwrap();
    assert_eq!(view.live.activity, Activity::Idle);
    assert!(view.live.can_retry_stop);
    assert!(matches!(
        view.live.problem,
        Some(ChatProblem::CleanupUnconfirmed { .. })
    ));

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: None });
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(update) = subscription.next().await {
            if matches!(update, ChatUpdate::Live(live) if live.problem.is_none() && !live.can_retry_stop) {
                return;
            }
        }
        panic!("Chat subscription closed during cleanup");
    })
    .await
    .expect("the cleanup warning should clear without another host command");
    assert_eq!(f.host.live()[&f.chat.id].problem, None);
    assert!(!f.host.live()[&f.chat.id].can_retry_stop);
    core.claim_managed_worktree_removal(checkout.id).unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_worktree_is_protected_during_startup_idle_and_unconfirmed_exit() {
    let f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let checkout = managed_checkout(&mut core, f._dir.path());
    core.set_chat_execution_folder(&f.chat.id, checkout.path.to_str().unwrap(), false)
        .unwrap();

    let removal = core.claim_managed_worktree_removal(checkout.id).unwrap();
    assert!(f.host.resume(&f.chat.id, ResumeMode::Native).await.is_err());
    assert!(f.fake.opens().is_empty());
    drop(removal);

    let starting = f.fake.hold_next_open();
    let host = f.host.clone();
    let id = f.chat.id.clone();
    let opened = tokio::spawn(async move { host.resume(&id, ResumeMode::Native).await });
    f.fake.wait_for_open_attempts(1).await;
    assert!(core.managed_worktree_in_use(checkout.id).unwrap());
    starting.send(()).unwrap();
    opened.await.unwrap().unwrap();
    assert!(core.claim_managed_worktree_removal(checkout.id).is_err());

    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "still alive".to_owned(),
    });
    let closing = f.fake.hold_next_close();
    let mut reaped = f.fake.runtime_dropped();
    let host = f.host.clone();
    let stopped = tokio::spawn(async move { host.stop_all(StopReason::Quit).await });
    settle(&f.host).await;
    assert!(core.claim_managed_worktree_removal(checkout.id).is_err());
    closing.send(()).unwrap();
    assert_eq!(stopped.await.unwrap().len(), 1);
    assert!(core.claim_managed_worktree_removal(checkout.id).is_err());

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: None });
    tokio::time::timeout(Duration::from_secs(10), reaped.changed())
        .await
        .unwrap()
        .unwrap();
    core.claim_managed_worktree_removal(checkout.id).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn an_alias_retargeted_after_admission_does_not_change_the_runtime_folder() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let checkout = managed_checkout(&mut core, f._dir.path());
    let outside = f._dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let alias = f._dir.path().join("alias");
    std::os::unix::fs::symlink(&outside, &alias).unwrap();
    core.set_chat_execution_folder(&f.chat.id, alias.to_str().unwrap(), false)
        .unwrap();
    let path = f.path.clone();
    let retarget = checkout.path.clone();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone())],
        Some(Arc::new(move |_, _| {
            std::fs::remove_file(&alias).unwrap();
            std::os::unix::fs::symlink(&retarget, &alias).unwrap();
            Ok(None)
        })),
    )
    .unwrap();

    f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();
    assert_eq!(
        f.fake.opens()[0].working_directory,
        outside.canonicalize().unwrap()
    );
    assert!(!core.managed_worktree_in_use(checkout.id).unwrap());
}

fn managed_checkout(core: &mut Workspace, root: &std::path::Path) -> ticketd_core::ManagedWorktree {
    let source = root.join("repo");
    std::fs::create_dir(&source).unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "first",
        ],
    ] {
        worktree_git::git(&source, args);
    }
    core.create_project("Project", source.to_str().unwrap())
        .unwrap();
    core.create_managed_worktree(
        "36735a8f-02bc-4ea5-9f9b-f7bde0fb4a85".parse().unwrap(),
        &source,
        None,
        &ticketd_core::NewManagedWorktree {
            base_ref: "main".into(),
            branch: "ticketd/live".into(),
        },
    )
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn automation_protects_a_nested_working_folder_until_its_agent_exits() {
    let f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let checkout = managed_checkout(&mut core, f._dir.path());
    let nested = checkout.path.join("nested");
    std::fs::create_dir(&nested).unwrap();
    let (chat_id, unattended) = f.automation_chat_in(&nested);
    let host = f.host.clone();
    let run = tokio::spawn(async move {
        host.run_unattended(
            &chat_id,
            "Run-owned Prompt",
            unattended,
            Duration::from_secs(60),
        )
        .await
    });
    assert_eq!(f.wait_for_submissions(1).await[0].text, "Run-owned Prompt");
    assert_eq!(
        f.fake.opens()[0].working_directory.canonicalize().unwrap(),
        nested.canonicalize().unwrap()
    );
    assert!(core.claim_managed_worktree_removal(checkout.id).is_err());

    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    assert_eq!(run.await.unwrap().unwrap(), TurnEnd::Finished);
    core.claim_managed_worktree_removal(checkout.id).unwrap();
}

#[tokio::test(start_paused = true)]
async fn agent_driven_auto_links_stay_quiet_mid_session_while_ui_edits_and_resumes_refresh_context()
{
    let f = fixture_with_link_context(FakeAdapter::codex(), || Ok(()));
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;

    // 1. Freshly started session receives initial context from current chat_links.
    f.send("first").await;
    f.wait_for_submissions(1).await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    // 2. Agent-driven CLI write auto-links a Plan and notifies views, without re-injecting
    //    context on the next turn of the live session.
    {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.create_plan("Agent Plan").unwrap();
    }
    f.host.notify_changed(&f.chat.id).await.unwrap();
    f.send("second").await;
    f.wait_for_submissions(2).await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;

    // 3. Human UI link edit via host.links_changed refreshes context on the next turn.
    let human_ticket = f.core().create_ticket("Human link").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: human_ticket.id,
            },
            true,
        )
        .unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("third").await;
    f.wait_for_submissions(3).await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-3"),
        TurnOutcome::Completed,
    ))
    .await;

    // 4. Resumed native session builds context from current chat_links (including new auto-links).
    f.host.stop_all(ticketd_chat_host::StopReason::Quit).await;
    {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.create_ticket("Auto while stopped").unwrap();
    }
    f.send("fourth").await;
    f.wait_for_submissions(4).await;

    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            "linked records: 0\n\nfirst",
            "second",
            "linked records: 2\n\nthird",
            "linked records: 3\n\nfourth",
        ]
    );
}

fn fixture_with_detailed_link_context(
    fake: FakeAdapter,
) -> (Fixture, tokio::sync::mpsc::UnboundedReceiver<()>) {
    let mut f = Fixture::new(fake);
    let path = f.path.clone();
    let context_path = path.clone();
    let (read_tx, read_rx) = tokio::sync::mpsc::unbounded_channel();
    f.host = ChatHost::with_context(
        warm_opener(&path),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |chat_id, _| {
            let result = {
                let core = Workspace::open(&context_path).map_err(|error| error.to_string())?;
                let chat = core.chat(chat_id).map_err(|error| error.to_string())?;
                let mut ids: Vec<String> = chat.links.into_iter().map(|link| link.id).collect();
                ids.sort();
                if ids.is_empty() {
                    None
                } else {
                    Some(format!("linked ids: {}", ids.join(",")))
                }
            };
            let _ = read_tx.send(());
            Ok(result)
        })),
    )
    .unwrap();
    (f, read_rx)
}

#[tokio::test]
async fn agent_unlink_syncs_live_link_context_so_later_ui_relink_reinjects() {
    let (f, mut reads) = fixture_with_detailed_link_context(FakeAdapter::codex());
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;
    let t1 = f.core().create_ticket("Ticket One").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();

    // 1. Live session starts with [T-1].
    f.send("first").await;
    f.wait_for_submissions(1).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.wait_for_context_record().await;

    // 2. Agent unlinks T-1 via CLI and notifies views (`Command::Changed`), staying quiet.
    {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.cli_chat_unlink(
            &f.chat.id,
            None,
            ticketd_core::ChatLinkTarget::Ticket(t1.reference.clone()),
        )
        .unwrap();
    }
    f.host.notify_changed(&f.chat.id).await.unwrap();

    f.send("quiet after unlink").await;
    f.wait_for_submissions(2).await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;

    // 3. Human manually re-links T-1 in UI; next turn must receive refreshed [T-1] context.
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("after ui relink").await;
    f.wait_for_submissions(3).await;
    reads.recv().await.unwrap();
    f.emit(turn_ended(
        NativeTurnId::new("turn-3"),
        TurnOutcome::Completed,
    ))
    .await;

    // 4. Human unlinks the last link (Ok(None)), then re-links T-1; context must re-inject again.
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            false,
        )
        .unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("after ui unlink").await;
    f.wait_for_submissions(4).await;
    reads.recv().await.unwrap();
    f.emit(turn_ended(
        NativeTurnId::new("turn-4"),
        TurnOutcome::Completed,
    ))
    .await;

    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("after ui unlink then relink").await;
    f.wait_for_submissions(5).await;

    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            format!("linked ids: {}\n\nfirst", t1.id),
            "quiet after unlink".to_owned(),
            format!("linked ids: {}\n\nafter ui relink", t1.id),
            "after ui unlink".to_owned(),
            format!("linked ids: {}\n\nafter ui unlink then relink", t1.id),
        ]
    );
}

#[tokio::test]
async fn agent_autolink_syncs_live_link_context_so_later_ui_unlink_refreshes() {
    let (f, mut reads) = fixture_with_detailed_link_context(FakeAdapter::codex());
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;
    let t1 = f.core().create_ticket("Ticket One").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();

    // 1. Live session starts with [T-1].
    f.send("first").await;
    f.wait_for_submissions(1).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    // 2. Agent auto-links T-2 via CLI write and notifies views (`Command::Changed`).
    let t2 = {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.create_ticket("Ticket Two").unwrap()
    };
    f.host.notify_changed(&f.chat.id).await.unwrap();

    // 3. Human unlinks T-2 in UI; next turn must receive refreshed [T-1] context.
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t2.id,
            },
            false,
        )
        .unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("after ui unlink t2").await;
    f.wait_for_submissions(2).await;

    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            format!("linked ids: {}\n\nfirst", t1.id),
            format!("linked ids: {}\n\nafter ui unlink t2", t1.id),
        ]
    );
}

#[tokio::test]
async fn silent_read_after_human_link_write_before_links_changed_still_delivers() {
    let (f, mut reads) = fixture_with_detailed_link_context(FakeAdapter::codex());
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;
    let t1 = f.core().create_ticket("Ticket One").unwrap();
    let t2 = f.core().create_ticket("Ticket Two").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();

    // 1. Live session starts with [T-1].
    f.send("first").await;
    f.wait_for_submissions(1).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    // 2. Human adds T-2 in SQLite, then an unrelated notify_changed arrives before LinksChanged.
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t2.id.clone(),
            },
            true,
        )
        .unwrap();
    f.host.notify_changed(&f.chat.id).await.unwrap();

    // 3. Human calls links_changed; next turn must still deliver [T-1, T-2].
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("after delayed links_changed").await;
    f.wait_for_submissions(2).await;

    let mut expected_ids = [t1.id.clone(), t2.id];
    expected_ids.sort();
    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            format!("linked ids: {}\n\nfirst", t1.id),
            format!(
                "linked ids: {}\n\nafter delayed links_changed",
                expected_ids.join(",")
            ),
        ]
    );
}

#[tokio::test]
async fn agent_unlink_then_human_relink_with_changed_before_links_changed_still_reinjects() {
    let (f, mut reads) = fixture_with_detailed_link_context(FakeAdapter::codex());
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;
    let t1 = f.core().create_ticket("Ticket One").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();

    // 1. Live session starts with [T-1].
    f.send("first").await;
    f.wait_for_submissions(1).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    // 2. Agent unlinks T-1 and notifies views (`notify_changed`).
    {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.cli_chat_unlink(
            &f.chat.id,
            None,
            ticketd_core::ChatLinkTarget::Ticket(t1.reference.clone()),
        )
        .unwrap();
    }
    f.host.notify_changed(&f.chat.id).await.unwrap();

    // 3. Human re-links T-1 in UI and another notify_changed runs before links_changed.
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();
    f.host.notify_changed(&f.chat.id).await.unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();

    f.send("after relink").await;
    f.wait_for_submissions(2).await;

    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            format!("linked ids: {}\n\nfirst", t1.id),
            format!("linked ids: {}\n\nafter relink", t1.id),
        ]
    );
}

#[tokio::test]
async fn agent_cli_unlink_then_human_relink_without_notify_changed_reinjects() {
    let (f, mut reads) = fixture_with_detailed_link_context(FakeAdapter::codex());
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;
    let t1 = f.core().create_ticket("Ticket One").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();

    // 1. Live session starts with [T-1].
    f.send("first").await;
    f.wait_for_submissions(1).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;

    // 2. Agent unlinks T-1 via CLI subprocess without notifying the host; session stays quiet.
    {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.cli_chat_unlink(
            &f.chat.id,
            None,
            ticketd_core::ChatLinkTarget::Ticket(t1.reference.clone()),
        )
        .unwrap();
    }
    f.send("quiet after cli unlink").await;
    f.wait_for_submissions(2).await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;

    // 3. Human re-links T-1 in UI (host.links_changed, still no notify_changed); next turn re-injects [T-1].
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();
    f.host.links_changed(&f.chat.id).await.unwrap();
    f.send("after human relink").await;
    f.wait_for_submissions(3).await;
    reads.recv().await.unwrap();
    f.emit(turn_ended(
        NativeTurnId::new("turn-3"),
        TurnOutcome::Completed,
    ))
    .await;

    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            format!("linked ids: {}\n\nfirst", t1.id),
            "quiet after cli unlink".to_owned(),
            format!("linked ids: {}\n\nafter human relink", t1.id),
        ]
    );
}

#[tokio::test]
async fn agent_cli_unlink_then_stop_and_human_relink_reinjects_on_native_resume() {
    let (f, mut reads) = fixture_with_detailed_link_context(FakeAdapter::codex());
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;
    let t1 = f.core().create_ticket("Ticket One").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();

    // 1. Turn 1 starts with [T-1] and records the native session + context tool record.
    f.send("first").await;
    f.wait_for_submissions(1).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    f.wait_for_context_record().await;

    // 2. Agent unlinks T-1 via CLI without notify_changed, then the Chat stops.
    {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.cli_chat_unlink(
            &f.chat.id,
            None,
            ticketd_core::ChatLinkTarget::Ticket(t1.reference.clone()),
        )
        .unwrap();
    }
    f.host.stop_all(StopReason::Quit).await;

    // 3. Human re-links T-1 while stopped; NativeResume must re-inject [T-1].
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();
    f.send("after resume").await;
    f.wait_for_submissions(2).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;

    // 4. Stop again with no further link changes; subsequent NativeResume must not duplicate context.
    f.host.stop_all(StopReason::Quit).await;
    f.send("after second resume").await;
    f.wait_for_submissions(3).await;
    reads.recv().await.unwrap();
    f.emit(turn_ended(
        NativeTurnId::new("turn-3"),
        TurnOutcome::Completed,
    ))
    .await;

    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            format!("linked ids: {}\n\nfirst", t1.id),
            format!("linked ids: {}\n\nafter resume", t1.id),
            "after second resume".to_owned(),
        ]
    );
}

#[tokio::test]
async fn agent_cli_unlink_before_context_record_drains_still_reinjects_on_native_resume() {
    let mut f = Fixture::new(FakeAdapter::codex());
    let path = f.path.clone();
    let context_path = path.clone();
    let drain_blocked = Arc::new(AtomicBool::new(false));
    let gate = drain_blocked.clone();
    let (read_tx, mut reads) = tokio::sync::mpsc::unbounded_channel();
    let warm = warm_opener(&path);
    f.host = ChatHost::with_context(
        Arc::new(move || {
            if gate.load(Ordering::SeqCst) {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    None,
                )
                .into());
            }
            warm()
        }),
        vec![Arc::new(f.fake.clone()) as Arc<dyn HarnessAdapter>],
        Some(Arc::new(move |chat_id, _| {
            let result = {
                let core = Workspace::open(&context_path).map_err(|error| error.to_string())?;
                let chat = core.chat(chat_id).map_err(|error| error.to_string())?;
                let mut ids: Vec<String> = chat.links.into_iter().map(|link| link.id).collect();
                ids.sort();
                if ids.is_empty() {
                    None
                } else {
                    Some(format!("linked ids: {}", ids.join(",")))
                }
            };
            let _ = read_tx.send(());
            Ok(result)
        })),
    )
    .unwrap();
    let _subscription = f.host.attach(&f.chat.id).await.unwrap().1;
    let t1 = f.core().create_ticket("Ticket One").unwrap();
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();

    // 1. Start Turn 1, then block the host's Workspace checkout before the harness
    //    confirms Turn 1 so its context tool record stays pending in the local journal.
    let release_submit = f.fake.hold_next_submit();
    f.send("first").await;
    f.wait_for_submissions(1).await;
    reads.recv().await.unwrap();
    drain_blocked.store(true, Ordering::SeqCst);
    release_submit.send(SubmitReply::Acknowledge).unwrap();
    eventually(|| f.host.live()[&f.chat.id].saving).await;
    f.emit_without_waiting_for_save(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit_without_waiting_for_save(turn_ended(turn_1(), TurnOutcome::Completed))
        .await;
    eventually(|| f.host.live()[&f.chat.id].activity == Activity::Idle).await;

    // 2. Agent unlinks T-1 via CLI while Turn 1's context tool record is still undrained,
    //    then unblock so the context record drains with a higher chat_changes sequence.
    {
        let mut cli = f.core();
        cli.act_for_chat(&f.chat.id).unwrap();
        cli.cli_chat_unlink(
            &f.chat.id,
            None,
            ticketd_core::ChatLinkTarget::Ticket(t1.reference.clone()),
        )
        .unwrap();
    }
    let silent_seq = f.core().chat_silent_link_change_seq(&f.chat.id).unwrap();
    drain_blocked.store(false, Ordering::SeqCst);
    f.host.stop_all(StopReason::Quit).await;
    let (_, context_position) = f
        .core()
        .chat_latest_tool_input_with_position(&f.chat.id, CONTEXT_RECORD_NAME)
        .unwrap()
        .expect("Turn 1 context record should have drained during stop_all");
    assert!(
        context_position > silent_seq,
        "test setup requires context tool position ({context_position}) > silent_link_change_seq ({silent_seq})"
    );

    // 3. Human re-links T-1 while stopped; NativeResume must still re-inject [T-1].
    f.core()
        .set_chat_link(
            &f.chat.id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: t1.id.clone(),
            },
            true,
        )
        .unwrap();
    f.send("after resume").await;
    f.wait_for_submissions(2).await;
    reads.recv().await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("session-1"),
    })
    .await;
    f.emit(turn_ended(
        NativeTurnId::new("turn-2"),
        TurnOutcome::Completed,
    ))
    .await;

    // 4. Stop again with no further link changes; subsequent NativeResume must not duplicate context.
    f.host.stop_all(StopReason::Quit).await;
    f.send("after second resume").await;
    f.wait_for_submissions(3).await;
    reads.recv().await.unwrap();
    f.emit(turn_ended(
        NativeTurnId::new("turn-3"),
        TurnOutcome::Completed,
    ))
    .await;

    let texts: Vec<String> = f.submits().into_iter().map(|s| s.text).collect();
    assert_eq!(
        texts,
        [
            format!("linked ids: {}\n\nfirst", t1.id),
            format!("linked ids: {}\n\nafter resume", t1.id),
            "after second resume".to_owned(),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn replaying_a_saved_queue_edit_returns_its_receipt_during_storage_failure() {
    let mut f = Fixture::new(FakeAdapter::codex());
    f.host = chat_host_with_durable_pending_bytes(
        workspace_opener(&f.path, &f.storage_up),
        vec![Arc::new(f.fake.clone())],
        2048,
    )
    .unwrap();
    f.send("first").await;
    let queued = f.queue("Original queued text").await;
    f.host
        .prepare_queue_edit(&f.chat.id, &queued.id)
        .await
        .unwrap();
    f.host
        .confirm_queue_edit(&f.chat.id, &queued.id, "edit")
        .await
        .unwrap();
    let saved = f
        .host
        .send_replacing(
            &f.chat.id,
            Some("edit-cmd"),
            "Edited queued text",
            SendMode::Queue,
            Vec::new(),
            vec![queued.id.clone()],
        )
        .await
        .unwrap();

    // Fail shared journal admission so storage recovery inside Command::Send fails for new writes.
    f.emit(EventKind::TextDelta {
        turn: turn_1(),
        item: NativeItemId::new("big"),
        text: "x".repeat(4096),
    })
    .await;
    eventually(|| {
        matches!(
            f.host
                .live()
                .get(&f.chat.id)
                .and_then(|live| live.problem.as_ref()),
            Some(ChatProblem::StorageFailed { .. })
        )
    })
    .await;

    // Hold a sidecar read snapshot so check_writable() cannot clear the storage failure yet.
    let sidecar = f.path.with_extension("sqlite3.chat-journal.sqlite3");
    let sidecar_reader =
        rusqlite::Connection::open_with_flags(&sidecar, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    sidecar_reader
        .execute_batch("BEGIN; SELECT count(*) FROM chat_pending_journals;")
        .unwrap();

    let new_write = f
        .host
        .send(
            &f.chat.id,
            Some("fresh-cmd"),
            "Fresh write",
            SendMode::Queue,
        )
        .await;
    assert!(matches!(new_write, Err(HostError::StorageFailed(_))));

    // Replaying the already saved queue edit returns its receipt without hitting recovery.
    let replayed = f
        .host
        .send_replacing(
            &f.chat.id,
            Some("edit-cmd"),
            "Edited queued text",
            SendMode::Queue,
            Vec::new(),
            vec![queued.id.clone()],
        )
        .await
        .unwrap();
    assert_eq!(replayed, saved);

    // Reusing the same command_id with changed content still fails with a conflict.
    let conflict = f
        .host
        .send_replacing(
            &f.chat.id,
            Some("edit-cmd"),
            "Different text",
            SendMode::Queue,
            Vec::new(),
            vec![queued.id],
        )
        .await;
    assert!(conflict.is_err());
    sidecar_reader.execute_batch("COMMIT").unwrap();
    drop(sidecar_reader);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_agent_settlement_waits_for_storage_without_holding_frames_or_stop() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("Parent works").await;
    eventually(|| {
        f.turns()
            .first()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;
    let child = ticketd_chat_host::NativeSubAgentId::new("child");
    f.emit(EventKind::SubAgentStarted(
        ticketd_chat_host::SubAgentStart {
            sub_agent: child.clone(),
            run: Some("child-run".into()),
            parent: None,
            tool: None,
            started_by_person: false,
            background: true,
            native: serde_json::json!({"description": "Worker"}),
        },
    ))
    .await;
    eventually(|| {
        f.core()
            .chat_snapshot(&f.chat.id, 50)
            .unwrap()
            .sub_agents
            .iter()
            .any(|agent| agent.native_id == "child")
    })
    .await;
    f.core()
        .begin_chat_sub_agent_input(
            &f.chat.id,
            "child",
            "child-input",
            "Check the result",
            ticketd_core::ChatSubmissionIntent::Steer,
        )
        .unwrap();

    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    f.emit_without_waiting_for_save(EventKind::SubAgentInputAccepted {
        sub_agent: child.clone(),
        submission: ticketd_chat_host::SubmissionId::new("child-input"),
        run: NativeTurnId::new("child-run"),
        launch_confirmed: true,
    })
    .await;
    f.emit_without_waiting_for_save(EventKind::SubAgentDirectInput {
        sub_agent: child,
        available: true,
    })
    .await;
    tokio::time::timeout(Duration::from_secs(2), async {
        eventually(|| {
            f.host.live()[&f.chat.id]
                .sub_agent_direct_input
                .contains("child")
        })
        .await;
        f.host.stop(&f.chat.id).await.unwrap();
        eventually(|| {
            f.fake
                .written()
                .iter()
                .any(|written| matches!(written, Written::Interrupt(_)))
        })
        .await;
    })
    .await
    .expect("the next frame and Stop should reach the live Harness before storage unblocks");

    writer.execute_batch("COMMIT").unwrap();
    eventually(|| {
        f.items().iter().any(|item| {
            matches!(item, ChatItem::Message(message)
                if message.text == "Check the result"
                    && message.native_sub_agent_run_id.as_deref() == Some("child-run"))
        })
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn direct_sub_agent_input_is_blocked_after_another_chats_storage_failure() {
    let mut f = Fixture::new(FakeAdapter::claude());
    let codex = FakeAdapter::codex();
    let second = new_chat(&mut f.core(), codex.harness().key.as_str(), f._dir.path());
    f.host = chat_host_with_durable_pending_bytes(
        workspace_opener(&f.path, &f.storage_up),
        vec![Arc::new(f.fake.clone()), Arc::new(codex.clone())],
        2048,
    )
    .unwrap();

    // Start Chat A and Chat B; enable direct sub-agent input on Chat B.
    f.send("chat A start").await;
    let first_b = f
        .host
        .send(&second.id, None, "chat B start", SendMode::Auto)
        .await
        .unwrap();
    codex.wait_for_submissions(1).await;
    codex
        .emit(EventKind::TurnStarted {
            turn: turn_1(),
            origin: None,
        })
        .await;
    codex
        .emit(EventKind::SubAgentStarted(
            ticketd_chat_host::SubAgentStart {
                sub_agent: ticketd_chat_host::NativeSubAgentId::new("child"),
                run: Some("child-run".into()),
                parent: None,
                tool: None,
                started_by_person: false,
                background: true,
                native: serde_json::json!({"description": "Worker"}),
            },
        ))
        .await;
    codex
        .emit(EventKind::SubAgentDirectInput {
            sub_agent: ticketd_chat_host::NativeSubAgentId::new("child"),
            available: true,
        })
        .await;
    eventually(|| {
        f.host
            .live()
            .get(&second.id)
            .is_some_and(|live| live.sub_agent_direct_input.contains("child"))
    })
    .await;

    // Chat A hits a shared journal admission failure; Chat B sees the shared problem too.
    f.emit(EventKind::TextDelta {
        turn: turn_1(),
        item: NativeItemId::new("big"),
        text: "x".repeat(4096),
    })
    .await;
    eventually(|| {
        matches!(
            f.host
                .live()
                .get(&second.id)
                .and_then(|live| live.problem.as_ref()),
            Some(ChatProblem::StorageFailed { .. })
        )
    })
    .await;

    let before_messages = f
        .core()
        .chat_snapshot(&second.id, 50)
        .unwrap()
        .items
        .into_iter()
        .filter(|item| matches!(item, ChatItem::Message(_)))
        .count();
    let denied = f
        .host
        .send_sub_agent(
            &second.id,
            "child",
            "Must not bypass shared storage failure",
        )
        .await;
    assert!(matches!(denied, Err(HostError::StorageFailed(_))));
    let after_messages = f
        .core()
        .chat_snapshot(&second.id, 50)
        .unwrap()
        .items
        .into_iter()
        .filter(|item| matches!(item, ChatItem::Message(_)))
        .count();
    assert_eq!(after_messages, before_messages);
    assert_eq!(first_b.text, "chat B start");
    assert!(
        codex
            .written()
            .iter()
            .all(|entry| !matches!(entry, Written::Close(_)))
    );

    // Stop still reaches the live harness, and storage recovery remains available on Chat B.
    let _ = f.host.stop(&second.id).await;
    eventually(|| {
        codex
            .written()
            .iter()
            .any(|entry| matches!(entry, Written::Interrupt(_)))
    })
    .await;
    assert!(f.host.recover_storage(&second.id).await.is_ok());
}

// ----------------------------------------------------------------------
// Background tasks: Monitoring, Done, Send, cascades and the lost-contact note
// ----------------------------------------------------------------------

mod background {
    use super::*;
    use ticketd_chat_host::attention::{self, Facts, Rank, Status};
    use ticketd_chat_host::{
        BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskStart,
        BackgroundTaskStopper as Who, BackgroundTasksSnapshot, NativeBackgroundTaskId,
        NativeSubAgentId, StopBackgroundTaskOutcome,
    };
    use ticketd_core::{BackgroundTaskState, BackgroundTaskStopper, ChatMessageNoteKind};

    fn start(task: &str, kind: BackgroundTaskKind, owner: Option<&str>) -> BackgroundTaskStart {
        BackgroundTaskStart {
            task: NativeBackgroundTaskId::new(task),
            run: None,
            kind,
            owner: owner.map(NativeSubAgentId::new),
            tool: None,
            title: Some(format!("title of {task}")),
            command: None,
            output_file: None,
        }
    }

    fn end(task: &str, outcome: BackgroundTaskOutcome) -> EventKind {
        EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
            task: NativeBackgroundTaskId::new(task),
            run: None,
            outcome,
            summary: None,
            exit_code: None,
            detail: None,
            output_file: None,
        })
    }

    async fn status(f: &Fixture) -> Status {
        let (view, _) = f.host.attach(&f.chat.id).await.unwrap();
        let last_turn = view
            .snapshot
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                ChatItem::Turn(turn) => Some(turn),
                _ => None,
            });
        let activity = match view.live.activity {
            Activity::Idle => "idle",
            Activity::Working => "working",
            Activity::WaitingForYou => "waiting",
        };
        attention::status(&Facts {
            asking: &[],
            chat: &view.snapshot.chat,
            harness: "Codex",
            live: &view.live,
            last_turn,
            uncertain: None,
            problem: None,
            failure: None,
            activity,
            opening: false,
            first_change: None,
            files_changed: None,
            last_response: None,
            stopped_sub_agents: None,
            background_tasks: &view.snapshot.background_tasks,
            handover: None,
        })
    }

    fn task(f: &Fixture, native: &str) -> ticketd_core::ChatBackgroundTask {
        f.core()
            .chat_background_task(&f.chat.id, native)
            .unwrap()
            .unwrap()
    }

    fn stops(f: &Fixture) -> Vec<String> {
        f.fake
            .written()
            .into_iter()
            .filter_map(|written| match written {
                Written::StopTask(request) => Some(request.task.0),
                _ => None,
            })
            .collect()
    }

    fn closed(f: &Fixture) -> bool {
        f.fake
            .written()
            .iter()
            .any(|written| matches!(written, Written::Close(_)))
    }

    /// A finished turn with a task running on a Codex-like harness.
    async fn running(kinds: &[(&str, BackgroundTaskKind)]) -> Fixture {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        for (task, kind) in kinds {
            f.emit(EventKind::BackgroundTaskStarted(start(task, *kind, None)))
                .await;
        }
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        f
    }

    #[tokio::test(start_paused = true)]
    async fn a_finite_task_after_a_clean_turn_is_monitoring_until_it_settles_then_done() {
        let f = running(&[("sh", BackgroundTaskKind::Command)]).await;
        let monitoring = status(&f).await;
        assert_eq!(
            (monitoring.rank, monitoring.word.as_str()),
            (Rank::Monitoring, "Monitoring")
        );
        assert_eq!(monitoring.detail.as_deref(), Some("1 background task"));
        // Never working: Send goes out as a new turn and is not queued behind the task.
        let live = f.live().await;
        assert_eq!(live.activity, Activity::Idle);
        assert_eq!(live.background_tasks, 1);

        f.emit(end("sh", BackgroundTaskOutcome::Completed)).await;
        // Monitoring is derived from the persisted task, which can lag the harness event.
        eventually(|| task(&f, "sh").state == BackgroundTaskState::Completed).await;
        assert_eq!(status(&f).await.rank, Rank::Done);
    }

    #[tokio::test(start_paused = true)]
    async fn native_recovery_leaves_a_background_terminal_running() {
        let f = running(&[("terminal", BackgroundTaskKind::Command)]).await;
        assert_eq!(f.live().await.activity, Activity::Idle);
        assert!(matches!(
            f.host.resume(&f.chat.id, ResumeMode::NativeIfIdle).await,
            Err(HostError::Working)
        ));
        assert_eq!(f.live().await.background_tasks, 1);
        assert!(stops(&f).is_empty());
        assert!(!closed(&f));

        f.host.resume(&f.chat.id, ResumeMode::Native).await.unwrap();
        assert_eq!(stops(&f), ["terminal"]);
        assert!(closed(&f));
    }

    #[tokio::test(start_paused = true)]
    async fn send_is_not_held_back_while_monitoring() {
        let f = running(&[("sh", BackgroundTaskKind::Command)]).await;
        f.send("another thing").await;
        assert_eq!(f.submits().len(), 2, "{:?}", f.queued());
        assert!(f.queued().is_empty());
        // A turn is working again: Working outranks Monitoring.
        assert_eq!(status(&f).await.rank, Rank::Working);
    }

    #[tokio::test(start_paused = true)]
    async fn changing_the_folder_leaves_background_work_running_until_queued_input_dispatches() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("start background work").await;
        f.emit(EventKind::SubAgentStarted(
            ticketd_chat_host::SubAgentStart {
                sub_agent: NativeSubAgentId::new("child"),
                run: None,
                parent: None,
                tool: None,
                started_by_person: false,
                background: true,
                native: serde_json::json!({"description": "Slow check"}),
            },
        ))
        .await;
        f.emit(EventKind::BackgroundTaskStarted(start(
            "sh",
            BackgroundTaskKind::Command,
            Some("child"),
        )))
        .await;
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        assert_eq!(f.first_ending(), Some(TurnEnding::Completed));
        let before = f.live().await;
        assert_eq!((before.sub_agents, before.background_tasks), (1, 1));

        let replacement = f._dir.path().join("replacement");
        std::fs::create_dir(&replacement).unwrap();
        f.core()
            .set_chat_execution_folder(&f.chat.id, replacement.to_str().unwrap(), false)
            .unwrap();
        f.host.notify_changed(&f.chat.id).await.unwrap();
        settle(&f.host).await;

        let after = f.live().await;
        assert_eq!((after.sub_agents, after.background_tasks), (1, 1));
        assert!(stops(&f).is_empty());
        assert!(!closed(&f));

        let closing = f.fake.hold_next_close();
        f.queue("use the recovered folder").await;
        assert_eq!(stops(&f), ["sh"]);
        assert!(closed(&f));
        assert_eq!(f.fake.opens().len(), 1);

        closing.send(()).unwrap();
        let submissions = f.wait_for_submissions(2).await;
        let opens = f.fake.opens();
        assert_eq!(opens.len(), 2);
        assert_eq!(
            opens[1].working_directory.canonicalize().unwrap(),
            replacement.canonicalize().unwrap()
        );
        assert_eq!(submissions[1].generation, opens[1].generation);
    }

    #[tokio::test(start_paused = true)]
    async fn a_monitor_or_daemon_never_holds_done_and_is_only_counted() {
        let f = running(&[
            ("watch", BackgroundTaskKind::Monitor),
            ("srv", BackgroundTaskKind::Daemon),
        ])
        .await;
        let done = status(&f).await;
        assert_eq!(done.rank, Rank::Done);
        assert_eq!(done.quiet_tasks, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_turn_outranks_monitoring_and_a_failed_task_does_not_fail_the_chat() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        f.emit(EventKind::BackgroundTaskStarted(start(
            "sh",
            BackgroundTaskKind::Command,
            None,
        )))
        .await;
        f.emit(turn_ended(
            turn_1(),
            TurnOutcome::Failed(Problem {
                kind: ProblemKind::QuotaExhausted,
                message: "limit".to_owned(),
                detail: None,
                resets_at: None,
            }),
        ))
        .await;
        // Not masked as Monitoring; a usage limit asks nothing of the person.
        let limited = status(&f).await;
        assert_eq!(
            (limited.rank, limited.word.as_str()),
            (Rank::Idle, "Usage limit reached")
        );

        let g = running(&[("sh", BackgroundTaskKind::Command)]).await;
        g.emit(end("sh", BackgroundTaskOutcome::Failed)).await;
        let done = status(&g).await;
        assert_eq!(done.rank, Rank::Done);
        assert_eq!(done.detail.as_deref(), Some("1 background task failed"));
    }

    #[tokio::test(start_paused = true)]
    async fn stop_with_only_stoppable_tasks_asks_each_and_keeps_the_harness() {
        let f = running(&[
            ("a", BackgroundTaskKind::Command),
            ("b", BackgroundTaskKind::Monitor),
        ])
        .await;
        f.host.stop(&f.chat.id).await.unwrap();
        settle(&f.host).await;
        assert_eq!(stops(&f), ["a", "b"]);
        assert!(!closed(&f));
        f.emit(end("a", BackgroundTaskOutcome::Stopped(Who::Harness)))
            .await;
        assert_eq!(
            task(&f, "a").stopped_by,
            Some(BackgroundTaskStopper::Person)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stop_during_a_turn_also_stops_the_stoppable_tasks() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        f.emit(EventKind::BackgroundTaskStarted(start(
            "a",
            BackgroundTaskKind::Command,
            None,
        )))
        .await;
        f.host.stop(&f.chat.id).await.unwrap();
        settle(&f.host).await;
        assert!(
            f.fake
                .written()
                .iter()
                .any(|written| matches!(written, Written::Interrupt(_)))
        );
        assert_eq!(stops(&f), ["a"]);
    }

    #[tokio::test(start_paused = true)]
    async fn whole_chat_stop_and_quit_preempt_an_unanswered_individual_stop() {
        for quit in [false, true] {
            let f = Fixture::new(FakeAdapter::codex());
            f.send("first").await;
            f.emit(EventKind::BackgroundTaskStarted(start(
                "held",
                BackgroundTaskKind::Command,
                None,
            )))
            .await;
            let _release = f.fake.hold_next_stop_task();
            let individual = f.host.stop_background_task(&f.chat.id, "held");
            let whole_chat = async {
                eventually(|| stops(&f) == ["held"]).await;
                tokio::time::timeout(Duration::from_secs(3), async {
                    if quit {
                        f.fake.script_interrupt(InterruptOutcome::Unconfirmed);
                        assert!(f.host.quit().await.is_empty());
                        assert!(closed(&f));
                    } else {
                        f.host.stop(&f.chat.id).await.unwrap();
                        eventually(|| {
                            f.fake
                                .written()
                                .iter()
                                .any(|written| matches!(written, Written::Interrupt(_)))
                        })
                        .await;
                    }
                })
                .await
                .expect("whole-Chat control preempts the individual request");
            };
            let (result, ()) = tokio::join!(individual, whole_chat);
            assert!(matches!(result, Err(HostError::BackgroundTaskUnconfirmed)));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_task_stop_during_a_turn_is_asked_again_by_the_next_stop() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        f.emit(EventKind::BackgroundTaskStarted(start(
            "a",
            BackgroundTaskKind::Command,
            None,
        )))
        .await;
        f.fake.script_stop_task(StopBackgroundTaskOutcome::Refused {
            reason: "no".to_owned(),
        });
        f.host.stop(&f.chat.id).await.unwrap();
        settle(&f.host).await;
        assert_eq!(stops(&f), ["a"]);
        f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
        settle(&f.host).await;
        // The refused task is not left marked as asked: Stop on the quiet Chat asks again.
        f.host.stop(&f.chat.id).await.unwrap();
        settle(&f.host).await;
        assert_eq!(stops(&f), ["a", "a"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_task_promoted_as_an_interrupted_turn_ends_is_stopped_by_chat_stop() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        f.host.stop(&f.chat.id).await.unwrap();
        settle(&f.host).await;
        assert!(stops(&f).is_empty());
        // The turn's end promotes what it left running, said before the end itself.
        f.emit(EventKind::BackgroundTaskStarted(start(
            "b",
            BackgroundTaskKind::Command,
            None,
        )))
        .await;
        f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
        settle(&f.host).await;
        assert_eq!(stops(&f), ["b"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_task_promoted_as_the_turn_ends_during_shutdown_is_stopped_before_the_harness_closes()
    {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        let quitting = f.host.quit();
        let promoting = async {
            settle(&f.host).await;
            f.emit(EventKind::BackgroundTaskStarted(start(
                "b",
                BackgroundTaskKind::Command,
                None,
            )))
            .await;
            f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
        };
        tokio::join!(quitting, promoting);
        settle(&f.host).await;
        assert_eq!(stops(&f), ["b"]);
        let written = f.fake.written();
        let stopped = written
            .iter()
            .position(|written| matches!(written, Written::StopTask(_)))
            .unwrap();
        let closed = written
            .iter()
            .position(|written| matches!(written, Written::Close(_)))
            .unwrap();
        assert!(stopped < closed);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_closes_the_harness_when_a_task_cannot_be_stopped_alone() {
        let antigravity = FakeAdapter::new(
            &ticketd_core::harnesses::ANTIGRAVITY,
            Capabilities {
                steering: Capability::Unknown {
                    reason: "fake".to_owned(),
                },
            },
        );
        let f = Fixture::new(antigravity);
        f.send("first").await;
        f.emit(EventKind::BackgroundTaskStarted(start(
            "a",
            BackgroundTaskKind::Command,
            None,
        )))
        .await;
        f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        f.host.stop(&f.chat.id).await.unwrap();
        settle(&f.host).await;
        assert!(stops(&f).is_empty());
        assert!(closed(&f));
        let stored = task(&f, "a");
        assert_eq!(stored.state, BackgroundTaskState::Stopped);
        assert_eq!(stored.stopped_by, Some(BackgroundTaskStopper::Person));
    }

    #[tokio::test(start_paused = true)]
    async fn trash_and_quit_stop_leftover_tasks_by_ticketd_before_closing() {
        let f = running(&[("a", BackgroundTaskKind::Command)]).await;
        f.host.trash(&f.chat.id).await.unwrap();
        settle(&f.host).await;
        assert_eq!(stops(&f), ["a"]);
        let stored = task(&f, "a");
        assert_eq!(stored.state, BackgroundTaskState::Stopped);
        assert_eq!(stored.stopped_by, Some(BackgroundTaskStopper::Ticketd));
        assert_eq!(stored.stop_reason.as_deref(), Some("trashed"));

        let g = running(&[("a", BackgroundTaskKind::Command)]).await;
        g.host.quit().await;
        settle(&g.host).await;
        let stored = task(&g, "a");
        assert_eq!(stored.state, BackgroundTaskState::Stopped);
        assert_eq!(stored.stop_reason.as_deref(), Some("quit"));
    }

    #[tokio::test(start_paused = true)]
    async fn an_unattended_run_ending_stops_leftover_tasks() {
        let f = Fixture::new(FakeAdapter::codex());
        f.host.stop_all(StopReason::RunEnded).await;
        // Nothing runs yet: the same path for a running Chat is Trash/Quit above.
        let g = running(&[("a", BackgroundTaskKind::Command)]).await;
        g.host.stop_all(StopReason::RunEnded).await;
        settle(&g.host).await;
        assert_eq!(task(&g, "a").stop_reason.as_deref(), Some("run_ended"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_snapshot_settles_what_it_stops_listing_only_after_the_grace_window() {
        let f = running(&[
            ("a", BackgroundTaskKind::Command),
            ("b", BackgroundTaskKind::Command),
        ])
        .await;
        f.emit(EventKind::BackgroundTasksSnapshot(
            BackgroundTasksSnapshot {
                running: vec![start("b", BackgroundTaskKind::Command, None)],
            },
        ))
        .await;
        assert_eq!(task(&f, "a").state, BackgroundTaskState::Running);
        // Its own end arrives inside the window and keeps its real outcome.
        f.emit(end("a", BackgroundTaskOutcome::Failed)).await;
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(task(&f, "a").state, BackgroundTaskState::Failed);
        // Absent from the snapshot for the whole window and never ended: settled.
        f.emit(EventKind::BackgroundTasksSnapshot(
            BackgroundTasksSnapshot {
                running: Vec::new(),
            },
        ))
        .await;
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(task(&f, "b").state, BackgroundTaskState::Completed);
        // A snapshot may add one never seen.
        f.emit(EventKind::BackgroundTasksSnapshot(
            BackgroundTasksSnapshot {
                running: vec![start("c", BackgroundTaskKind::Workflow, None)],
            },
        ))
        .await;
        assert_eq!(task(&f, "c").state, BackgroundTaskState::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stale_snapshot_does_not_revive_a_task_that_already_ended() {
        let f = running(&[("a", BackgroundTaskKind::Command)]).await;
        f.emit(end("a", BackgroundTaskOutcome::Failed)).await;
        // An in-flight list reply, taken before the end, still names it.
        f.emit(EventKind::BackgroundTasksSnapshot(
            BackgroundTasksSnapshot {
                running: vec![start("a", BackgroundTaskKind::Command, None)],
            },
        ))
        .await;
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(task(&f, "a").state, BackgroundTaskState::Failed);
        assert_eq!(f.live().await.background_tasks, 0);
        // The harness really starting it again (a started frame) still runs it.
        f.emit(EventKind::BackgroundTaskStarted(start(
            "a",
            BackgroundTaskKind::Command,
            None,
        )))
        .await;
        assert_eq!(task(&f, "a").state, BackgroundTaskState::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn a_frame_of_an_older_run_cannot_change_a_newer_one() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        let mut first = start("a", BackgroundTaskKind::Command, None);
        first.run = Some("r1".to_owned());
        f.emit(EventKind::BackgroundTaskStarted(first.clone()))
            .await;
        f.emit(end("a", BackgroundTaskOutcome::Completed)).await;
        let mut second = first;
        second.run = Some("r2".to_owned());
        f.emit(EventKind::BackgroundTaskStarted(second)).await;
        assert_eq!(task(&f, "a").state, BackgroundTaskState::Running);
        // A late end of run r1 is dropped.
        f.emit(EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
            task: NativeBackgroundTaskId::new("a"),
            run: Some("r1".to_owned()),
            outcome: BackgroundTaskOutcome::Failed,
            summary: None,
            exit_code: None,
            detail: None,
            output_file: None,
        }))
        .await;
        assert_eq!(task(&f, "a").state, BackgroundTaskState::Running);
        assert_eq!(f.live().await.background_tasks, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn output_is_kept_in_order_and_bounded() {
        let f = running(&[("a", BackgroundTaskKind::Command)]).await;
        for text in ["one\n", "two\n"] {
            f.emit(EventKind::BackgroundTaskOutputDelta(
                ticketd_chat_host::BackgroundTaskOutputDelta {
                    task: NativeBackgroundTaskId::new("a"),
                    run: None,
                    text: text.to_owned(),
                },
            ))
            .await;
        }
        tokio::time::sleep(TEXT_CHECKPOINT_INTERVAL * 2).await;
        assert_eq!(task(&f, "a").output_preview, "one\ntwo\n");
    }

    #[tokio::test(start_paused = true)]
    async fn tasks_left_running_by_a_lost_process_are_told_with_the_next_message_and_repeat_on_resend()
     {
        let f = running(&[("a", BackgroundTaskKind::Command)]).await;
        f.fake.lose_process().await;
        settle(&f.host).await;
        assert_eq!(task(&f, "a").state, BackgroundTaskState::Lost);

        let message = f.send("are you there?").await;
        let stored = f.message(&message.id);
        let note = stored.note.expect("the message carries a note");
        assert_eq!(note.kind, ChatMessageNoteKind::LostBackgroundTasks);
        assert_eq!(note.background_tasks, ["a"]);
        assert!(note.text.contains("title of a"), "{}", note.text);
        let sent = f.submits();
        assert!(
            sent.last().unwrap().text.contains(&note.text),
            "{:?}",
            sent.last()
        );
        assert!(
            f.core()
                .chat_background_restart_notice(&f.chat.id)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_one_sub_agent_stops_the_stoppable_tasks_it_owns_and_no_others() {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("first").await;
        f.emit(EventKind::SubAgentStarted(
            ticketd_chat_host::SubAgentStart {
                sub_agent: NativeSubAgentId::new("child"),
                run: None,
                parent: None,
                tool: None,
                started_by_person: false,
                background: true,
                native: serde_json::json!({"description": "Slow check"}),
            },
        ))
        .await;
        for (task, owner) in [("mine", Some("child")), ("main", None)] {
            f.emit(EventKind::BackgroundTaskStarted(start(
                task,
                BackgroundTaskKind::Command,
                owner,
            )))
            .await;
        }
        f.host.stop_sub_agent(&f.chat.id, "child").await.unwrap();
        settle(&f.host).await;
        assert_eq!(stops(&f), ["mine"]);
    }
}

#[tokio::test(start_paused = true)]
async fn an_automatic_follow_up_steers_while_a_queued_one_waits() {
    for auto in [false, true] {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("open").await;
        if auto {
            f.send("Follow-up").await;
        } else {
            f.queue("Follow-up").await;
        }
        settle(&f.host).await;
        let sent = f.submits();
        let parked = f.queued();
        if auto {
            assert_eq!(sent.len(), 2);
            assert!(matches!(sent[1].kind, SubmissionKind::Steer { .. }));
            assert!(parked.is_empty());
        } else {
            assert_eq!(sent.len(), 1);
            assert_eq!(parked, ["Follow-up"]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_steer_lost_in_either_order_is_uncertain_with_one_notice() {
    let mut notice_counts = Vec::new();
    for first in ["loss event first", "submit result first"] {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("initial").await;
        let reply = f.fake.hold_next_submit();
        let follow = f.send("pending follow-up").await;
        assert_eq!(f.submits().len(), 2);
        assert!(matches!(f.submits()[1].kind, SubmissionKind::Steer { .. }));
        if first == "loss event first" {
            f.fake.lose_process().await;
            settle(&f.host).await;
            let _ = reply.send(SubmitReply::Timeout);
        } else {
            reply.send(SubmitReply::ReportLossBeforeEvent).unwrap();
            settle(&f.host).await;
            f.fake.lose_process().await;
        }
        settle(&f.host).await;
        tokio::time::sleep(Duration::from_secs(3600)).await;
        let saved = f.message(&follow.id);
        let shown = notices(&f);
        let n = shown
            .iter()
            .filter(|n| n.contains("pending follow-up") && n.contains("may not have reached"))
            .count();
        let pending = saved.awaits_decision();
        assert_eq!(saved.attempts.len(), 1);
        assert!(pending);
        assert_eq!(saved.attempts[0].delivery, ChatDelivery::Uncertain);
        assert_eq!(f.submits().len(), 2);
        assert!(f.queued().is_empty());
        notice_counts.push(n);
    }
    assert_eq!(
        notice_counts,
        [1, 1],
        "the same uncertainty notice for either order"
    );
}

#[tokio::test(start_paused = true)]
async fn a_turn_receipt_confirms_only_the_steer_it_names() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("open").await;
    f.fake.script_submit(SubmitReply::Timeout);
    let confirmed = f.send("confirmed follow-up").await;
    f.fake.script_submit(SubmitReply::Timeout);
    let unknown = f.send("pending follow-up").await;
    let sent = f.wait_for_submissions(3).await;
    assert!(matches!(sent[1].kind, SubmissionKind::Steer { .. }));
    assert!(matches!(sent[2].kind, SubmissionKind::Steer { .. }));
    f.emit(EventKind::TurnEnded {
        turn: turn_1(),
        outcome: TurnOutcome::Completed,
        submissions: vec![sent[1].submission.clone()],
    })
    .await;
    settle(&f.host).await;
    let first = f.message(&confirmed.id);
    let second = f.message(&unknown.id);
    let shown = notices(&f);
    assert!(first.attempts[0].received() && !first.awaits_decision());
    assert!(second.awaits_decision());
    assert_eq!(f.submits().len(), 3);
    assert!(f.queued().is_empty());
    assert_eq!(shown.len(), 1);
    assert!(shown[0].contains("pending follow-up"));
}

#[tokio::test(start_paused = true)]
async fn a_steer_lost_with_the_process_has_its_notice_in_every_event_order() {
    let mut distribution = [0_usize; 2];
    for _ in 0..16 {
        let f = Fixture::new(FakeAdapter::codex());
        f.send("initial").await;
        f.fake.script_submit(SubmitReply::LoseProcess);
        let follow = f.send("pending follow-up").await;
        settle(&f.host).await;
        tokio::time::sleep(Duration::from_secs(3600)).await;
        let saved = f.message(&follow.id);
        let shown = notices(&f);
        let specific = shown
            .iter()
            .filter(|n| n.contains("pending follow-up") && n.contains("may not have reached"))
            .count();
        assert_eq!(saved.attempts.len(), 1);
        assert!(saved.awaits_decision());
        assert_eq!(saved.attempts[0].delivery, ChatDelivery::Uncertain);
        assert_eq!(f.submits().len(), 2);
        assert!(f.queued().is_empty());
        assert!(specific <= 1);
        distribution[specific] += 1;
    }
    assert_eq!(
        distribution,
        [0, 16],
        "every uncertain Steer has a matching notice"
    );
}

#[tokio::test(start_paused = true)]
async fn an_uncertain_steer_survives_a_restart_without_a_resend() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("initial").await;
    let reply = f.fake.hold_next_submit();
    let follow = f.send("pending follow-up").await;
    reply.send(SubmitReply::ReportLossBeforeEvent).unwrap();
    settle(&f.host).await;
    f.fake.lose_process().await;
    settle(&f.host).await;
    let written = f.fake.written();

    let restarted = start_durable_host(&f.path, &f.storage_up, &f.fake);
    let (_view, _subscription) = restarted.attach(&f.chat.id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    let saved = f.message(&follow.id);
    assert_eq!(saved.attempts.len(), 1);
    assert_eq!(saved.attempts[0].delivery, ChatDelivery::Uncertain);
    assert!(saved.awaits_decision());
    assert_eq!(f.fake.written(), written, "nothing was written again");
    assert_eq!(f.submits().len(), 2);
    assert!(f.queued().is_empty());
    let named = notices(&f)
        .iter()
        .filter(|n| n.contains("pending follow-up"))
        .count();
    assert_eq!(named, 1);
}

#[tokio::test(start_paused = true)]
async fn a_late_loss_result_settles_the_steer_once_even_after_a_stop() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("initial").await;
    let reply = f.fake.hold_next_submit();
    let follow = f.send("pending follow-up").await;
    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    f.emit(turn_ended(turn_1(), TurnOutcome::Interrupted)).await;
    settle(&f.host).await;
    reply.send(SubmitReply::ReportLossBeforeEvent).unwrap();
    settle(&f.host).await;
    // A later Stop is about whatever runs now, not about the old attempt.
    f.host.stop(&f.chat.id).await.unwrap();
    settle(&f.host).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    let saved = f.message(&follow.id);
    assert_eq!(saved.attempts.len(), 1);
    assert_eq!(saved.attempts[0].delivery, ChatDelivery::Uncertain);
    assert_eq!(f.submits().len(), 2, "the steer was not sent again");
    assert!(f.queued().is_empty());
    let named = notices(&f)
        .iter()
        .filter(|n| n.contains("pending follow-up"))
        .count();
    assert_eq!(named, 1);
}

#[tokio::test(start_paused = true)]
async fn a_home_turn_sends_the_current_profile_with_the_persons_words_once() {
    let f = Fixture::new(FakeAdapter::codex());
    let mut core = f.core();
    let agent = core
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            instructions: Some("Look for duplicate charges.".into()),
            preferences: Some("Answer in bullets.".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent;
    core.set_agent_home(&agent.id, &f.chat.id, None).unwrap();

    let first = f.send("Can a retry charge twice?").await;

    let text = f.wait_for_submissions(1).await[0].text.clone();
    assert!(
        text.contains("Agent instructions:\nLook for duplicate charges."),
        "{text}"
    );
    assert!(
        text.contains("Saved preferences:\nAnswer in bullets."),
        "{text}"
    );
    assert!(text.ends_with("\n\nCan a retry charge twice?"), "{text}");
    // The saved message stays the person's own words.
    assert_eq!(f.message(&first.id).text, "Can a retry charge twice?");

    core.update_agent(
        &agent.id,
        AgentChanges {
            preferences: Some("Answer in one sentence.".into()),
            ..AgentChanges::default()
        },
    )
    .unwrap();
    f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
    settle(&f.host).await;
    f.send("And a refund?").await;

    let text = f.wait_for_submissions(2).await[1].text.clone();
    assert!(text.contains("Answer in one sentence."), "{text}");
    assert!(!text.contains("bullets"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn an_ordinary_chat_sends_without_reading_any_agent() {
    let f = Fixture::new(FakeAdapter::codex());
    rusqlite::Connection::open(&f.path)
        .unwrap()
        .execute_batch("ALTER TABLE automation_agents RENAME TO unavailable")
        .unwrap();

    f.send("hello").await;

    assert_eq!(f.wait_for_submissions(1).await[0].text, "hello");
}

/// A step's Chat the person wrote in keeps their session open. The run that comes back
/// to it starts its own, and one that finds them busy says so.
#[tokio::test(start_paused = true)]
async fn a_numbered_prompt_takes_over_the_idle_session_the_person_left() {
    for busy in [false, true] {
        let f = Fixture::new(FakeAdapter::codex());
        let (run_chat, unattended) = f.automation_chat();
        f.send("What did you change?").await;
        f.emit(EventKind::TurnStarted {
            turn: turn_1(),
            origin: None,
        })
        .await;
        if !busy {
            f.emit(turn_ended(turn_1(), TurnOutcome::Completed)).await;
        }
        let db = rusqlite::Connection::open(&f.path).unwrap();
        db.execute(
            "UPDATE chats SET automation_run_id = NULL WHERE id = ?1",
            [&run_chat],
        )
        .unwrap();
        db.execute(
            "UPDATE chats SET automation_run_id = ?2 WHERE id = ?1",
            [&f.chat.id, &unattended.run_id],
        )
        .unwrap();

        let run = tokio::spawn({
            let host = f.host.clone();
            let chat_id = f.chat.id.clone();
            async move {
                host.run_unattended_prompt(
                    &chat_id,
                    1,
                    "Do the work",
                    unattended,
                    Duration::from_secs(60),
                    None,
                )
                .await
            }
        });
        settle(&f.host).await;

        if busy {
            let refused = run.await.unwrap();
            assert!(matches!(refused, Err(HostError::Working)), "{refused:?}");
        } else {
            assert_eq!(f.wait_for_submissions(2).await[1].text, "Do the work");
            run.abort();
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_sends_each_numbered_prompt_once_even_if_the_second_save_fails() {
    let f = Fixture::new(FakeAdapter::codex());
    let (chat_id, unattended) = f.automation_chat();
    let native_session = NativeSessionId::new("step-chat");
    let prompts = [(1, "Do the work"), (2, "Report the result")];
    let saved_prompts = || {
        f.core()
            .chat_snapshot(&chat_id, 100)
            .unwrap()
            .items
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Message(message) if message.role == ChatRole::User => Some(message.text),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (number, text) in prompts {
        let (_, _watching) = f.host.attach(&chat_id).await.unwrap();
        if number == 2 {
            let db = rusqlite::Connection::open(&f.path).unwrap();
            db.execute_batch(
                "CREATE TRIGGER reject_prompt_save BEFORE INSERT ON chat_messages
                 BEGIN SELECT RAISE(ABORT, 'prompt save interrupted'); END;",
            )
            .unwrap();
            let failed = f
                .host
                .run_unattended_prompt(
                    &chat_id,
                    number,
                    text,
                    unattended.clone(),
                    Duration::from_secs(60),
                    None,
                )
                .await;
            assert!(
                matches!(
                    failed,
                    Err(HostError::StorageFailed(ref detail))
                        if detail.contains("prompt save interrupted")
                ),
                "{failed:?}"
            );
            assert_eq!(f.submits().len(), 1);
            assert_eq!(saved_prompts(), ["Do the work"]);
            db.execute_batch("DROP TRIGGER reject_prompt_save").unwrap();
        }
        f.fake.script_submit(SubmitReply::Timeout);
        let (began, mut started) = tokio::sync::oneshot::channel();
        let run = tokio::spawn({
            let host = f.host.clone();
            let chat_id = chat_id.clone();
            let unattended = unattended.clone();
            async move {
                host.run_unattended_prompt(
                    &chat_id,
                    number,
                    text,
                    unattended,
                    Duration::from_secs(60),
                    Some(began),
                )
                .await
            }
        });
        settle(&f.host).await;
        let submits = f.submits();
        assert_eq!(submits.len(), number as usize);
        assert_eq!(submits.last().unwrap().text, text);
        if number == 1 {
            f.emit(EventKind::SessionIdentified {
                native_session: native_session.clone(),
            })
            .await;
        } else {
            assert_eq!(
                f.fake.opens()[1].session,
                SessionStart::Resume(native_session.clone())
            );
        }
        assert!(matches!(
            started.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ));
        f.emit(EventKind::TurnStarted {
            turn: turn_1(),
            origin: None,
        })
        .await;
        let turn_id = started.await.unwrap();
        assert!(matches!(
            f.core().chat_history_item(&chat_id, &turn_id).unwrap(),
            Some(ChatItem::Turn(_))
        ));
        f.emit(EventKind::TurnEnded {
            turn: turn_1(),
            outcome: TurnOutcome::Completed,
            submissions: vec![submits.last().unwrap().submission.clone()],
        })
        .await;
        assert_eq!(run.await.unwrap().unwrap(), TurnEnd::Finished);
    }
    for (number, text) in prompts {
        assert_eq!(
            f.host
                .run_unattended_prompt(
                    &chat_id,
                    number,
                    text,
                    unattended.clone(),
                    Duration::from_secs(60),
                    None,
                )
                .await
                .unwrap(),
            TurnEnd::Finished
        );
    }
    assert_eq!(f.submits().len(), 2);
    assert_eq!(saved_prompts(), ["Do the work", "Report the result"]);
}
