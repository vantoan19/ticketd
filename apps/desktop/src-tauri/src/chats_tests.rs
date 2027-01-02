//! The Chat service as the bridge commands use it, with the fake adapter as the harness
//! and a temporary workspace behind the real core. No window and no real harness.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde_json::json;
use ticketd_chat_host::{
    ApprovalDecision, Capabilities, Capability, DeliveryEvidence, EventKind, HarnessSettings,
    InteractionRequest, NativeItemId, NativeRequestId, NativeSessionId, NativeTurnId, NoticeKind,
    Problem, ProblemKind, ProviderDetail, SettingOutcome, ToolStatus, TurnOutcome,
};
use ticketd_core::{ChatDelivery, ChatSubmissionIntent};
use ticketd_test_support::chat::{FakeAdapter, SubmitReply, Written};
use ticketd_test_support::workspace::temp_workspace;

use crate::chat_view::BranchView;

use super::participation::StartTicketInput;
use super::*;
use ticketd_chat_host::conditions::ChatProblemKind;

use crate::worktree_git;

struct Fixture {
    dir: tempfile::TempDir,
    fake: FakeAdapter,
    chats: Arc<Chats>,
    storage_locked: Arc<AtomicBool>,
    storage_failed: Arc<AtomicBool>,
}

#[tokio::test]
async fn probes_a_third_registered_adapter_and_exposes_its_declared_reach() {
    use std::sync::LazyLock;
    use ticketd_core::harnesses::{CLAUDE_CODE, HarnessDescriptor, UnattendedSupport};

    static THIRD: LazyLock<HarnessDescriptor> = LazyLock::new(|| HarnessDescriptor {
        key: "fixture-harness".parse().unwrap(),
        name: "Fixture Harness",
        mark_id: "fixture-mark",
        unattended: UnattendedSupport::Unsupported {
            reason: "This fixture is for a person’s Chat.",
        },
        ..CLAUDE_CODE.clone()
    });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let third = FakeAdapter::new(
        &THIRD,
        ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unknown {
                reason: String::new(),
            },
        },
    );
    let chats = Chats::new(
        Arc::new(move || ticketd_core::WorkspaceSession::for_file(&path)?.workspace()),
        vec![
            Arc::new(FakeAdapter::claude()),
            Arc::new(FakeAdapter::codex()),
            Arc::new(third),
        ],
        Vec::new(),
        None,
    );
    let catalog = serde_json::to_value(chats.harness_catalog()).unwrap();
    let descriptor = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == "fixture-harness")
        .expect("registered fixture descriptor");
    assert_eq!(descriptor["unattended"], serde_json::Value::Null);
    let statuses = chats.harnesses().await.unwrap();
    for id in ["claude-code", "codex", "fixture-harness"] {
        assert!(
            statuses
                .iter()
                .any(|status| status.id == id && status.usable)
        );
    }
    assert!(
        statuses
            .iter()
            .any(|status| status.id == "fixture-harness" && status.mark_id == "fixture-mark")
    );
}

/// Gives spawned tasks a chance to run, advancing the clock in paused tests.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

/// Waits for an observable result from a spawned task or the storage worker.
async fn wait_until(description: &str, mut ready: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect(description);
}

pub(super) async fn wait_for_turn(workspace: &Workspace, chat_id: &str, state: ChatTurnState) {
    wait_until("the expected Turn state reaches the Workspace", || {
        workspace
            .chat_latest_turn(chat_id)
            .unwrap()
            .is_some_and(|turn| turn.state == state)
    })
    .await;
}

impl Fixture {
    async fn new() -> Self {
        Self::with_adapter(FakeAdapter::codex()).await
    }

    async fn with_adapter(fake: FakeAdapter) -> Self {
        Self::with_adapters(fake, None).await
    }

    async fn with_adapters(fake: FakeAdapter, claude: Option<FakeAdapter>) -> Self {
        let (dir, path) = temp_workspace().unwrap();
        // The desktop creates its workspace before its session opens it.
        drop(Workspace::open(&path).unwrap());
        let mut adapters: Vec<Arc<dyn HarnessAdapter>> = vec![Arc::new(fake.clone())];
        let unavailable = match claude {
            Some(claude) => {
                adapters.push(Arc::new(claude));
                Vec::new()
            }
            None => vec![(
                "claude-code",
                "Claude Code is unavailable: the bridge is missing.".to_owned(),
            )],
        };
        let storage_locked = Arc::new(AtomicBool::new(false));
        let locked = Arc::clone(&storage_locked);
        let storage_failed = Arc::new(AtomicBool::new(false));
        let failed = Arc::clone(&storage_failed);
        let chats = Chats::new(
            Arc::new(move || {
                if locked.load(Ordering::SeqCst) {
                    return Err(rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                        Some("database is locked".to_owned()),
                    )
                    .into());
                }
                if failed.load(Ordering::SeqCst) {
                    return Err(rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
                        Some("Workspace I/O failed".to_owned()),
                    )
                    .into());
                }
                ticketd_core::WorkspaceSession::for_file(&path)?.workspace()
            }),
            adapters,
            unavailable,
            None,
        );
        Self {
            dir,
            fake,
            chats,
            storage_locked,
            storage_failed,
        }
    }

    fn core(&self) -> Workspace {
        Workspace::open(self.dir.path().join("workspace.sqlite3")).unwrap()
    }

    async fn wait_for_turn(&self, chat_id: &str, state: ChatTurnState) {
        wait_for_turn(&self.core(), chat_id, state).await;
    }

    /// The Chat's problem, once a failure of this kind is saved and shown.
    async fn wait_for_problem(
        &self,
        chat_id: &str,
        kind: ChatProblemKind,
    ) -> crate::chat_view::Problem {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let (opened, _) = self.open(chat_id).await;
                if let Some(problem) = opened.snapshot.chat.problem
                    && problem.kind == kind
                {
                    return problem;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the problem reaches the view")
    }

    fn input(&self, message: &str) -> NewChatInput {
        NewChatInput {
            board: None,
            home: None,
            command_id: uuid::Uuid::new_v4().to_string(),
            harness_id: self.fake.harness().key.as_str().to_owned(),
            codex_account_id: None,
            folder: Some(self.dir.path().to_string_lossy().into_owned()),
            new_worktree: None,
            worktree_id: None,
            links: Vec::new(),
            message: message.to_owned(),
            attachments: Vec::new(),
            notes: Vec::new(),
            new_design: false,
            template_draft: None,
            model: None,
            effort: None,
            permission: None,
        }
    }

    /// A Chat created with an initial message.
    async fn chat(&self) -> String {
        let created = self.chats.create(self.input("first")).await.unwrap();
        settle().await;
        assert_eq!(created.send_error, None);
        created.chat_id
    }

    async fn open(&self, chat_id: &str) -> (Opened, Arc<Mutex<Vec<Value>>>) {
        self.open_with_history(chat_id, None, false).await
    }

    async fn open_with_history(
        &self,
        chat_id: &str,
        start: Option<i64>,
        load_earlier: bool,
    ) -> (Opened, Arc<Mutex<Vec<Value>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let opened = self.chats.open(
            chat_id,
            start,
            load_earlier,
            Arc::new(move |change| {
                // An update's items come as one array; tests read them one by one.
                let mut seen = sink.lock().unwrap();
                match change {
                    Value::Array(batch) => seen.extend(batch),
                    change => seen.push(change),
                }
                true
            }),
        );
        (opened.await.unwrap(), seen)
    }

    async fn emit(&self, kind: EventKind) {
        assert!(self.fake.emit(kind).await);
        settle().await;
    }

    // Fill the history window in one Workspace transaction. Events under test still use the adapter.
    fn append_completed_steps(&self, chat_id: &str, count: usize) {
        let mut workspace = self.core();
        let turn = workspace.chat_latest_turn(chat_id).unwrap().unwrap();
        let steps = (0..count)
            .map(|number| ChatObservation::Tool {
                tool_id: format!("{}:history-{number}", turn.id),
                turn_id: Some(turn.id.clone()),
                owner: ChatOwner::Main,
                name: "commandExecution".to_owned(),
                input: r#"{"type":"commandExecution","command":"ls"}"#.to_owned(),
                state: ChatToolState::Completed,
                output: None,
            })
            .collect();
        workspace.record_chat_observations(chat_id, steps).unwrap();
        let recent = workspace.chat_snapshot(chat_id, count).unwrap();
        assert!(recent.earlier);
        assert_eq!(recent.items.len(), count);
        assert!(
            recent
                .items
                .iter()
                .all(|item| matches!(item, ChatItem::Tool(_)))
        );
    }

    fn submitted(&self) -> Vec<String> {
        self.fake
            .written()
            .into_iter()
            .filter_map(|written| match written {
                Written::Submit(submission) => Some(submission.text),
                _ => None,
            })
            .collect()
    }
}

fn turn() -> NativeTurnId {
    NativeTurnId::new("turn-1")
}

#[tokio::test(start_paused = true)]
async fn chats_are_available_as_soon_as_the_service_is_created() {
    let f = Fixture::new().await;
    assert_eq!(f.chats.working(), 0);
    assert_eq!(close_action(f.chats.stopping(), false), CloseAction::Exit);

    f.chat().await;
    assert_eq!(f.chats.working(), 1);
    assert_eq!(f.chats.overview().unwrap().working, 1);
    assert_eq!(
        close_action(f.chats.stopping(), false),
        CloseAction::KeepRunning
    );
    assert_eq!(f.chats.list(ChatListFilter::Active).unwrap().len(), 1);
}

fn offered(id: &str, is_default: bool) -> ticketd_chat_host::SettingOption {
    ticketd_chat_host::SettingOption {
        resolved: None,
        id: id.to_owned(),
        label: id.to_uppercase(),
        description: None,
        is_default,
        permission: None,
        allowed: true,
    }
}

/// Codex as the fake lists it: two models, the second with efforts.
fn codex_options() -> ticketd_chat_host::HarnessOptions {
    ticketd_chat_host::HarnessOptions {
        model_list_error: None,
        models: vec![
            ticketd_chat_host::ModelChoice {
                model: offered("gpt-a", true),
                efforts: Vec::new(),
                runs_as: None,
            },
            ticketd_chat_host::ModelChoice {
                model: offered("gpt-b", false),
                efforts: vec![offered("low", false), offered("high", true)],
                runs_as: None,
            },
        ],
        permission: None,
    }
}

#[tokio::test(start_paused = true)]
async fn options_are_asked_once_per_version_and_say_why_when_there_are_none() {
    let f = Fixture::new().await;

    let none = f.chats.options("codex").await.unwrap();
    assert!(none.models.is_empty());
    assert!(
        none.unavailable.is_some(),
        "the picker says why it has only Default"
    );

    f.fake.set_options(codex_options());
    let listed = f.chats.options("codex").await.unwrap();
    f.chats.options("codex").await.unwrap();

    let models: Vec<_> = listed.models.iter().map(|m| m.model.id.as_str()).collect();
    assert_eq!(models, ["gpt-a", "gpt-b"]);
    // The failed probe is not remembered; the listed one is.
    assert_eq!(f.fake.options_asked(), 2);
}

#[tokio::test(start_paused = true)]
async fn harness_readiness_is_reused_until_fifteen_minutes_after_completion() {
    let f = Fixture::new().await;
    let current = || async {
        f.chats
            .harnesses()
            .await
            .unwrap()
            .into_iter()
            .find(|status| status.id == "codex")
            .unwrap()
            .status
    };
    assert_eq!(current().await, HarnessState::Ready);
    f.fake.set_inspection(Inspection::NotInstalled);
    tokio::time::advance(Duration::from_secs(14 * 60 + 59)).await;
    assert_eq!(current().await, HarnessState::Ready);
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(current().await, HarnessState::NotInstalled);
}

#[tokio::test(start_paused = true)]
async fn options_refresh_after_ttl_or_when_harness_becomes_unusable() {
    let f = Fixture::new().await;
    let installed = |login| Inspection::Installed {
        executable: PathBuf::from("harness"),
        version: Some("1.5.20".to_owned()),
        login,
        capabilities: ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unknown {
                reason: String::new(),
            },
        },
    };
    f.fake.set_inspection(installed(LoginState::SignedIn));
    f.chats.harnesses_with(true).await.unwrap();

    f.fake.set_options(codex_options());
    let initial = f.chats.options("codex").await.unwrap();
    assert_eq!(initial.models.len(), 2);
    assert_eq!(f.fake.options_asked(), 1);

    // Server-side catalog updates while the CLI version stays unchanged.
    let mut updated = codex_options();
    updated.models.push(ticketd_chat_host::ModelChoice {
        model: offered("gpt-c", false),
        efforts: Vec::new(),
        runs_as: None,
    });
    f.fake.set_options(updated);

    // Within OPTIONS_TTL, the cached list is reused.
    tokio::time::advance(ticketd_chat_host::OPTIONS_TTL - Duration::from_secs(1)).await;
    assert_eq!(f.chats.options("codex").await.unwrap().models.len(), 2);
    assert_eq!(f.fake.options_asked(), 1);

    // Once OPTIONS_TTL elapses, options are probed again even at the same version.
    tokio::time::advance(Duration::from_secs(1)).await;
    let refreshed = f.chats.options("codex").await.unwrap();
    let models: Vec<_> = refreshed
        .models
        .iter()
        .map(|m| m.model.id.as_str())
        .collect();
    assert_eq!(models, ["gpt-a", "gpt-b", "gpt-c"]);
    assert_eq!(f.fake.options_asked(), 2);

    // Becoming unusable clears the cache so returning to usable re-asks immediately.
    f.fake.set_inspection(installed(LoginState::SignedOut));
    f.chats.harnesses_with(true).await.unwrap();
    f.fake.set_inspection(installed(LoginState::SignedIn));
    f.chats.harnesses_with(true).await.unwrap();
    f.chats.options("codex").await.unwrap();
    assert_eq!(f.fake.options_asked(), 3);
}

#[tokio::test(start_paused = true)]
async fn stale_in_flight_options_probe_cannot_restore_invalidated_or_overwrite_newer_cache() {
    let f = Fixture::new().await;
    let installed = |login| Inspection::Installed {
        executable: PathBuf::from("harness"),
        version: Some("1.5.20".to_owned()),
        login,
        capabilities: ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unknown {
                reason: String::new(),
            },
        },
    };
    f.fake.set_inspection(installed(LoginState::SignedIn));
    f.chats.harnesses_with(true).await.unwrap();

    // Start a probe before sign-out and hold it open across invalidation.
    f.fake.set_options(codex_options());
    let (probing_stale, finish_stale) = f.fake.hold_next_options();
    let stale_task = {
        let chats = Arc::clone(&f.chats);
        tokio::spawn(async move { chats.options("codex").await.unwrap() })
    };
    probing_stale.await.unwrap();

    // Sign out and sign back in at the same CLI version, with updated models.
    f.fake.set_inspection(installed(LoginState::SignedOut));
    f.chats.harnesses_with(true).await.unwrap();
    f.fake.set_inspection(installed(LoginState::SignedIn));
    f.chats.harnesses_with(true).await.unwrap();

    let mut refreshed_options = codex_options();
    refreshed_options
        .models
        .push(ticketd_chat_host::ModelChoice {
            model: offered("gpt-c", false),
            efforts: Vec::new(),
            runs_as: None,
        });
    f.fake.set_options(refreshed_options);

    // Let the pre-invalidation probe finish; it must not repopulate the cache.
    finish_stale.send(()).unwrap();
    let stale_view = stale_task.await.unwrap();
    assert_eq!(stale_view.models.len(), 2);

    // Next call probes fresh instead of serving the pre-invalidation snapshot.
    let fresh = f.chats.options("codex").await.unwrap();
    let models: Vec<_> = fresh.models.iter().map(|m| m.model.id.as_str()).collect();
    assert_eq!(models, ["gpt-a", "gpt-b", "gpt-c"]);
    assert_eq!(f.fake.options_asked(), 2);

    // Now test SingleFlight coalescing and overlapping forced refresh: concurrent
    // non-forced calls share one probe, while an overlapping forced refresh runs a
    // newer probe that cannot be overwritten by the slower earlier probe.
    tokio::time::advance(ticketd_chat_host::OPTIONS_TTL).await;
    f.fake.set_options(codex_options());
    let (probing_older, finish_older) = f.fake.hold_next_options();
    let older_task = {
        let chats = Arc::clone(&f.chats);
        tokio::spawn(async move { chats.options("codex").await.unwrap() })
    };
    let joined_task = {
        let chats = Arc::clone(&f.chats);
        tokio::spawn(async move { chats.options("codex").await.unwrap() })
    };
    probing_older.await.unwrap();

    let mut newest_options = codex_options();
    newest_options.models.push(ticketd_chat_host::ModelChoice {
        model: offered("gpt-d", false),
        efforts: Vec::new(),
        runs_as: None,
    });
    f.fake.set_options(newest_options);
    let newest = f
        .chats
        .chat_options_with("codex", None, true)
        .await
        .unwrap();
    let models: Vec<_> = newest.models.iter().map(|m| m.model.id.as_str()).collect();
    assert_eq!(models, ["gpt-a", "gpt-b", "gpt-d"]);
    assert_eq!(f.fake.options_asked(), 4);

    finish_older.send(()).unwrap();
    let older = older_task.await.unwrap();
    let joined = joined_task.await.unwrap();
    assert_eq!(older.models.len(), 2);
    assert_eq!(joined.models.len(), 2);

    // The newer cached result remains in place without another probe.
    let cached = f.chats.options("codex").await.unwrap();
    let models: Vec<_> = cached.models.iter().map(|m| m.model.id.as_str()).collect();
    assert_eq!(models, ["gpt-a", "gpt-b", "gpt-d"]);
    assert_eq!(f.fake.options_asked(), 4);
}

#[tokio::test(start_paused = true)]
async fn named_account_options_route_through_harness_monitor_and_reject_unsupported_harnesses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let account_id = uuid::Uuid::new_v4();
    let options_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    struct ProfileOptionsAdapter {
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl HarnessAdapter for ProfileOptionsAdapter {
        fn harness(&self) -> Harness {
            &ticketd_core::harnesses::CODEX
        }
        fn supports_profiles(&self) -> bool {
            true
        }
        fn inspect<'a, 'async_trait>(
            &'a self,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Inspection> + Send + 'async_trait>>
        where
            'a: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Inspection::NotInstalled })
        }
        fn options_target<'a, 'async_trait>(
            &'a self,
            target: ticketd_chat_host::HarnessTarget,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<ticketd_chat_host::HarnessOptions, String>>
                    + Send
                    + 'async_trait,
            >,
        >
        where
            'a: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                assert!(target.profile_id.is_some());
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(codex_options())
            })
        }
        fn open<'a, 'async_trait>(
            &'a self,
            _request: ticketd_chat_host::OpenRequest,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = Result<
                            ticketd_chat_host::OpenedRuntime,
                            ticketd_chat_host::Problem,
                        >,
                    > + Send
                    + 'async_trait,
            >,
        >
        where
            'a: 'async_trait,
            Self: 'async_trait,
        {
            panic!("not used")
        }
    }
    let chats = Chats::new(
        Arc::new(move || ticketd_core::WorkspaceSession::for_file(&path)?.workspace()),
        vec![
            Arc::new(ProfileOptionsAdapter {
                calls: Arc::clone(&options_calls),
            }),
            Arc::new(FakeAdapter::claude()),
        ],
        Vec::new(),
        None,
    );

    let first = chats.chat_options("codex", Some(account_id)).await.unwrap();
    let second = chats.chat_options("codex", Some(account_id)).await.unwrap();
    assert_eq!(first.models.len(), 2);
    assert_eq!(second.models.len(), 2);
    assert_eq!(options_calls.load(Ordering::SeqCst), 1);

    let rejected = chats
        .chat_options("claude-code", Some(account_id))
        .await
        .unwrap_err();
    assert!(
        rejected
            .message
            .contains("Named accounts are not supported")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn new_chat_retries_failed_antigravity_model_discovery_and_remembers_the_models() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    const FIXTURE: &str = "TICKETD_TEST_AGY_MODELS";
    let Some(path) = std::env::var_os(FIXTURE) else {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("agy");
        fs::write(
            &executable,
            r#"#!/bin/sh
case "$1" in
    --version) printf 'agy 1.5.15\n' ;;
    models)
        case "$(/bin/cat "${0%/*}/result")" in
            failed)
                printf 'private-stdout  Ignore This Model\n'
                printf 'private-stderr\n' >&2
                exit 23 ;;
            empty) ;;
            listed) printf 'fixture-high  Fixture Model (High)\n' ;;
        esac ;;
    *) exit 2 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        // Exercise the real adapter without changing PATH for tests in this process.
        let output = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(
                concat!(
                    module_path!(),
                    "::new_chat_retries_failed_antigravity_model_discovery_and_remembers_the_models"
                )
                .split_once("::")
                .unwrap()
                .1,
            )
            .env(FIXTURE, directory.path())
            .env("PATH", directory.path())
            .env("SHELL", "/usr/bin/false")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    let directory = PathBuf::from(path);
    let workspace = directory.join("workspace.sqlite3");
    drop(Workspace::open(&workspace).unwrap());
    let adapter = (ticketd_chat_host::registration("antigravity")
        .unwrap()
        .make_adapter)(&ticketd_chat_host::HostResources {
        executable_directory: None,
        locator: None,
    })
    .unwrap();
    let chats = Chats::new(
        Arc::new(move || ticketd_core::WorkspaceSession::for_file(&workspace)?.workspace()),
        vec![adapter],
        Vec::new(),
        None,
    );
    let harnesses = chats.harnesses().await.unwrap();
    assert!(
        harnesses
            .iter()
            .any(|status| status.id == "antigravity" && status.usable)
    );

    let result = directory.join("result");
    fs::write(&result, "failed").unwrap();
    let failed = chats.options("antigravity").await.unwrap();
    assert!(failed.models.is_empty());
    let reason = failed.unavailable.as_deref().unwrap();
    assert!(
        reason.contains("23") && reason.contains("agy models"),
        "{reason}"
    );
    assert!(!reason.contains("private-"));
    assert!(failed.refusal(None, None, Some("full-access")).is_none());

    fs::write(&result, "empty").unwrap();
    let empty = chats.options("antigravity").await.unwrap();
    assert!(empty.models.is_empty());
    assert_eq!(
        empty.unavailable.as_deref(),
        Some("Antigravity listed no models")
    );

    fs::write(&result, "listed").unwrap();
    let listed = chats.options("antigravity").await.unwrap();
    assert_eq!(listed.unavailable, None);
    assert_eq!(listed.models[0].model.id, "fixture");
    assert_eq!(listed.models[0].efforts[0].id, "high");

    fs::write(&result, "failed").unwrap();
    assert_eq!(chats.options("antigravity").await.unwrap(), listed);
}

#[tokio::test(start_paused = true)]
async fn new_chat_starts_its_session_with_the_picks_the_harness_offered() {
    let f = Fixture::new().await;
    f.fake.set_options(codex_options());
    let picked = NewChatInput {
        model: Some("gpt-b".to_owned()),
        effort: Some("high".to_owned()),
        ..f.input("first")
    };

    f.chats.create(picked).await.unwrap();
    settle().await;

    let settings = &f.fake.opens()[0].settings;
    assert_eq!(settings.model.as_deref(), Some("gpt-b"));
    assert_eq!(settings.effort.as_deref(), Some("high"));
    // An effort the chosen model does not offer is refused before any Chat exists.
    let unoffered = NewChatInput {
        model: Some("gpt-a".to_owned()),
        effort: Some("high".to_owned()),
        ..f.input("second")
    };
    assert!(f.chats.create(unoffered).await.is_err());
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );
}

#[test]
fn closing_keeps_chats_running_only_when_some_are_working_and_quit_asks_before_stopping_them() {
    let none = Stopping::default();
    let chats = Stopping { chats: 2, runs: 0 };
    let run = Stopping { chats: 0, runs: 1 };
    assert_eq!(close_action(none, false), CloseAction::Exit);
    assert_eq!(close_action(chats, false), CloseAction::KeepRunning);
    assert_eq!(close_action(run, false), CloseAction::KeepRunning);
    assert_eq!(quit_action(none, false), QuitAction::Quit);
    assert_eq!(quit_action(chats, false), QuitAction::Confirm(chats));
    assert_eq!(quit_action(run, false), QuitAction::Confirm(run));
    assert_eq!(quit_action(chats, true), QuitAction::Quit);
}

/// L3: a run's Chat is kept out of the Chat list, so counting list rows missed every
/// run. What turning Chat off or quitting would stop counts runs that are going, each
/// once, beside the working Chats.
#[tokio::test(start_paused = true)]
async fn what_would_be_stopped_counts_runs_that_are_going_apart_from_working_chats() {
    // Each fake owns one event stream. The Automation and ordinary Chat
    // need independent runtimes to be working at the same time.
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let mut core = f.core();
    let agent = core
        .create_automation_agent(ticketd_core::AutomationAgentSettings {
            harness: ticketd_core::AgentHarness::ClaudeCode,
            ..Default::default()
        })
        .unwrap();
    let automation = core
        .create_automation(ticketd_core::AutomationDefinition {
            name: "Tidy".into(),
            trigger: Some(ticketd_core::Trigger::ByHand),
            conditions: Vec::new(),
            steps: vec![ticketd_core::Step {
                id: "agent".into(),
                action: ticketd_core::StepAction::RunAgent {
                    agent_id: Some(agent.id),
                    execution_folder: Some(f.dir.path().to_string_lossy().into_owned()),
                    on_failure: None,
                },
            }],
        })
        .unwrap();
    let queued = core.run_automation_now(&automation.id).unwrap();
    assert_eq!(
        f.chats.stopping(),
        Stopping::default(),
        "a queued run waits"
    );

    core.start_automation_runs(1).unwrap();
    // The run's agent working in its own Chat is still one run, not a Chat too.
    let ticketd_core::RunAction::RunAgent(start) =
        core.advance_automation_run(&queued.id, None).unwrap()
    else {
        panic!("the run begins with its agent");
    };
    let run_chat_id = start.chat_id;
    assert_eq!(f.chats.stopping(), Stopping { chats: 0, runs: 1 });
    let host = f.chats.automation_host().unwrap();
    let run_id = queued.id.clone();
    tokio::spawn(async move {
        let unattended = ticketd_chat_host::Unattended {
            agent: Some("fixture-agent".into()),
            run_id,
            model: None,
            tools: ticketd_core::AutomationAgentTools::default(),
            turn_limit: 5,
            for_step: false,
        };
        let _ = host
            .run_unattended(&run_chat_id, "go", unattended, Duration::from_secs(600))
            .await;
    });
    settle().await;
    assert!(
        claude
            .emit(EventKind::TurnStarted {
                turn: NativeTurnId::new("agent-turn"),
                origin: None,
            })
            .await
    );
    settle().await;
    assert_eq!(f.chats.working(), 1, "the run's agent is working");
    assert_eq!(f.chats.stopping(), Stopping { chats: 0, runs: 1 });
    assert_eq!(f.chats.overview().unwrap().working, 0, "the old count");

    f.chat().await;
    assert_eq!(f.chats.working(), 2, "both harnesses are working");
    assert_eq!(f.chats.stopping(), Stopping { chats: 1, runs: 1 });
}

#[tokio::test(start_paused = true)]
async fn a_chat_with_only_a_background_task_running_counts_for_close_and_quit() {
    let f = Fixture::new().await;
    f.chat().await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    assert_eq!(f.chats.stopping(), Stopping::default(), "an idle Chat");

    f.emit(EventKind::BackgroundTaskStarted(
        ticketd_chat_host::BackgroundTaskStart {
            task: ticketd_chat_host::NativeBackgroundTaskId::new("task-1"),
            run: None,
            kind: ticketd_core::BackgroundTaskKind::Command,
            owner: None,
            tool: None,
            title: Some("server".to_owned()),
            command: None,
            output_file: None,
        },
    ))
    .await;
    assert_eq!(f.chats.stopping(), Stopping { chats: 1, runs: 0 });
    assert_eq!(
        close_action(f.chats.stopping(), false),
        CloseAction::KeepRunning
    );
}

fn triage_on_tag(core: &mut ticketd_core::Workspace) -> ticketd_core::Automation {
    core.create_automation(ticketd_core::AutomationDefinition {
        name: "Triage".into(),
        trigger: Some(ticketd_core::Trigger::TagAdded {
            tag: "triage".into(),
        }),
        conditions: Vec::new(),
        steps: vec![ticketd_core::Step {
            id: "notify".into(),
            action: ticketd_core::StepAction::Notify {
                text: "Tagged".into(),
                opens: ticketd_core::NotifyTarget::Ticket,
                on_failure: None,
            },
        }],
    })
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn closing_keeps_ticketd_in_the_tray_while_an_automation_is_on() {
    let f = Fixture::new().await;
    let closing = || close_action(f.chats.stopping(), f.chats.automations_on());
    assert_eq!(closing(), CloseAction::Exit);

    // No Chat is working: the Automation alone keeps ticketd running.
    let mut core = f.core();
    let automation = triage_on_tag(&mut core);
    core.set_automation_enabled(&automation.id, true).unwrap();
    assert_eq!(closing(), CloseAction::KeepRunning);

    core.set_automation_enabled(&automation.id, false).unwrap();
    assert_eq!(closing(), CloseAction::Exit);
}

#[tokio::test(start_paused = true)]
async fn inbox_badges_wait_for_the_automation_to_finish_before_counting_its_review() {
    let f = Fixture::new().await;
    let mut core = f.core();
    let automation = triage_on_tag(&mut core);
    core.set_automation_enabled(&automation.id, true).unwrap();
    core.act_from_command_line().unwrap();
    let ticket = core.create_ticket("Check the draft").unwrap();
    core.add_tag(&ticket.reference, "triage").unwrap();
    core.queue_automation_runs().unwrap();
    let run = core.start_automation_runs(1).unwrap().remove(0);
    core.advance_automation_run(&run.id, None).unwrap();
    assert_eq!(today::inbox_badges(&core, &[]).unwrap(), (0, 0));
    core.change_ticket(
        &ticket.reference,
        ticketd_core::TicketPatch {
            status: Some(ticketd_core::Status::InReview),
            editing_agent: Some("Proofreader".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(today::inbox_badges(&core, &[]).unwrap(), (0, 0));
    core.advance_automation_run(&run.id, Some(ticketd_core::StepOutcome::Completed))
        .unwrap();
    assert_eq!(today::inbox_badges(&core, &[]).unwrap(), (1, 1));
}

#[test]
fn the_tray_says_what_the_hidden_chats_are_doing_now() {
    let tooltip = |working, needs_you| {
        tray_tooltip(&Overview {
            needs_you,
            working,
            ..Overview::default()
        })
    };
    assert_eq!(tooltip(2, 0), "ticketd: Chats are still working");
    // Finished while hidden: the app stays open for its results and for sync.
    assert_eq!(tooltip(0, 0), "ticketd is running in the background");
    // A Chat waiting for an approval still counts as working, but the person is needed.
    assert_eq!(tooltip(1, 1), "ticketd: 1 Chat needs you");
    assert_eq!(tooltip(0, 2), "ticketd: 2 Chats need you");
}

#[tokio::test(start_paused = true)]
async fn quit_stops_running_chats_and_nothing_is_accepted_afterwards() {
    let f = Fixture::new().await;
    let id = f.chat().await;

    assert!(f.chats.quit().await.is_empty());

    assert_eq!(f.chats.working(), 0);
    assert!(f.chats.send(&id, "more", SendMode::Auto).await.is_err());
    assert_eq!(f.submitted(), ["first"]);
}

#[tokio::test(start_paused = true)]
async fn a_chat_without_a_chosen_folder_gets_its_own_folder_beside_the_workspace() {
    let f = Fixture::new().await;
    let mut input = f.input("Plan the release\nwith details");
    input.folder = None;

    let id = f.chats.create(input).await.unwrap().chat_id;

    let chat = f.core().chat(&id).unwrap();
    let managed = format!("{}.chats", f.core().workspace_info().unwrap().path);
    assert!(chat.folder_managed);
    assert!(Path::new(&chat.execution_folder).starts_with(&managed));
    assert!(Path::new(&chat.execution_folder).is_dir());
    assert_eq!(chat.title.as_deref(), Some("Plan the release"));
    assert_eq!(f.chats.folder_use(&chat.execution_folder).unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn requests_are_checked_before_anything_is_stored() {
    let f = Fixture::new().await;
    let mut claude = f.input("first");
    claude.harness_id = "claude-code".to_owned();
    let mut missing = f.input("first");
    missing.folder = Some(f.dir.path().join("gone").to_string_lossy().into_owned());

    let refused = f.chats.create(claude).await.unwrap_err();
    assert_eq!(
        refused.message,
        "Claude Code is unavailable: the bridge is missing."
    );
    assert!(f.chats.create(missing).await.is_err());
    assert!(f.chats.create(f.input("  ")).await.is_err());
    assert!(
        f.core()
            .list_chats(ChatListFilter::Active)
            .unwrap()
            .is_empty()
    );

    let unknown_field = json!({ "command_id": "c", "harness_id": "codex", "folder": null, "links": [], "message": "m", "shell": "rm" });
    assert!(serde_json::from_value::<NewChatInput>(unknown_field).is_err());
    assert!(serde_json::from_value::<LinkRef>(json!({ "kind": "unknown", "id": "p" })).is_err());
    assert!(serde_json::from_value::<Answer>(json!({ "option_id": 1 })).is_err());
    assert!(serde_json::from_value::<HistorySelection>(json!({ "kind": "everything" })).is_err());
    // A setting is one the bridge names; anything else is refused before the host.
    assert_eq!(
        serde_json::from_value::<SettingKey>(json!("effort")).unwrap(),
        SettingKey::Effort
    );
    assert!(serde_json::from_value::<SettingKey>(json!("sandbox")).is_err());

    let statuses = f.chats.harnesses().await.unwrap();
    let status = |id: &str| statuses.iter().find(|s| s.id == id).unwrap().status;
    assert_eq!(status("claude-code"), HarnessState::Unavailable);
    assert_ne!(status("codex"), HarnessState::Unavailable);
}

#[tokio::test(start_paused = true)]
async fn a_view_follows_numbered_changes_in_ticketd_terms_and_answers_only_live_requests() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (opened, seen) = f.open(&id).await;
    assert_eq!(opened.snapshot.cursor, 0);
    assert_eq!(opened.snapshot.chat.activity, "working");
    // The turn that took the message gives its timing, which the view folds it by.
    let [
        Item::User {
            delivery: "delivered",
            text,
            turn_id: Some(took),
            steer: false,
            ..
        },
        Item::Turn {
            turn_id,
            outcome: "active",
            ended_at: None,
            ..
        },
    ] = opened.snapshot.items.as_slice()
    else {
        panic!(
            "expected the message and its turn: {:?}",
            opened.snapshot.items
        );
    };
    assert_eq!((text.as_str(), took), ("first", turn_id));
    let turn_id = turn_id.clone();

    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "Hel".to_owned(),
    })
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "Hello".to_owned(),
    })
    .await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("approval-1"),
        turn: Some(turn()),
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

    let changes = seen.lock().unwrap().clone();
    let sequences: Vec<_> = changes.iter().map(|c| c["seq"].as_u64().unwrap()).collect();
    assert_eq!(sequences, (1..=changes.len() as u64).collect::<Vec<_>>());
    let responses: Vec<_> = changes
        .iter()
        .filter(|change| change["item"]["kind"] == "response")
        .map(|change| (&change["item"]["state"], &change["item"]["text"]))
        .collect();
    assert!(
        changes
            .iter()
            .filter(|change| change["item"]["kind"] == "response")
            .all(|change| change["item"]["turn_id"] == json!(turn_id)),
        "a streamed response says which turn it belongs to"
    );
    assert_eq!(
        responses.first().unwrap(),
        &(&json!("streaming"), &json!("Hel"))
    );
    assert_eq!(
        responses.last().unwrap(),
        &(&json!("complete"), &json!("Hello"))
    );
    let request = changes
        .iter()
        .rev()
        .find(|change| change["item"]["kind"] == "request")
        .unwrap()["item"]
        .clone();
    assert_eq!(request["state"], "pending");
    assert_eq!(request["subject"], "Run cargo test");
    assert_eq!(
        request["options"],
        json!([
            { "id": "allow", "label": "Allow once", "approval_scope": "allow_once" },
            { "id": "deny", "label": "Deny", "approval_scope": "deny_once" }
        ])
    );
    let waiting = changes.iter().rev().find(|c| c["kind"] == "chat").unwrap();
    assert_eq!(waiting["chat"]["activity"], "waiting");
    let overview = f.chats.overview().unwrap();
    assert_eq!(overview.needs_you, 1);
    assert_eq!(
        overview.working, 0,
        "a Chat waiting on you is not also working"
    );

    let request_id = request["id"].as_str().unwrap();
    let not_offered = Answer::Choice {
        option_id: "allow_for_session".to_owned(),
    };
    let allow = || Answer::Choice {
        option_id: "allow".to_owned(),
    };
    let refused = f.chats.answer(&id, request_id, not_offered).await;
    assert_eq!(refused.unwrap_err().code, "failed");
    f.chats.answer(&id, request_id, allow()).await.unwrap();
    settle().await;
    let again = f.chats.answer(&id, request_id, allow()).await;
    assert_eq!(again.unwrap_err().code, "stale");
}

#[tokio::test(start_paused = true)]
async fn an_agents_rename_reaches_an_open_chat_and_the_list() {
    let f = Fixture::new().await;
    let mut core = f.core();
    let ticket = core.create_ticket("Fix the export dialog").unwrap();
    let title = format!("Work on {}: Export retry", ticket.reference);
    let created = f
        .chats
        .create(NewChatInput {
            links: vec![LinkRef {
                kind: LinkKind::Ticket,
                id: ticket.id,
            }],
            ..f.input(&format!(
                "Work on {}: Fix the export dialog",
                ticket.reference
            ))
        })
        .await
        .unwrap();
    settle().await;
    let id = &created.chat_id;
    let (opened, seen) = f.open(id).await;
    assert_eq!(opened.snapshot.chat.title, "Fix the export dialog");
    assert_eq!(
        f.chats.overview_digest().unwrap().1[0].title,
        "Fix the export dialog"
    );

    // The CLI writes through a separate connection while the harness runs the command.
    core.set_chat_title(id, Some(&title)).unwrap();
    f.emit(EventKind::ToolUpdated {
        turn: turn(),
        item: NativeItemId::new("rename"),
        title: "commandExecution".into(),
        status: ToolStatus::Succeeded,
        output: None,
        detail: None,
    })
    .await;

    {
        let updates = seen.lock().unwrap();
        let update = updates
            .iter()
            .rev()
            .find(|change| change["kind"] == "chat")
            .unwrap();
        assert_eq!(update["chat"]["title"], title);
        assert_eq!(update["chat"]["activity"], "working");
        assert_eq!(f.chats.overview_digest().unwrap().1[0].title, title);
    }

    let manual_title = "Export retry handling";
    assert!(f.chats.rename(id, " ").await.is_err());
    f.chats.rename(id, manual_title).await.unwrap();
    settle().await;

    let updates = seen.lock().unwrap();
    let update = updates
        .iter()
        .rev()
        .find(|change| change["kind"] == "chat")
        .unwrap();
    assert_eq!(update["chat"]["title"], manual_title);
    assert_eq!(update["chat"]["activity"], "working");
    assert_eq!(f.chats.overview_digest().unwrap().1[0].title, manual_title);
}

#[test]
fn a_lost_answer_has_a_distinct_bridge_failure_code() {
    let failure = ChatFailure::from(HostError::ContactLost);
    assert_eq!(
        serde_json::to_value(failure).unwrap(),
        json!({
            "code": "contact_lost",
            "message": HostError::ContactLost.to_string(),
        }),
    );
}

fn command_tool(item: &str, command: &str, status: ToolStatus) -> EventKind {
    EventKind::ToolUpdated {
        turn: turn(),
        item: NativeItemId::new(item),
        title: "commandExecution".to_owned(),
        status,
        output: None,
        detail: Some(ProviderDetail::new(
            "commandExecution",
            &json!({ "type": "commandExecution", "command": command, "status": "inProgress" })
                .to_string(),
        )),
    }
}

fn saw_saved_step(updates: &[Value], id: &str, state: &str) -> bool {
    updates.iter().any(|update| {
        let item = &update["item"];
        let step = &item["steps"][0];
        item["id"].as_str().is_some_and(|item| item.ends_with(id))
            && step["state"] == state
            && step["started_at"].is_string()
    })
}

#[tokio::test(start_paused = true)]
async fn a_decided_approval_folds_into_the_step_it_answered_and_no_other() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.emit(command_tool(
        "cmd-1",
        "rm -rf node_modules",
        ToolStatus::Running,
    ))
    .await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("approval-1"),
        turn: Some(turn()),
        owner: None,
        item: Some(NativeItemId::new("cmd-1")),
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "rm -rf node_modules".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
        },
        detail: None,
    }))
    .await;
    let (opened, seen) = f.open(&id).await;
    let (request_id, title, subject) = opened
        .snapshot
        .items
        .iter()
        .find_map(|item| match item {
            Item::Request {
                id, title, subject, ..
            } => Some((id.clone(), title.clone(), subject.clone())),
            _ => None,
        })
        .unwrap();
    // Its title says what it would do, with the command inline after it.
    assert_eq!(
        (title.as_str(), subject.as_deref()),
        ("Codex wants to delete", Some("node_modules"))
    );
    let deny = Answer::Choice {
        option_id: "deny".to_owned(),
    };
    f.chats.answer(&id, &request_id, deny).await.unwrap();
    // The decision reaches the view once the Workspace has saved it. That save is
    // background work that may be tried again after 125 ms, which the 1 ms of `settle`
    // cannot cover on the paused clock, so wait for the change instead.
    wait_until("the decided step reaches the view", || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|change| change["item"]["steps"][0]["decision"] == "You declined this")
    })
    .await;
    // The step it answered is shown again with the decision; the request is folded.
    let changes = seen.lock().unwrap().clone();
    let step = changes
        .iter()
        .rev()
        .find(|change| change["item"]["kind"] == "steps")
        .map(|change| change["item"]["steps"][0]["decision"].clone());
    assert_eq!(step, Some(json!("You declined this")));
    let request = changes
        .iter()
        .rev()
        .find(|change| change["item"]["kind"] == "request")
        .map(|change| change["item"]["folded"].clone());
    assert_eq!(request, Some(json!(true)));

    // A later step is not the one it answered, and a snapshot folds the same way.
    f.emit(command_tool("cmd-2", "npm test", ToolStatus::Running))
        .await;
    let (opened, _) = f.open(&id).await;
    let decisions: Vec<Option<String>> = opened
        .snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Steps { steps, .. } => Some(steps[0].decision.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        decisions,
        [Some("You declined this".to_owned()), None],
        "{:?}",
        opened.snapshot.items
    );
}

#[tokio::test(start_paused = true)]
async fn a_steer_the_harness_refused_waits_in_the_queue_saying_why() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let reply = f.fake.hold_next_submit();
    f.chats
        .send(&id, "also this", SendMode::Auto)
        .await
        .unwrap();
    settle().await;
    reply
        .send(SubmitReply::Reject("a tool is still running".to_owned()))
        .unwrap();
    settle().await;
    let (opened, _) = f.open(&id).await;
    let queued: Vec<_> = opened
        .snapshot
        .chat
        .queue
        .iter()
        .map(|queued| (queued.text.as_str(), queued.refused_steer.as_deref()))
        .collect();
    assert_eq!(queued, [("also this", Some("a tool is still running"))]);
}

#[tokio::test(start_paused = true)]
async fn the_harness_s_slash_commands_reach_the_composer() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.emit(EventKind::CommandsListed(vec![
        ticketd_chat_host::HarnessCommand {
            name: "review".to_owned(),
            description: Some("Review a pull request".to_owned()),
        },
    ]))
    .await;
    let (opened, _) = f.open(&id).await;
    let commands: Vec<_> = opened
        .snapshot
        .chat
        .commands
        .iter()
        .map(|command| (command.name.as_str(), command.description.as_deref()))
        .collect();
    assert_eq!(commands, [("review", Some("Review a pull request"))]);
}

#[tokio::test(start_paused = true)]
async fn the_view_reopens_with_what_the_person_read_through() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.read_through, None);
    let turn_item = opened
        .snapshot
        .items
        .iter()
        .find_map(|item| match item {
            Item::Turn { id, .. } => Some(id.clone()),
            _ => None,
        })
        .unwrap();
    f.chats.read_through(&id, &turn_item).unwrap();
    let (opened, _) = f.open(&id).await;
    // Kept by the record it names, so it is the same item when read back.
    let read = opened.snapshot.chat.read_through.unwrap();
    assert_eq!(format!("turn:{read}"), turn_item);
}

#[tokio::test(start_paused = true)]
async fn a_sub_agent_row_is_a_reading_position_the_chat_keeps_and_reopens_with() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage" }),
    )
    .await;
    let (opened, _) = f.open(&id).await;
    let row = opened
        .snapshot
        .items
        .iter()
        .find_map(|item| match item {
            Item::SubAgent { id, .. } => Some(id.clone()),
            _ => None,
        })
        .expect("the sub-agent's row");

    f.chats.read_through(&id, &row).unwrap();

    let (opened, _) = f.open(&id).await;
    assert_eq!(
        opened.snapshot.chat.read_through.as_deref(),
        Some(row.as_str()),
        "kept by the row it names, so the New marker finds it again"
    );
}

#[tokio::test(start_paused = true)]
async fn a_launch_step_already_shown_is_taken_away_when_its_sub_agent_row_replaces_it() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (_, seen) = f.open(&id).await;
    // The harness shows the launch call before it says what it started.
    f.emit(command_tool("spawn-1", "spawn", ToolStatus::Running))
        .await;
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|change| change["item"]["id"]
                .as_str()
                .is_some_and(|item| item.ends_with(":spawn-1"))),
        "the launch Step was sent: {:?}",
        seen.lock().unwrap()
    );
    f.emit(EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new("sa-tests"),
        run: None,
        parent: None,
        tool: Some(NativeItemId::new("spawn-1")),
        started_by_person: false,
        background: true,
        native: json!({ "description": "Check limiter test coverage" }),
    }))
    .await;
    f.emit(command_tool("spawn-1", "spawn", ToolStatus::Succeeded))
        .await;

    assert_eq!(
        seen.lock().unwrap().last().unwrap()["kind"],
        "resync",
        "the view cannot remove a Step, so it reads the history again"
    );
}

#[tokio::test(start_paused = true)]
async fn a_launch_that_started_no_sub_agent_stays_a_step_without_a_resync() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (_, seen) = f.open(&id).await;
    f.emit(command_tool("spawn-1", "spawn", ToolStatus::Running))
        .await;
    f.emit(command_tool("spawn-1", "spawn", ToolStatus::Failed))
        .await;

    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|change| change["kind"] != "resync")
    );
}

#[tokio::test(start_paused = true)]
async fn reopening_attaches_to_the_running_chat_and_closing_a_view_stops_nothing() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (first, seen) = f.open(&id).await;

    f.chats.close(first.subscription);
    settle().await;
    let (second, _) = f.open(&id).await;

    assert_eq!(seen.lock().unwrap().last().unwrap()["kind"], "resync");
    assert_eq!(second.snapshot.chat.activity, "working");
    assert_eq!(f.fake.opens().len(), 1, "no second runtime was started");
    assert_eq!(f.submitted(), ["first"]);
    assert_eq!(f.chats.working(), 1);
}

#[tokio::test]
async fn a_long_chat_keeps_its_earlier_messages_when_the_view_resyncs() {
    async fn emit_page(f: &Fixture, feed: &Mutex<Vec<Value>>) {
        // Bound the backlog on slow disks. Wait for each burst to be saved, not a timer per event.
        for number in 0..205 {
            let step = format!("cmd-{number}");
            let event = command_tool(&step, "npm test", ToolStatus::Succeeded);
            assert!(f.fake.emit(event).await);
            if number % 5 == 4 {
                let id = format!(":{step}");
                wait_until(&format!("{step} reaches the view"), || {
                    saw_saved_step(&feed.lock().unwrap(), &id, "done")
                })
                .await;
            }
        }
    }

    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let (_, seen) = f.open(&id).await;
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("earlier-reply"),
        text: "The earlier reply".to_owned(),
    })
    .await;

    f.start_sub_agent("earlier-agent", json!({"description": "Check history"}))
        .await;
    f.core()
        .record_chat_observations(
            &id,
            vec![ChatObservation::Tool {
                tool_id: "earlier-agent-step".to_owned(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "earlier-agent".to_owned(),
                },
                name: "commandExecution".to_owned(),
                input: json!({"command": "ls"}).to_string(),
                state: ChatToolState::Completed,
                output: Some("fixture output".to_owned()),
            }],
        )
        .unwrap();
    f.end_sub_agent("earlier-agent").await;

    emit_page(&f, &seen).await;
    f.emit(command_tool("launch", "spawn", ToolStatus::Running))
        .await;
    wait_until(
        "the view shows the Step that launches the sub-agent",
        || saw_saved_step(&seen.lock().unwrap(), ":launch", "running"),
    )
    .await;
    f.emit(EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new("sa-tests"),
        run: None,
        parent: None,
        tool: Some(NativeItemId::new("launch")),
        started_by_person: false,
        background: true,
        native: json!({ "description": "Check the tests" }),
    }))
    .await;
    wait_until(
        "the sub-agent row replaces the Step and triggers resync",
        || {
            seen.lock()
                .unwrap()
                .last()
                .is_some_and(|update| update["kind"] == "resync")
        },
    )
    .await;
    assert_eq!(seen.lock().unwrap().last().unwrap()["kind"], "resync");

    let (recent, recent_feed) = f.open(&id).await;
    assert!(recent.snapshot.earlier);
    assert!(!recent.snapshot.items.iter().any(|item| matches!(
        item,
        Item::User { text, .. } if text == "first"
    )));

    // A busy Chat can grow by more than a page after the snapshot. Load earlier
    // must still reach back from that snapshot's first item.
    f.append_completed_steps(&id, 204);
    f.emit(command_tool(
        "new-cmd-204",
        "npm test",
        ToolStatus::Succeeded,
    ))
    .await;
    wait_until("the new page reaches the view", || {
        saw_saved_step(&recent_feed.lock().unwrap(), ":new-cmd-204", "done")
    })
    .await;
    {
        let updates = recent_feed.lock().unwrap();
        for number in 0..204 {
            let id = format!(":history-{number}");
            assert!(saw_saved_step(&updates, &id, "done"), "missing Step {id}");
        }
    }
    let (latest, _) = f.open(&id).await;
    assert!(latest.snapshot.history_start.unwrap() > recent.snapshot.history_start.unwrap());
    let before = recent.snapshot.history_start.unwrap();
    assert!(
        f.chats
            .earlier("another-chat", recent.subscription, before)
            .await
            .is_err()
    );
    f.chats
        .earlier(&id, recent.subscription, before)
        .await
        .unwrap();
    let updates = recent_feed.lock().unwrap().clone();
    let page = updates
        .iter()
        .find(|update| update["kind"] == "history")
        .unwrap();
    let mut combined = page["items"].as_array().unwrap().clone();
    assert!(combined.iter().any(|item| {
        item["id"] == "earlier-agent-step"
            && item["owner"] == "earlier-agent"
            && item["turn_id"] == "earlier-agent:run-1"
    }));
    assert!(combined.len() < 200);
    assert_eq!(page["earlier"], false);
    combined.extend(
        recent
            .snapshot
            .items
            .iter()
            .map(|item| serde_json::to_value(item).unwrap()),
    );
    for update in &updates {
        if update["kind"] != "item" {
            continue;
        }
        let item = &update["item"];
        let known = combined.iter_mut().find(|known| known["id"] == item["id"]);
        if let Some(known) = known {
            *known = item.clone();
        } else {
            combined.push(item.clone());
        }
    }

    let (opened, seen) = f
        .open_with_history(&id, page["history_start"].as_i64(), false)
        .await;
    assert_eq!(
        serde_json::to_value(&opened.snapshot.items).unwrap(),
        json!(combined)
    );
    assert!(!opened.snapshot.earlier);
    let messages: Vec<_> = opened
        .snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { text, .. } | Item::Response { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["first", "The earlier reply"]);
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Steps { id, .. } if id.ends_with(":cmd-0")
    )));
    assert_eq!(opened.snapshot.chat.activity, "working");

    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("latest-reply"),
        text: "The latest reply".to_owned(),
    })
    .await;
    wait_until("the latest response reaches the reopened view", || {
        seen.lock().unwrap().iter().any(|update| {
            let item = &update["item"];
            item["text"] == "The latest reply"
                && item["at"].as_str().is_some_and(|at| !at.is_empty())
        })
    })
    .await;
    let feed = seen.lock().unwrap();
    let replies: Vec<_> = feed
        .iter()
        .filter(|change| change["kind"] == "item" && change["item"]["kind"] == "response")
        .filter_map(|change| change["item"]["text"].as_str())
        .collect();
    assert_eq!(replies, ["The latest reply"]);
}

#[tokio::test]
async fn an_earlier_tool_keeps_its_saved_metadata_during_a_live_update() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let (_, full_feed) = f.open(&id).await;
    let agent = "history-agent";
    let native_item = "old-step";
    f.start_sub_agent(agent, json!({"description": "Read reports"}))
        .await;
    let detail = || {
        Some(ProviderDetail::new(
            "commandExecution",
            r#"{"type":"commandExecution","command":"ls"}"#,
        ))
    };
    f.emit(EventKind::SubAgentToolUpdated {
        sub_agent: NativeSubAgentId::new(agent),
        item: NativeItemId::new(native_item),
        title: "commandExecution".into(),
        status: ToolStatus::Running,
        output: None,
        detail: detail(),
    })
    .await;
    wait_until("the sub-agent's Step was saved", || {
        saw_saved_step(&full_feed.lock().unwrap(), ":old-step", "running")
    })
    .await;
    f.end_sub_agent(agent).await;
    f.append_completed_steps(&id, ticketd_chat_host::SNAPSHOT_ITEMS);
    let (recent, feed) = f.open(&id).await;
    let before = recent.snapshot.history_start.unwrap();
    assert!(recent.snapshot.earlier);
    // The sub-agent's Step is older than this history, so its count follows the opening.
    assert_eq!(recent.snapshot.chat.sub_agents[0].steps_count, None);
    wait_until("the sub-agent's earlier Step is counted", || {
        let told = feed.lock().unwrap();
        told.iter()
            .any(|update| update["chat"]["sub_agents"][0]["steps_count"] == 1)
    })
    .await;

    // Hold the Workspace writer while an accepted harness update is already
    // visible. The earlier-page read can still see the saved row in WAL mode.
    let writer = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    f.emit(EventKind::ToolUpdated {
        turn: turn(),
        item: NativeItemId::new(native_item),
        title: "commandExecution".into(),
        status: ToolStatus::Succeeded,
        output: Some("latest tool output".into()),
        detail: detail(),
    })
    .await;
    let matches_step = |item: &Value| {
        item["id"]
            .as_str()
            .is_some_and(|id| id.ends_with(":old-step"))
    };
    wait_until("the accepted Step is projected before it can save", || {
        feed.lock().unwrap().iter().any(|update| {
            let item = &update["item"];
            matches_step(item) && item["steps"][0]["state"] == "done"
        })
    })
    .await;
    f.chats
        .earlier(&id, recent.subscription, before)
        .await
        .unwrap();
    let page = feed
        .lock()
        .unwrap()
        .iter()
        .find(|change| change["kind"] == "history")
        .unwrap()
        .clone();
    let revealed = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| matches_step(item))
        .unwrap();
    let (full, _) = f
        .open_with_history(&id, page["history_start"].as_i64(), false)
        .await;
    let expected = full
        .snapshot
        .items
        .iter()
        .map(|item| serde_json::to_value(item).unwrap())
        .find(matches_step)
        .unwrap();
    assert_eq!(expected["owner"], agent);
    assert_eq!(expected["turn_id"], "history-agent:run-1");
    assert!(expected["steps"][0]["started_at"].is_string());
    assert_eq!(expected["steps"][0]["state"], "done");
    assert_eq!(*revealed, expected);
    writer.execute_batch("ROLLBACK").unwrap();
}

#[tokio::test(start_paused = true)]
async fn queued_input_is_shown_as_the_queue_and_can_be_withdrawn() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.chats.stop(&id).await.unwrap();
    f.chats.send(&id, "later", SendMode::Queue).await.unwrap();
    settle().await;
    let (opened, seen) = f.open(&id).await;
    let [queued] = opened.snapshot.chat.queue.as_slice() else {
        panic!("expected one queued message");
    };
    assert_eq!(queued.text, "later");
    assert!(opened.snapshot.chat.queue_paused);
    let shown: Vec<_> = opened
        .snapshot
        .items
        .iter()
        .filter(|item| !matches!(item, Item::Turn { .. }))
        .collect();
    assert_eq!(shown.len(), 1, "queued input is not history: {shown:?}");

    f.chats.remove_queued(&id, &queued.id).await.unwrap();
    settle().await;

    assert!(f.core().chat_queue(&id).unwrap().is_empty());
    assert_eq!(seen.lock().unwrap().last().unwrap()["kind"], "resync");
    assert!(f.chats.remove_queued(&id, &queued.id).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn pinning_reaches_the_chat_list_and_reordering_controls_the_next_message() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.chats.set_pinned(&id, true).await.unwrap();
    assert!(f.chats.list(ChatListFilter::Active).unwrap()[0].pinned);

    for text in ["first in queue", "second in queue"] {
        f.chats.send(&id, text, SendMode::Queue).await.unwrap();
    }
    let (opened, _) = f.open(&id).await;
    let expected: Vec<_> = opened
        .snapshot
        .chat
        .queue
        .iter()
        .map(|row| row.id.clone())
        .collect();
    let new_order = expected.iter().rev().cloned().collect();
    f.chats
        .reorder_queued(&id, expected, new_order)
        .await
        .unwrap();
    f.end_turn().await;
    // The queue goes on only after the Workspace has saved the end of the Turn. That
    // save is background work that takes real time, and the paused clock can pass the
    // 1 ms of `settle` between its steps, so wait for the result instead.
    wait_until("the next queued message reaches the Harness", || {
        f.submitted().len() >= 2
    })
    .await;
    assert_eq!(f.submitted(), ["first", "second in queue"]);
}

/// #363: Steer always says what it does, Stop reads as in progress until the harness
/// confirms or the wait ends, and Send now takes one queued message out of the queue.
#[tokio::test(start_paused = true)]
async fn steering_says_its_effect_stop_shows_progress_and_send_now_takes_one_queued_message() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (opened, _) = f.open(&id).await;
    let chat = &opened.snapshot.chat;
    assert!(chat.steering.available);
    assert!(chat.steering.effect.is_some());
    assert!(!chat.stopping);

    f.chats.send(&id, "later", SendMode::Queue).await.unwrap();
    f.chats.send(&id, "now", SendMode::Queue).await.unwrap();
    settle().await;
    let (opened, _) = f.open(&id).await;
    let now = opened.snapshot.chat.queue[1].id.clone();
    f.chats.send_queued_now(&id, &now).await.unwrap();
    settle().await;
    assert_eq!(f.submitted(), ["first", "now"]);

    f.chats.stop(&id).await.unwrap();
    settle().await;
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.chat.stopping);
    let queue: Vec<_> = opened.snapshot.chat.queue.iter().map(|q| &q.text).collect();
    assert_eq!(queue, ["later"]);
}

#[tokio::test(start_paused = true)]
async fn stopping_a_sub_agent_that_does_not_run_is_a_stale_view_and_touches_nothing() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (opened, _) = f.open(&id).await;
    assert!(!opened.snapshot.chat.stopping);

    let refused = f.chats.stop_sub_agent(&id, "no-such-sub-agent").await;
    assert_eq!(refused.unwrap_err().code, "stale");
    // Not a Stop of the Chat: its turn and queue are as they were.
    let (opened, _) = f.open(&id).await;
    assert!(!opened.snapshot.chat.stopping);
    assert!(!opened.snapshot.chat.queue_paused);
}

#[tokio::test(start_paused = true)]
async fn an_uncertain_submission_waits_for_the_person_and_is_resent_only_when_they_say_so() {
    let f = Fixture::new().await;
    f.fake.script_submit(SubmitReply::LoseProcess);
    let id = f.chats.create(f.input("first")).await.unwrap().chat_id;
    settle().await;
    let (opened, _) = f.open(&id).await;
    let problem = opened.snapshot.chat.problem.unwrap();
    assert_eq!(problem.kind, ChatProblemKind::UncertainDelivery);
    let message_id = problem.message_id.unwrap();
    assert!(matches!(
        opened.snapshot.items.as_slice(),
        [Item::User {
            delivery: "uncertain",
            ..
        }]
    ));
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);
    assert_eq!(f.submitted(), ["first"], "nothing was resent by itself");

    let resend = UncertainDecision::Resend;
    f.chats
        .resolve_uncertain(&id, &message_id, resend)
        .await
        .unwrap();
    wait_until("the Harness receives the requested resend", || {
        f.submitted().len() >= 2
    })
    .await;

    assert_eq!(f.submitted(), ["first", "first"]);
    let again = f.chats.resolve_uncertain(&id, &message_id, resend).await;
    assert_eq!(again.unwrap_err().code, "stale");
}

#[test]
fn missing_harness_guidance_includes_install_help_and_its_own_sign_in_command() {
    for (descriptor, command, help) in [
        (
            &ticketd_core::harnesses::CODEX,
            "codex login",
            "https://developers.openai.com/codex/cli",
        ),
        (
            &ticketd_core::harnesses::CLAUDE_CODE,
            "claude /login",
            "https://code.claude.com/docs/en/setup",
        ),
    ] {
        let status = harness_status(descriptor, Inspection::NotInstalled);
        assert_eq!(status.status, HarnessState::NotInstalled);
        assert_eq!(status.command.as_deref(), Some(command));
        assert_eq!(status.help_url.as_deref(), Some(help));
        assert!(!status.status.usable());
    }
}

#[tokio::test(start_paused = true)]
async fn a_fresh_session_starts_with_the_history_the_person_selected_and_replays_nothing() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "The plan is ready.".to_owned(),
    })
    .await;
    f.fake.lose_process().await;
    f.wait_for_turn(&id, ChatTurnState::Unknown).await;
    wait_until("the selected response is saved", || {
        messages(&f.core(), &id)
            .unwrap()
            .iter()
            .any(|message| message.complete && message.text == "The plan is ready.")
    })
    .await;

    let selection = HistorySelection::LastMessages { count: 2 };
    f.chats.resume(&id, selection).await.unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-2"),
    })
    .await;

    assert_eq!(f.submitted(), ["first"], "nothing was replayed");
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Session {
            history: "last_messages",
            count: 2,
            ..
        }
    )));
    f.chats.send(&id, "continue", SendMode::Auto).await.unwrap();
    wait_until("the fresh session receives the follow-up", || {
        f.submitted().len() >= 2
    })
    .await;
    assert_eq!(f.submitted().len(), 2);
    let sent = f.submitted().pop().unwrap();
    assert!(sent.contains("User:\nfirst") && sent.contains("Assistant:\nThe plan is ready."));
    assert!(sent.ends_with("\n\ncontinue"));
    let too_many = HistorySelection::LastMessages { count: 0 };
    assert!(f.chats.resume(&id, too_many).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_saved_queue_edit_replays_without_relinking_a_removed_record() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.chats
        .send(&id, "Original", SendMode::Queue)
        .await
        .unwrap();
    let original = f.core().chat_queue(&id).unwrap().remove(0);
    let transfer = uuid::Uuid::new_v4().to_string();
    assert!(
        f.chats
            .confirm_queue_edit(&id, &original.id, &transfer)
            .await
            .unwrap()
    );
    let ticket = f.core().create_ticket("Linked during the edit").unwrap();
    let link = LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id,
    };
    let second_ticket = f.core().create_ticket("A second linked record").unwrap();
    let another_link = LinkRef {
        kind: LinkKind::Ticket,
        id: second_ticket.id,
    };
    let command_id = uuid::Uuid::new_v4().to_string();
    let request = || {
        Some(QueueEditSave {
            command_id: command_id.clone(),
            message_ids: vec![original.id.clone()],
        })
    };
    let held = original.id.clone();
    let pending = f
        .chats
        .check_queue_edits(&id, vec![command_id.clone()], vec![held.clone()])
        .unwrap();
    assert!(pending.saved.is_empty());
    assert!(pending.removed.is_empty());

    f.chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            &[link.clone(), another_link.clone()],
            Vec::new(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap();
    let queue = f.core().chat_queue(&id).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].text, "Edited");
    f.core()
        .set_chat_link(&id, ChatLink::from(link.clone()), false)
        .unwrap();
    f.core()
        .set_chat_link(&id, ChatLink::from(another_link.clone()), false)
        .unwrap();

    let status = f
        .chats
        .check_queue_edits(&id, vec![command_id.clone()], vec![held.clone()])
        .unwrap();
    assert_eq!(status.saved.as_slice(), std::slice::from_ref(&command_id));
    assert_eq!(status.removed, [held]);

    let reordered = f
        .chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            &[another_link.clone(), link.clone()],
            Vec::new(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap_err();
    assert!(reordered.message.contains("different"));
    assert!(f.core().chat(&id).unwrap().links.is_empty());
    assert_eq!(f.core().chat_queue(&id).unwrap(), queue);

    f.chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            &[link.clone(), another_link.clone(), link.clone()],
            Vec::new(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap();
    assert!(f.core().chat(&id).unwrap().links.is_empty());
    assert_eq!(f.core().chat_queue(&id).unwrap(), queue);

    f.chats.remove_queued(&id, &queue[0].id).await.unwrap();
    let changed = f
        .chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            &[],
            Vec::new(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap_err();
    assert!(changed.message.contains("different"));
    f.chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            &[link, another_link],
            Vec::new(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap();
    assert!(f.core().chat(&id).unwrap().links.is_empty());
    assert!(f.core().chat_queue(&id).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_new_queue_edit_receipt_binds_empty_links_without_guessing_legacy_links() {
    for legacy in [false, true] {
        let f = Fixture::new().await;
        let id = f.chat().await;
        f.chats
            .send(&id, "Original", SendMode::Queue)
            .await
            .unwrap();
        let original = f.core().chat_queue(&id).unwrap().remove(0);
        let transfer = uuid::Uuid::new_v4().to_string();
        assert!(
            f.chats
                .confirm_queue_edit(&id, &original.id, &transfer)
                .await
                .unwrap()
        );

        let command_id = uuid::Uuid::new_v4().to_string();
        let request = || {
            Some(QueueEditSave {
                command_id: command_id.clone(),
                message_ids: vec![original.id.clone()],
            })
        };
        if legacy {
            let save_id = queue_edit_save_id(&command_id).unwrap();
            f.core()
                .save_chat_input_replacing(
                    Some(&save_id),
                    &id,
                    "Edited",
                    &[],
                    std::slice::from_ref(&original.id),
                )
                .unwrap();
            let db = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
            db.execute(
                "UPDATE request_outcomes
                 SET request = json_remove(request, '$.links', '$.links_ordered', '$.input_source')
                 WHERE id = ?1",
                [save_id],
            )
            .unwrap();
        } else {
            f.chats
                .send_linking_to(
                    &id,
                    "Edited",
                    SendMode::Queue,
                    &[],
                    Vec::new(),
                    request(),
                    None,
                    &[],
                )
                .await
                .unwrap();
        }
        let queue = f.core().chat_queue(&id).unwrap();
        assert_eq!(queue[0].text, "Edited");

        let link = LinkRef {
            kind: LinkKind::Ticket,
            id: f
                .core()
                .create_ticket("Added only to the retry")
                .unwrap()
                .id,
        };
        let retry = f
            .chats
            .send_linking_to(
                &id,
                "Edited",
                SendMode::Queue,
                &[link],
                Vec::new(),
                request(),
                None,
                &[],
            )
            .await;
        assert!(retry.unwrap_err().message.contains("different"));
        f.chats
            .send_linking_to(
                &id,
                "Edited",
                SendMode::Queue,
                &[],
                Vec::new(),
                request(),
                None,
                &[],
            )
            .await
            .unwrap();
        assert!(f.core().chat(&id).unwrap().links.is_empty());
        assert_eq!(f.core().chat_queue(&id).unwrap(), queue);
        let status = f
            .chats
            .check_queue_edits(&id, vec![command_id.clone()], vec![original.id])
            .unwrap();
        assert_eq!(status.saved.as_slice(), std::slice::from_ref(&command_id));
    }
}

#[tokio::test(start_paused = true)]
async fn a_refused_text_message_does_not_link_records() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let link = LinkRef {
        kind: LinkKind::Ticket,
        id: f.core().create_ticket("Refused context").unwrap().id,
    };
    f.core().set_chat_trashed(&id, true).unwrap();

    let refused = f
        .chats
        .send_linking_to(
            &id,
            "Refused",
            SendMode::Queue,
            &[link],
            Vec::new(),
            None,
            None,
            &[],
        )
        .await
        .unwrap_err();
    assert!(refused.message.contains("trash"), "{refused:?}");
    let core = f.core();
    assert!(core.chat(&id).unwrap().links.is_empty());
    assert!(core.chat_queue(&id).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn refused_attachments_leave_ordinary_message_links_and_queue_unchanged() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let ticket = |title| LinkRef {
        kind: LinkKind::Ticket,
        id: f.core().create_ticket(title).unwrap().id,
    };
    let accepted = ticket("Accepted context");
    let refused = ticket("Refused context");
    let files = || {
        vec![AttachmentInput {
            name: "notes.txt".into(),
            data_url: "data:text/plain;base64,bm90ZXM=".into(),
        }]
    };
    f.chats
        .send_linking_to(
            &id,
            "Accepted",
            SendMode::Queue,
            std::slice::from_ref(&accepted),
            files(),
            None,
            None,
            &[],
        )
        .await
        .unwrap();
    f.fake
        .set_attachment_refusal(ticketd_chat_host::Refusal::Unsupported);
    assert!(
        f.chats
            .send_linking_to(
                &id,
                "Refused",
                SendMode::Queue,
                &[refused],
                files(),
                None,
                None,
                &[],
            )
            .await
            .is_err()
    );

    let core = f.core();
    assert_eq!(core.chat(&id).unwrap().links, [ChatLink::from(accepted)]);
    let queue = core.chat_queue(&id).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].text, "Accepted");
    assert_eq!(
        core.chat_message_attachment_contents(&id, &queue[0].id)
            .unwrap()[0]
            .bytes(),
        b"notes"
    );
}

#[tokio::test(start_paused = true)]
async fn an_upload_limit_refusal_leaves_the_edit_links_and_original_untouched() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let files = || {
        vec![AttachmentInput {
            name: "notes.txt".to_owned(),
            data_url: "data:text/plain;base64,bm90ZXM=".to_owned(),
        }]
    };
    f.chats
        .send_linking_to(
            &id,
            "Original",
            SendMode::Queue,
            &[],
            files(),
            None,
            None,
            &[],
        )
        .await
        .unwrap();
    let original = f.core().chat_queue(&id).unwrap().remove(0);
    let transfer = uuid::Uuid::new_v4().to_string();
    assert!(
        f.chats
            .confirm_queue_edit(&id, &original.id, &transfer)
            .await
            .unwrap()
    );
    let command_id = uuid::Uuid::new_v4().to_string();
    let request = || {
        Some(QueueEditSave {
            command_id: command_id.clone(),
            message_ids: vec![original.id.clone()],
        })
    };
    let ticket = |title| LinkRef {
        kind: LinkKind::Ticket,
        id: f.core().create_ticket(title).unwrap().id,
    };
    let rejected = ticket("Link from refused edit");
    let accepted = ticket("Link from accepted edit");
    f.core().set_attachment_upload_limit(1).unwrap();

    let refusal = f
        .chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            &[rejected],
            files(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap_err();
    assert!(refusal.message.contains("limit"), "{refusal:?}");
    assert!(f.core().chat(&id).unwrap().links.is_empty());
    let queue = f.core().chat_queue(&id).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].id, original.id);
    assert!(queue[0].editing);
    assert_eq!(
        f.core()
            .chat_message_attachment_contents(&id, &original.id)
            .unwrap()[0]
            .bytes(),
        b"notes"
    );
    let pending = f
        .chats
        .check_queue_edits(&id, vec![command_id.clone()], Vec::new())
        .unwrap();
    assert!(pending.saved.is_empty());

    f.core().set_attachment_upload_limit(100).unwrap();
    f.chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            std::slice::from_ref(&accepted),
            files(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap();
    f.core().set_attachment_upload_limit(1).unwrap();
    f.chats
        .send_linking_to(
            &id,
            "Edited",
            SendMode::Queue,
            std::slice::from_ref(&accepted),
            files(),
            request(),
            None,
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        f.core().chat(&id).unwrap().links,
        [ChatLink::from(accepted)]
    );
    let edited = f.core().chat_queue(&id).unwrap();
    assert_eq!(edited.len(), 1);
    assert_eq!(edited[0].text, "Edited");
    assert_ne!(edited[0].id, original.id);
}

#[tokio::test(start_paused = true)]
async fn a_fresh_session_excludes_attachment_only_messages_from_picked_history() {
    let f = Fixture::new().await;
    let mut input = f.input("");
    input.attachments = vec![AttachmentInput {
        name: "original.txt".to_owned(),
        data_url: "data:text/plain;base64,c25hcHNob3Q=".to_owned(),
    }];
    let created = f.chats.create(input).await.unwrap();
    assert_eq!(created.send_error, None);
    let id = created.chat_id;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    let original = messages(&f.core(), &id).unwrap().remove(0);
    assert!(original.text.is_empty());
    assert_eq!(original.attachments[0].name, "original.txt");
    f.fake.lose_process().await;
    f.wait_for_turn(&id, ChatTurnState::Unknown).await;

    f.chats
        .resume(
            &id,
            HistorySelection::Picked {
                ids: vec![original.id],
            },
        )
        .await
        .unwrap();
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-2"),
    })
    .await;
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Session {
            history: "picked",
            count: 0,
            ..
        }
    )));
    f.chats.send(&id, "continue", SendMode::Auto).await.unwrap();
    wait_until("the fresh session receives the follow-up", || {
        f.submitted().len() >= 2
    })
    .await;
    assert_eq!(f.submitted().len(), 2);
    assert_eq!(f.submitted().last().map(String::as_str), Some("continue"));
}

#[tokio::test(start_paused = true)]
async fn native_only_permission_restart_offers_fresh_recovery_and_refuses_history_selection() {
    let f = Fixture::with_adapter(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unsupported {
                reason: String::new(),
            },
        },
    ))
    .await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-1"),
    })
    .await;
    let recorded = r#"{"permission":"ask"}"#;
    f.emit(EventKind::Notice {
        turn: None,
        kind: NoticeKind::EffectiveSettings,
        message: String::new(),
        detail: Some(ProviderDetail::new("settings", recorded)),
    })
    .await;
    f.emit(EventKind::SettingsState(HarnessSettings {
        permission: f.fake.permission_before_session(Some(recorded), None),
        ..HarnessSettings::default()
    }))
    .await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    let answer = f.fake.hold_next_setting();
    f.fake
        .fail_next_open(failure(ProblemKind::NativeHistoryUnavailable));
    f.chats
        .change_setting(&id, SettingKey::Permission, "full")
        .await
        .unwrap();
    answer.send(SettingOutcome::ReopenSession).unwrap();
    settle().await;
    wait_until("the failed reopen saves the paused queue", || {
        f.core().chat(&id).unwrap().queue_paused
    })
    .await;

    let (opened, _) = f.open(&id).await;
    let chat = opened.snapshot.chat;
    let problem = serde_json::to_value(chat.problem.unwrap()).unwrap();
    assert_eq!(problem["kind"], "history_lost");
    assert_eq!(problem["history_recovery"], "start_fresh");
    assert!(!chat.has_composer);
    assert!(chat.queue_paused);
    // Reject the unsupported choice before looking up even an invalid message id.
    let error = f
        .chats
        .resume(
            &id,
            HistorySelection::Picked {
                ids: vec!["absent".to_owned()],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.message,
        "This harness can only resume its own history"
    );
    assert_eq!(f.fake.opens().len(), 1);

    let selection = serde_json::from_value(json!({ "kind": "none" })).unwrap();
    f.chats.resume(&id, selection).await.unwrap();
    let opens = f.fake.opens();
    assert_eq!(opens[1].session, ticketd_chat_host::SessionStart::New);
    assert_eq!(opens[1].settings.permission.as_deref(), Some("full"));
    assert_eq!(f.submitted(), ["first"]);
    f.emit(EventKind::SessionIdentified {
        native_session: NativeSessionId::new("native-2"),
    })
    .await;
    // The Session record is saved in the background. When that save meets the previous
    // one still writing, it is tried again after 125 ms, which the 1 ms of `emit` cannot
    // cover on the paused clock, so wait for the Workspace to hold it.
    wait_until("the fresh Session is saved to the Workspace", || {
        let items = f.core().chat_snapshot(&id, 50).unwrap().items;
        items.iter().any(|item| {
            matches!(item, ticketd_core::ChatItem::Session(session)
                if session.origin == ticketd_core::ChatSessionOrigin::FreshSession)
        })
    })
    .await;

    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.chat.has_composer);
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Session {
            history: "none",
            count: 0,
            ..
        }
    )));
    f.chats.resume_queue(&id).await.unwrap();
    f.chats.send(&id, "continue", SendMode::Auto).await.unwrap();
    wait_until("the fresh session receives the follow-up", || {
        f.submitted().len() >= 2
    })
    .await;
    assert_eq!(f.submitted(), ["first", "continue"]);
}

#[tokio::test]
async fn a_response_is_saved_as_a_document_and_retention_changes_reach_the_list() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "The plan is ready.".to_owned(),
    })
    .await;
    let core = f.core();
    wait_until("the response is saved", || {
        messages(&core, &id)
            .unwrap()
            .iter()
            .any(|message| message.complete && message.text == "The plan is ready.")
    })
    .await;
    let (opened, _) = f.open(&id).await;
    let Some(Item::Response { id: response, .. }) = opened.snapshot.items.last() else {
        panic!("expected the response");
    };
    let user = match &opened.snapshot.items[0] {
        Item::User { id, .. } => id.clone(),
        other => panic!("expected the user message, got {other:?}"),
    };

    let document = f
        .chats
        .save_as_document(
            &id,
            response,
            "Release plan",
            DocumentSelection::Response {
                text: "The plan is ready.".into(),
                source_ids: Vec::new(),
            },
        )
        .unwrap();
    assert_eq!(
        f.core().show_document(&document).unwrap().body,
        "The plan is ready."
    );
    assert!(
        f.chats
            .save_as_document(
                &id,
                &user,
                "Mine",
                DocumentSelection::Response {
                    text: "first".into(),
                    source_ids: Vec::new(),
                },
            )
            .is_err()
    );

    f.chats
        .set_retention(&id, Retention::Archive)
        .await
        .unwrap();
    let archived = f.chats.list(ChatListFilter::Archived).unwrap();
    assert_eq!(
        archived[0].activity, "working",
        "archive leaves work running"
    );
    assert_eq!(archived[0].preview.as_deref(), Some("The plan is ready."));
    f.chats.set_retention(&id, Retention::Trash).await.unwrap();
    wait_until("trashing the Chat publishes its stopped state", || {
        f.chats.working() == 0
    })
    .await;
    f.chats
        .set_retention(&id, Retention::Restore)
        .await
        .unwrap();
    settle().await;
    assert_eq!(f.submitted(), ["first"], "restore replays nothing");
}

fn user_deliveries(opened: &Opened) -> Vec<&'static str> {
    let items = opened.snapshot.items.iter();
    items
        .filter_map(|item| match item {
            Item::User { delivery, .. } => Some(*delivery),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn input_a_turn_processed_reads_as_delivered_and_never_as_awaiting_a_decision() {
    let f = Fixture::new().await;
    // As Claude Code does: no acknowledgment, only a turn correlated with the input.
    f.fake.script_submit(SubmitReply::Timeout);
    let id = f.chats.create(f.input("first")).await.unwrap().chat_id;
    settle().await;
    let attempt = match f.fake.written().remove(0) {
        Written::Submit(submission) => submission.submission,
        other => panic!("expected the submission, got {other:?}"),
    };
    f.emit(EventKind::SubmissionEvidence {
        submission: attempt.clone(),
        evidence: DeliveryEvidence::Processing { turn: turn() },
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: vec![attempt],
    })
    .await;

    // Contact ends after the turn completed, as on any quit or restart.
    f.fake.lose_process().await;
    settle().await;

    let (opened, _) = f.open(&id).await;
    assert_eq!(user_deliveries(&opened), ["delivered"]);
    let problem = opened.snapshot.chat.problem.map(|problem| problem.kind);
    assert_ne!(problem, Some(ChatProblemKind::UncertainDelivery));
}

#[tokio::test(start_paused = true)]
async fn discarding_an_uncertain_message_keeps_it_and_its_uncertainty_and_sends_nothing() {
    let f = Fixture::new().await;
    f.fake.script_submit(SubmitReply::LoseProcess);
    let id = f.chats.create(f.input("first")).await.unwrap().chat_id;
    settle().await;
    f.chats.send(&id, "later", SendMode::Queue).await.unwrap();
    let (opened, _) = f.open(&id).await;
    let message_id = opened.snapshot.chat.problem.unwrap().message_id.unwrap();

    let discard = UncertainDecision::Discard;
    f.chats
        .resolve_uncertain(&id, &message_id, discard)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    let (opened, _) = f.open(&id).await;
    assert_eq!(user_deliveries(&opened), ["set_aside"]);
    assert_eq!(
        opened.snapshot.chat.problem.map(|p| p.kind),
        Some(ChatProblemKind::Failed)
    );
    let stored = messages(&f.core(), &id).unwrap().remove(0);
    assert_eq!(stored.attempts.len(), 1);
    assert_eq!(stored.attempts[0].delivery, ChatDelivery::Uncertain);
    assert_eq!(f.submitted(), ["first"]);
    assert_eq!(f.core().chat_queue(&id).unwrap().len(), 1);
    let again = f.chats.resolve_uncertain(&id, &message_id, discard).await;
    assert_eq!(again.unwrap_err().code, "stale");
}

#[tokio::test(start_paused = true)]
async fn resending_an_uncertain_message_sends_that_message_alone_as_a_new_submission() {
    let f = Fixture::new().await;
    f.fake.script_submit(SubmitReply::LoseProcess);
    let id = f.chats.create(f.input("first")).await.unwrap().chat_id;
    settle().await;
    f.chats.send(&id, "later", SendMode::Queue).await.unwrap();
    let (opened, _) = f.open(&id).await;
    let message_id = opened.snapshot.chat.problem.unwrap().message_id.unwrap();

    let resend = UncertainDecision::Resend;
    f.chats
        .resolve_uncertain(&id, &message_id, resend)
        .await
        .unwrap();
    wait_until("the Harness receives the requested resend", || {
        f.submitted().len() >= 2
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    assert_eq!(f.submitted(), ["first", "first"], "the queue was not sent");
    let stored = messages(&f.core(), &id).unwrap().remove(0);
    let deliveries: Vec<_> = stored.attempts.iter().map(|a| a.delivery).collect();
    assert_eq!(
        deliveries,
        [ChatDelivery::Uncertain, ChatDelivery::Acknowledged]
    );
    assert_ne!(stored.attempts[0].id, stored.attempts[1].id);
    assert!(f.core().chat(&id).unwrap().queue_paused);
}

#[tokio::test]
async fn back_up_now_waits_for_accepted_chat_history_while_the_chat_keeps_running() {
    use ticketd_core::{ChatAttachmentContent, ChatItem, ChatJournalCutoff, WorkspaceSession};

    let f = Fixture::new().await;
    let path = f.dir.path().join("workspace.sqlite3");
    let mut input = f.input("Read the attached findings");
    let name = "findings.txt";
    let bytes = "data:text/plain;base64,bm90ZXM=";
    input.attachments = vec![AttachmentInput {
        name: name.into(),
        data_url: bytes.into(),
    }];
    let created = f.chats.create(input).await.unwrap();
    assert_eq!(created.send_error, None);
    let id = created.chat_id;
    tokio::time::timeout(Duration::from_secs(5), async {
        let workspace = f.core();
        while !workspace
            .chat_latest_turn(&id)
            .unwrap()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the first turn starts before workspace access is blocked");
    assert_eq!(f.chats.working(), 1);

    let before = ChatJournalCutoff::capture(&path).unwrap().accepted();
    f.storage_locked.store(true, Ordering::SeqCst);
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("accepted"),
        text: "The response needed for the restore point".into(),
    })
    .await;
    let wait_for_admission = async |after| {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let cutoff = ChatJournalCutoff::capture(&path).unwrap();
                if cutoff.accepted() > after {
                    break cutoff;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap()
    };
    let cutoff = wait_for_admission(before).await;
    assert!(!cutoff.settled().unwrap());

    let (waiting, captured) = oneshot::channel();
    let saving = tokio::task::spawn_blocking({
        let path = path.clone();
        move || {
            Workspace::save_manual_restore_point_for(
                &path,
                || WorkspaceSession::for_file(&path)?.workspace(),
                || waiting.send(()).unwrap(),
            )
        }
    });
    tokio::time::timeout(Duration::from_secs(5), captured)
        .await
        .unwrap()
        .unwrap();
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("later"),
        text: "More output during the backup".into(),
    })
    .await;
    assert!(
        !wait_for_admission(cutoff.accepted())
            .await
            .settled()
            .unwrap()
    );
    assert!(!saving.is_finished());
    f.storage_locked.store(false, Ordering::SeqCst);
    let point = tokio::time::timeout(Duration::from_secs(15), saving)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(point.problem, None);
    assert_eq!(f.chats.working(), 1);

    f.chats
        .restore(PathBuf::from(point.path), move |backup| {
            crate::chat_commands::replace_workspace(
                &path,
                &backup,
                &crate::html_preview::PreviewHost::default(),
                || WorkspaceSession::for_file(&path),
            )
        })
        .await
        .unwrap();
    let workspace = f.core();
    let history = workspace.chat_snapshot(&id, 50).unwrap().items;
    assert!(history.iter().any(|item| matches!(item, ChatItem::Message(message) if message.text == "The response needed for the restore point")));
    let attachments = history
        .iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.text == "Read the attached findings" => {
                Some(&message.attachments)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(
        workspace
            .chat_attachment_content(&id, &attachments[0].id)
            .unwrap(),
        ChatAttachmentContent::from_data_url(name, bytes, 100).unwrap()
    );
}

#[tokio::test(start_paused = true)]
async fn an_installed_restore_with_a_sync_warning_reconciles_chats_and_dispatches_nothing() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let (_, seen) = f.open(&id).await;
    assert_eq!(f.chats.working(), 1);

    let backup = f.dir.path().join("valid.ticketd-backup");
    let mut core = f.core();
    core.set_chat_queue_paused(&id, false).unwrap();
    let flying = core.save_chat_input(None, &id, "in flight").unwrap();
    core.record_chat_submission(&id, &flying.id, "a-restored", ChatSubmissionIntent::NewTurn)
        .unwrap();
    core.save_chat_input(None, &id, "queued in the backup")
        .unwrap();
    assert!(core.backup(&backup).unwrap());
    drop(core);
    let live = f.dir.path().join("workspace.sqlite3");
    let restored = f
        .chats
        .restore(backup, move |backup| {
            let safety = crate::chat_commands::replace_workspace(
                &live,
                &backup,
                &crate::html_preview::PreviewHost::default(),
                || ticketd_core::WorkspaceSession::for_file(&live),
            )?;
            Err(ticketd_core::Error::RestoreInstalled {
                safety,
                source: Box::new(ticketd_core::Error::Directory(std::io::Error::other(
                    "injected final directory sync failure",
                ))),
            })
        })
        .await
        .unwrap();
    assert!(Path::new(restored.safety_path.as_deref().unwrap()).is_file());
    assert!(
        restored
            .warning
            .unwrap()
            .contains("final directory sync failure")
    );
    assert_eq!(f.chats.working(), 0);
    assert!(matches!(f.fake.written().last(), Some(Written::Close(_))));
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    assert_eq!(f.submitted(), ["first"], "nothing restored was dispatched");
    assert_eq!(f.fake.opens().len(), 1, "no harness was started");
    let chat = f.core().chat(&id).unwrap();
    assert!(chat.queue_paused && chat.active_turn.is_none());
    assert_eq!(seen.lock().unwrap().last().unwrap()["kind"], "resync");
    let (opened, _) = f.open(&id).await;
    assert_eq!(
        opened.snapshot.chat.problem.unwrap().kind,
        ChatProblemKind::UncertainDelivery
    );
    assert_eq!(opened.snapshot.chat.queue.len(), 1);
    assert_eq!(f.fake.opens().len(), 1, "opening the view started nothing");

    f.chats
        .resolve_uncertain(&id, &flying.id, UncertainDecision::Discard)
        .await
        .unwrap();
    let (opened, _) = f.open(&id).await;
    let recovery = opened.snapshot.chat.problem.unwrap();
    assert!(recovery.past);
    assert_eq!(recovery.title, "Stopped when a backup was restored");
    assert!(opened.snapshot.chat.queue_paused);
    assert_eq!(f.submitted(), ["first"]);
}

#[tokio::test]
async fn saving_a_response_waits_until_its_selected_text_is_committed() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let core = f.core();
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "The plan".into(),
    })
    .await;
    wait_until("the shorter response is checkpointed", || {
        messages(&core, &id)
            .unwrap()
            .iter()
            .any(|message| message.text == "The plan" && !message.complete)
    })
    .await;
    let response = messages(&core, &id)
        .unwrap()
        .into_iter()
        .find(|message| message.text == "The plan")
        .unwrap();
    let selected = "The plan is ready.";
    let save = || {
        f.chats.save_as_document(
            &id,
            &response.id,
            "Release plan",
            DocumentSelection::Response {
                text: selected.into(),
                source_ids: Vec::new(),
            },
        )
    };

    assert_eq!(save().unwrap_err().code, "document_source_not_saved");
    assert!(
        core.search_documents("Release plan", None, 10, 0)
            .unwrap()
            .is_empty()
    );

    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: selected.into(),
    })
    .await;
    wait_until("the selected response is committed", || {
        matches!(
            core.chat_history_item(&id, &response.id).unwrap(),
            Some(ChatItem::Message(message)) if message.complete && message.text == selected
        )
    })
    .await;

    let document = save().unwrap();
    assert_eq!(core.show_document(&document).unwrap().body, selected);
}

#[tokio::test]
async fn saving_a_merged_response_validates_all_source_messages() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let core = f.core();

    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "First part.".into(),
    })
    .await;
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("m2"),
        text: "Second part".into(),
    })
    .await;
    wait_until("both response messages are checkpointed", || {
        let msgs = messages(&core, &id).unwrap();
        msgs.iter()
            .any(|message| message.text == "First part." && message.complete)
            && msgs
                .iter()
                .any(|message| message.text == "Second part" && !message.complete)
    })
    .await;
    let msgs = messages(&core, &id).unwrap();
    let first = msgs.iter().find(|m| m.text == "First part.").unwrap();
    let second = msgs.iter().find(|m| m.text == "Second part").unwrap();

    let save_merged = || {
        f.chats.save_as_document(
            &id,
            &first.id,
            "Merged response",
            DocumentSelection::Response {
                text: "First part.\n\nSecond part.".into(),
                source_ids: vec![first.id.clone(), second.id.clone()],
            },
        )
    };
    // While the second source message is incomplete, Save as Document rejects it.
    assert_eq!(save_merged().unwrap_err().code, "document_source_not_saved");

    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("m2"),
        text: "Second part.".into(),
    })
    .await;
    wait_until("the second response is committed", || {
        matches!(
            core.chat_history_item(&id, &second.id).unwrap(),
            Some(ChatItem::Message(message)) if message.complete && message.text == "Second part."
        )
    })
    .await;

    // Duplicate IDs or wrong leading item_id still fail.
    assert_eq!(
        f.chats
            .save_as_document(
                &id,
                &first.id,
                "Merged response",
                DocumentSelection::Response {
                    text: "First part.\n\nSecond part.".into(),
                    source_ids: vec![first.id.clone(), first.id.clone()],
                },
            )
            .unwrap_err()
            .code,
        "document_source_not_saved"
    );
    assert_eq!(
        f.chats
            .save_as_document(
                &id,
                &second.id,
                "Merged response",
                DocumentSelection::Response {
                    text: "First part.\n\nSecond part.".into(),
                    source_ids: vec![first.id.clone(), second.id.clone()],
                },
            )
            .unwrap_err()
            .code,
        "document_source_not_saved"
    );

    let document = save_merged().unwrap();
    assert_eq!(
        core.show_document(&document).unwrap().body,
        "First part.\n\nSecond part."
    );
}

#[tokio::test]
async fn saving_a_plan_waits_until_the_selected_checklist_is_committed() {
    use ticketd_chat_host::{Plan, PlanStep, PlanStepStatus, records::PlanRecord};

    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let core = f.core();
    let plan = |status| Plan {
        steps: vec![PlanStep {
            text: "Read the report".into(),
            status,
            active_label: None,
        }],
        explanation: Some("Verify the release.".into()),
    };
    let old = plan(PlanStepStatus::Pending);
    let selected = plan(PlanStepStatus::Completed);
    f.emit(EventKind::PlanUpdated {
        turn: turn(),
        plan: old.clone(),
    })
    .await;
    let read_plan = |expected: &Plan| {
        core.chat_snapshot(&id, 50)
            .unwrap()
            .items
            .into_iter()
            .find_map(|item| match item {
                ChatItem::Tool(tool)
                    if chat_reports::plan_record(&tool) == Some(PlanRecord::from(expected)) =>
                {
                    Some(tool.id)
                }
                _ => None,
            })
    };
    wait_until("the earlier plan is saved", || read_plan(&old).is_some()).await;
    let plan_id = read_plan(&old).unwrap();
    let save = || {
        f.chats.save_as_document(
            &id,
            &plan_id,
            "Release plan",
            DocumentSelection::Plan(PlanRecord::from(&selected)),
        )
    };
    assert_eq!(save().unwrap_err().code, "document_source_not_saved");
    assert!(
        core.search_documents("Release plan", None, 10, 0)
            .unwrap()
            .is_empty()
    );

    f.emit(EventKind::PlanUpdated {
        turn: turn(),
        plan: selected.clone(),
    })
    .await;
    wait_until("the selected plan is saved under the same ID", || {
        read_plan(&selected).as_deref() == Some(plan_id.as_str())
    })
    .await;
    let document = save().unwrap();
    let saved = core.show_document(&document).unwrap();
    assert!(saved.body.starts_with("From Chat “"));
    assert!(
        saved
            .body
            .ends_with("\n\nVerify the release.\n\n- [x] Read the report\n")
    );
}

#[tokio::test]
async fn a_saving_status_update_keeps_previously_streamed_text_in_the_feed() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.chats
        .send(&id, "A queued follow-up", SendMode::Queue)
        .await
        .unwrap();
    let host = f.chats.host().unwrap();
    wait_until("the active Turn has finished saving its startup", || {
        host.live().get(&id).is_some_and(|live| !live.saving)
    })
    .await;
    let (opened, seen) = f.open(&id).await;
    assert!(!opened.snapshot.chat.saving_history);
    assert_eq!(opened.snapshot.chat.queue[0].text, "A queued follow-up");
    f.storage_locked.store(true, Ordering::SeqCst);
    // A live change can require a surroundings refresh before any observations
    // are waiting to save. The failed refresh must leave the cached queue usable.
    f.emit(EventKind::CommandsListed(vec![
        ticketd_chat_host::HarnessCommand {
            name: "review".into(),
            description: None,
        },
    ]))
    .await;
    wait_until(
        "the live command reaches the view during checkout contention",
        || {
            seen.lock().unwrap().iter().any(|update| {
                update["kind"] == "chat"
                    && update["chat"]["commands"][0]["name"] == "review"
                    && update["chat"]["queue"][0]["text"] == "A queued follow-up"
            })
        },
    )
    .await;
    let prefix = "Streamed before the checkpoint";
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("streaming"),
        text: prefix.into(),
    })
    .await;
    wait_until("the attached view is told history is saving", || {
        seen.lock().unwrap().iter().any(|update| {
            update["kind"] == "chat"
                && update["chat"]["saving_history"] == true
                && update["chat"]["queue"][0]["text"] == "A queued follow-up"
        })
    })
    .await;
    let response_id = |item: &Value| {
        item["id"]
            .as_str()
            .is_some_and(|id| id.ends_with(":streaming"))
    };
    let shown = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|update| update["kind"] == "item" && response_id(&update["item"]))
        .map(|update| update["item"]["text"].clone())
        .collect::<Vec<_>>();
    assert!(!shown.is_empty());
    assert!(shown.iter().all(|text| *text == prefix), "{shown:?}");

    let final_text = "The full response.";
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("streaming"),
        text: final_text.into(),
    })
    .await;
    wait_until(
        "the complete response replaces the streamed response",
        || {
            seen.lock().unwrap().iter().any(|update| {
                update["kind"] == "item"
                    && response_id(&update["item"])
                    && update["item"]["state"] == "complete"
                    && update["item"]["text"] == final_text
            })
        },
    )
    .await;
    f.core()
        .withdraw_chat_input(&id, &opened.snapshot.chat.queue[0].id)
        .unwrap();
    f.storage_locked.store(false, Ordering::SeqCst);
    wait_until("the view refreshes the queue after saving", || {
        seen.lock().unwrap().iter().any(|update| {
            update["kind"] == "chat"
                && update["chat"]["saving_history"] != true
                && update["chat"]["queue"] == json!([])
        })
    })
    .await;
}

#[tokio::test]
async fn an_open_chat_refreshes_the_queue_while_journal_history_waits_to_save() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let host = f.chats.host().unwrap();
    wait_until("the active Turn has finished saving its startup", || {
        host.live().get(&id).is_some_and(|live| !live.saving)
    })
    .await;
    let (opened, seen) = f.open(&id).await;
    assert!(!opened.snapshot.chat.saving_history);
    assert!(opened.snapshot.chat.queue.is_empty());

    // Hold a write lock on the local journal sidecar alone so live.saving stays true
    // while the Workspace itself remains readable and writable for Queue input.
    let sidecar = f.dir.path().join("workspace.sqlite3.chat-journal.sqlite3");
    let sidecar_writer = rusqlite::Connection::open(&sidecar).unwrap();
    sidecar_writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("streaming"),
        text: "Streaming while sidecar is busy".into(),
    })
    .await;
    wait_until("the attached view is told history is saving", || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|update| update["kind"] == "chat" && update["chat"]["saving_history"] == true)
    })
    .await;

    f.chats
        .send(&id, "Queued while journal busy", SendMode::Queue)
        .await
        .unwrap();
    wait_until(
        "the open feed refreshes the queue before the sidecar releases",
        || {
            seen.lock().unwrap().iter().any(|update| {
                update["kind"] == "chat"
                    && update["chat"]["saving_history"] == true
                    && update["chat"]["queue"][0]["text"] == "Queued while journal busy"
            })
        },
    )
    .await;

    sidecar_writer.execute_batch("COMMIT").unwrap();
    drop(sidecar_writer);
}

#[tokio::test]
async fn reopening_a_running_chat_during_checkout_contention_keeps_its_progress() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.chats
        .send(&id, "A genuine queue entry", SendMode::Queue)
        .await
        .unwrap();
    let (initial, _) = f.open(&id).await;
    f.chats.close(initial.subscription);
    let host = f.chats.host().unwrap();
    wait_until("the active Turn has finished saving its startup", || {
        host.live().get(&id).is_some_and(|live| !live.saving)
    })
    .await;
    f.storage_locked.store(true, Ordering::SeqCst);
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("streaming"),
        text: "Progress while checkout is busy".into(),
    })
    .await;
    // The delta is the only new observation. The host reports saving once its
    // checkpoint is accepted while the Workspace checkout is still held.
    wait_until(
        "the streamed checkpoint is accepted before reopening",
        || host.live().get(&id).is_some_and(|live| live.saving),
    )
    .await;
    let (reopened, seen) = f.open(&id).await;
    // A save is told once it has lasted, so a quick one sends nothing.
    assert!(!reopened.snapshot.chat.saving_history);
    wait_until("the save that lasts is told", || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|change| change["kind"] == "chat" && change["chat"]["saving_history"] == true)
    })
    .await;
    assert_eq!(reopened.snapshot.chat.activity, "working");
    assert_eq!(reopened.snapshot.chat.queue.len(), 1);
    assert_eq!(
        reopened.snapshot.chat.queue[0].text,
        "A genuine queue entry"
    );
    assert!(reopened.snapshot.items.iter().any(|item| matches!(item,
        Item::Response { text, .. } if text == "Progress while checkout is busy"
    )));

    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("streaming"),
        text: " and after reattaching".into(),
    })
    .await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !seen
            .lock()
            .unwrap()
            .iter()
            .any(|update| update["kind"] == "text" && update["text"] == " and after reattaching")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    f.storage_locked.store(false, Ordering::SeqCst);
    wait_until("the slow save clears once finished", || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|change| change["kind"] == "chat" && change["chat"]["saving_history"] != true)
    })
    .await;
}

/// A save that never ends, such as one that fails, is told once: the feed must not wake for
/// it again and again.
#[tokio::test(start_paused = true)]
async fn a_save_becomes_slow_once_until_the_next_one() {
    let saving = Saving::No.now(true);
    let due = saving.slow_at().unwrap();
    assert_eq!(due - Instant::now(), SLOW_SAVE);
    tokio::time::advance(SLOW_SAVE / 2).await;
    assert_eq!(saving.now(true).slow_at(), Some(due), "the same save");

    assert_eq!(Saving::Slow.now(true), Saving::Slow);
    assert_eq!(Saving::Slow.slow_at(), None);
    assert_eq!(Saving::Slow.now(false), Saving::No);
}

#[tokio::test]
async fn a_fast_save_does_not_tell_the_view_saving_history() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let host = f.chats.host().unwrap();
    wait_until("the active Turn has finished saving its startup", || {
        host.live().get(&id).is_some_and(|live| !live.saving)
    })
    .await;
    let (opened, seen) = f.open(&id).await;
    assert!(!opened.snapshot.chat.saving_history);

    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("fast-reply"),
        text: "Saved right away.".into(),
    })
    .await;
    wait_until("the saved message reaches the view", || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|update| update["kind"] == "item" && update["item"]["text"] == "Saved right away.")
    })
    .await;
    wait_until("the fast save finishes", || {
        host.live().get(&id).is_some_and(|live| !live.saving)
    })
    .await;
    assert!(
        !seen
            .lock()
            .unwrap()
            .iter()
            .any(|update| update["kind"] == "chat" && update["chat"]["saving_history"] == true),
        "a fast save must not flash saving_history",
    );
}

/// `ticketd restore` from a terminal replaces the Workspace behind the app, whose count of
/// changes then stands lower than where the kept rows were read.
#[tokio::test(start_paused = true)]
async fn kept_rows_do_not_outlive_a_workspace_replaced_from_a_terminal() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let say = |turn: &str, text: &str| EventKind::MessageCompleted {
        turn: NativeTurnId::new(turn),
        item: NativeItemId::new(turn),
        text: text.into(),
    };
    let says = |text: &str| {
        let preview = |rows: Vec<Summary>| rows[0].preview.clone();
        assert_eq!(
            preview(f.chats.list(ChatListFilter::Active).unwrap()).as_deref(),
            Some(text)
        );
        assert_eq!(
            preview(f.chats.overview_digest().unwrap().1).as_deref(),
            Some(text)
        );
    };
    f.emit(say("turn-1", "Before the backup")).await;
    f.end_turn().await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;
    let backup = f.dir.path().join("valid.ticketd-backup");
    assert!(f.core().backup(&backup).unwrap());
    says("Before the backup");

    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(say("turn-2", "After the backup")).await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;
    says("After the backup");

    Workspace::restore(f.dir.path().join("workspace.sqlite3"), &backup).unwrap();
    says("Before the backup");
}

/// After one Chat changes, both `overview_digest` and `list` read only the changed Chat's
/// history from SQLite, leaving unchanged Chats' kept histories alone.
#[tokio::test(start_paused = true)]
async fn list_and_overview_read_only_the_chat_that_changed() {
    let f = Fixture::new().await;
    let folder = f.dir.path().to_string_lossy().into_owned();
    let create = |title: &str| {
        let mut core = f.core();
        let chat = core
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: Some(title.to_owned()),
                    harness: "codex".to_owned(),
                    execution_folder: folder.clone(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        core.save_chat_input(None, &chat.id, title).unwrap();
        chat.id
    };
    let a = create("First chat");
    let b = create("Second chat");
    let _c = create("Third chat");

    // Prime overview_digest and list; all 3 histories are read once.
    f.chats.overview_digest().unwrap();
    let after_prime = f.chats.row_histories_read.load(Ordering::SeqCst);
    assert_eq!(after_prime, 3);

    // Calling list with nothing changed reads zero Chat histories.
    f.chats.list(ChatListFilter::Active).unwrap();
    assert_eq!(
        f.chats.row_histories_read.load(Ordering::SeqCst) - after_prime,
        0,
        "list should reuse kept Chat histories when nothing changed"
    );

    // Change only Chat `a`; overview_digest rebuilds and reads only Chat `a`.
    f.core().save_chat_input(None, &a, "Updated first").unwrap();
    let built_before = f.chats.rows_built.load(Ordering::SeqCst);
    let reads_before = f.chats.row_histories_read.load(Ordering::SeqCst);
    f.chats.overview_digest().unwrap();
    assert_eq!(f.chats.rows_built.load(Ordering::SeqCst) - built_before, 1);
    assert_eq!(
        f.chats.row_histories_read.load(Ordering::SeqCst) - reads_before,
        1
    );

    // Change only Chat `b`; list reads only Chat `b`'s history from SQLite.
    f.core()
        .save_chat_input(None, &b, "Updated second")
        .unwrap();
    let reads_before = f.chats.row_histories_read.load(Ordering::SeqCst);
    f.chats.list(ChatListFilter::Active).unwrap();
    assert_eq!(
        f.chats.row_histories_read.load(Ordering::SeqCst) - reads_before,
        1,
        "list should read only the changed Chat's history"
    );
}

#[tokio::test]
async fn failed_restore_leaves_a_pending_turn_ending_to_the_original_journal() {
    use ticketd_core::{
        ChatItem, ChatJournalCutoff, ChatObservation, ChatObservationBatch, WorkspaceSession,
    };

    let f = Fixture::new().await;
    let path = f.dir.path().join("workspace.sqlite3");
    let desktop = std::thread::current().id();
    let opener = {
        let path = path.clone();
        let locked = f.storage_locked.clone();
        Arc::new(move || {
            // Hold the journal drain on its blocking worker. The desktop command can
            // still read the original Workspace when its replacement reports failure.
            if locked.load(Ordering::SeqCst) && std::thread::current().id() != desktop {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    None,
                )
                .into());
            }
            WorkspaceSession::for_file(&path)?.workspace()
        })
    };
    let f = Fixture {
        chats: Chats::new(opener, vec![Arc::new(f.fake.clone())], Vec::new(), None),
        ..f
    };
    let id = f.chat().await;
    let active_turn = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(turn) = f.core().chat_latest_turn(&id).unwrap()
                && turn.state == ChatTurnState::Active
            {
                break turn;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let backup = f.dir.path().join("valid.ticketd-backup");
    f.core().backup(&backup).unwrap();
    let before = ChatJournalCutoff::capture(&path).unwrap().accepted();
    let sidecar = rusqlite::Connection::open_with_flags(
        f.dir.path().join("workspace.sqlite3.chat-journal.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let completed = TurnEnding::Completed.key();

    f.storage_locked.store(true, Ordering::SeqCst);
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("final"),
        text: "This belongs to the original Workspace.".into(),
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    // Idle and Saving can describe the preceding message while the ending is still
    // deferred. Inspect the accepted journal batch before taking the restore cutoff.
    let ending_position = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let accepted = {
                let mut pending = sidecar
                    .prepare("SELECT position, payload FROM chat_pending_observations WHERE position > ?1")
                    .unwrap();
                let mut batches = pending
                    .query_map([before], |row| {
                        Ok((row.get::<_, u64>(0)?, row.get::<_, Vec<u8>>(1)?))
                    })
                    .unwrap();
                batches.find_map(|row| {
                    let (position, payload) = row.unwrap();
                    let batch: ChatObservationBatch = serde_json::from_slice(&payload).unwrap();
                    (batch.chat_id == id && batch.observations.iter().any(|observation| {
                        matches!(observation, ChatObservation::TurnEnded { turn_id, state: ChatTurnState::Completed, ending, .. }
                            if turn_id == &active_turn.id && ending.as_deref() == Some(completed.as_str()))
                    })).then_some(position)
                })
            };
            if let Some(position) = accepted {
                break position;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the completed Turn was admitted to the original journal");
    drop(sidecar);
    let cutoff = ChatJournalCutoff::capture(&path).unwrap();
    assert!(cutoff.accepted() >= ending_position);
    assert!(!cutoff.settled().unwrap());

    let failed = f
        .chats
        .restore(backup, |_| {
            Err(ticketd_core::Error::Backup(
                "The safety copy couldn't settle.".into(),
            ))
        })
        .await
        .unwrap_err();
    assert!(failed.contains("The safety copy couldn't settle."));
    assert!(
        f.core()
            .chat_latest_turn(&id)
            .unwrap()
            .unwrap()
            .ending
            .is_none(),
        "the original Turn is still awaiting its accepted ending"
    );

    f.storage_locked.store(false, Ordering::SeqCst);
    tokio::task::spawn_blocking(move || cutoff.wait_for_settlement(|| {}))
        .await
        .unwrap()
        .unwrap();
    let stored = f.core().chat_snapshot(&id, 50).unwrap();
    assert!(stored.items.iter().any(|item| matches!(item,
        ChatItem::Turn(turn) if turn.id == active_turn.id && turn.ending.as_deref() == Some(completed.as_str())
    )));
    assert!(stored.items.iter().any(|item| matches!(item,
        ChatItem::Message(message) if message.text == "This belongs to the original Workspace."
    )));
}

#[tokio::test(start_paused = true)]
async fn overlapping_restore_refuses_to_replace_or_reopen_admission() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let host = f.chats.automation_host().unwrap();
    let backup = f.dir.path().join("valid.ticketd-backup");
    assert!(f.core().backup(&backup).unwrap());
    let (started, replacing) = oneshot::channel();
    let (finish, finishing) = oneshot::channel();
    let first = tokio::spawn({
        let chats = f.chats.clone();
        let backup = backup.clone();
        async move {
            chats
                .restore(backup, move |_| {
                    started.send(()).unwrap();
                    finishing.blocking_recv().unwrap();
                    Err(ticketd_core::Error::Backup("replacement failed".into()))
                })
                .await
        }
    });
    replacing.await.unwrap();
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());

    let refused = f
        .chats
        .restore(backup, |_| {
            panic!("overlapping restore entered replacement")
        })
        .await
        .unwrap_err();
    assert!(refused.contains("already in progress"), "{refused}");
    assert!(matches!(
        f.chats.automation_host(),
        Err(HostError::Restoring)
    ));
    assert!(matches!(host.serving(), Err(HostError::Restoring)));
    assert!(f.chats.send(&id, "during", SendMode::Auto).await.is_err());

    finish.send(()).unwrap();
    drop(f.chats.restore_owner.lock().await);
    assert!(f.chats.automation_host().is_ok());
    assert!(host.serving().is_ok());
    f.chats.send(&id, "after", SendMode::Queue).await.unwrap();
    assert_eq!(f.core().chat_queue(&id).unwrap()[0].text, "after");
}

#[tokio::test(start_paused = true)]
async fn a_typed_failure_notices_and_reported_settings_reach_a_view_opened_afterwards() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let problem = |kind| Problem {
        kind,
        message: "said by the harness".to_owned(),
        detail: None,
        resets_at: None,
    };
    f.emit(EventKind::Notice {
        turn: None,
        kind: NoticeKind::EffectiveSettings,
        message: "settings".to_owned(),
        detail: Some(ProviderDetail::new(
            "settings",
            r#"{"model":"m-1","permission_mode":"default"}"#,
        )),
    })
    .await;
    f.emit(EventKind::Notice {
        turn: Some(turn()),
        kind: NoticeKind::Retrying,
        message: "Reconnecting (2/5)".to_owned(),
        detail: None,
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Failed(problem(ProblemKind::QuotaExhausted)),
        submissions: Vec::new(),
    })
    .await;
    // With no reset time, the Chat needs a decision in the Inbox and on Today.
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);

    let (opened, _) = f.open(&id).await;
    let shown = opened.snapshot.chat.problem.unwrap();
    assert_eq!(shown.kind, ChatProblemKind::UsageLimit);
    assert_eq!(shown.message.as_deref(), Some("said by the harness"));
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Marker { reason: "warning", message: Some(text), .. } if text == "Reconnecting (2/5)"
    )));
    let permissions = opened.snapshot.chat.harness.permissions.unwrap();
    assert!(permissions.contains("model m-1") && permissions.contains("permission mode default"));
    assert_eq!(
        f.chats.overview().unwrap().needs_you,
        1,
        "opening the Chat keeps its unresolved quota row"
    );
    f.chats.close(opened.subscription);

    // A sign-in failure that stopped a turn keeps asking after it is seen.
    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    settle().await;
    assert_eq!(f.chats.overview().unwrap().needs_you, 0);
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Failed(problem(ProblemKind::LoginRequired)),
        submissions: Vec::new(),
    })
    .await;
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);
    let (opened, _) = f.open(&id).await;
    let shown = opened.snapshot.chat.problem.unwrap();
    assert_eq!(shown.kind, ChatProblemKind::NotSignedIn);
    assert_eq!(shown.command.as_deref(), Some("codex login"));
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);
    assert_eq!(f.chats.overview().unwrap().app_icon, 1);
    f.chats.set_muted(&id, true).await.unwrap();
    assert_eq!(f.chats.overview().unwrap().app_icon, 0);
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);
    let latest = f.core().chat_latest_turn(&id).unwrap().unwrap();
    f.chats
        .dismiss_turn_attention(&id, latest.id.clone())
        .await
        .unwrap();
    assert_eq!(f.chats.overview().unwrap().needs_you, 0);
    f.chats
        .change_turn_attention(&id, latest.id, Some(true))
        .await
        .unwrap();
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);
    assert_eq!(f.chats.overview().unwrap().app_icon, 0);
}

#[tokio::test(start_paused = true)]
async fn api_key_and_unknown_sign_in_are_their_own_statuses_with_an_explanation() {
    let f = Fixture::new().await;
    let status = |login| {
        let inspection = Inspection::Installed {
            executable: PathBuf::from("harness"),
            version: Some("1.0".to_owned()),
            login,
            capabilities: ticketd_chat_host::Capabilities {
                steering: ticketd_chat_host::Capability::Unknown {
                    reason: String::new(),
                },
            },
        };
        harness_status(&ticketd_core::harnesses::CLAUDE_CODE, inspection)
    };

    let ready = status(LoginState::SignedIn);
    assert_eq!(ready.status, HarnessState::Ready);
    // The context popover's "1.0 · harness" (#368).
    assert_eq!(
        (ready.version.as_deref(), ready.path.as_deref()),
        (Some("1.0"), Some("harness"))
    );
    let api_key = status(LoginState::NonSubscription);
    assert_eq!(api_key.status, HarnessState::NotSubscription);
    assert!(api_key.message.unwrap().contains("not a subscription"));
    let unknown = status(LoginState::Unknown);
    assert_eq!(unknown.status, HarnessState::SignInUnknown);
    assert!(unknown.message.unwrap().contains("cannot check"));
    let signed_out = status(LoginState::SignedOut);
    assert_eq!(signed_out.status, HarnessState::NotSignedIn);
    assert_eq!(signed_out.command.as_deref(), Some("claude /login"));

    // Neither blocks a Chat; both are told before the first message.
    f.fake.set_inspection(Inspection::NotInstalled);
    let listed = f.chats.harnesses().await.unwrap();
    let codex = listed.iter().find(|status| status.id == "codex").unwrap();
    assert_eq!(codex.status, HarnessState::NotInstalled);
    assert!(codex.help_url.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_fresh_session_leaves_out_uncertain_input_unless_picked_and_marks_partial_text() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "Half an ans".to_owned(),
    })
    .await;
    f.fake.lose_process().await;
    f.wait_for_turn(&id, ChatTurnState::Unknown).await;
    f.fake.script_submit(SubmitReply::LoseProcess);
    f.chats
        .send(&id, "maybe sent", SendMode::Auto)
        .await
        .unwrap();
    let workspace = f.core();
    wait_until("the uncertain input is saved", || {
        messages(&workspace, &id)
            .unwrap()
            .iter()
            .any(|message| message.text == "maybe sent" && message.awaits_decision())
    })
    .await;
    let uncertain = messages(&f.core(), &id)
        .unwrap()
        .into_iter()
        .find(|message| message.text == "maybe sent")
        .unwrap();
    assert!(uncertain.awaits_decision());

    let next = f.submitted().len() + 1;
    f.chats.resume(&id, HistorySelection::All).await.unwrap();
    f.chats.send(&id, "continue", SendMode::Auto).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_submissions(next))
        .await
        .unwrap();
    let sent = f.submitted().pop().unwrap();
    assert!(!sent.contains("maybe sent"));
    assert!(sent.contains("Assistant (incomplete"));
    assert!(sent.contains("Half an ans"));

    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.fake.lose_process().await;
    f.wait_for_turn(&id, ChatTurnState::Unknown).await;
    let picked = HistorySelection::Picked {
        ids: vec![uncertain.id],
    };
    let next = f.submitted().len() + 1;
    f.chats.resume(&id, picked).await.unwrap();
    f.chats.send(&id, "go on", SendMode::Auto).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_submissions(next))
        .await
        .unwrap();
    let sent = f.submitted().pop().unwrap();
    assert!(sent.contains("User (it is not known whether"));
    assert!(sent.contains("maybe sent"));

    f.chats.set_retention(&id, Retention::Trash).await.unwrap();
    let opens = f.fake.opens().len();
    assert!(f.chats.resume(&id, HistorySelection::All).await.is_err());
    assert_eq!(f.fake.opens().len(), opens, "a trashed Chat starts nothing");
}

#[tokio::test(start_paused = true)]
async fn a_failed_first_send_returns_the_chat_and_a_retry_makes_no_second_one() {
    let f = Fixture::new().await;
    let mut linked = f.input("first");
    linked.folder = None;
    linked.links = vec![LinkRef {
        kind: LinkKind::Ticket,
        id: "no-such-ticket".to_owned(),
    }];
    assert!(f.chats.create(linked).await.is_err());

    let mut workspace = f.core();
    let project = workspace
        .create_project("Archived Project", &f.dir.path().to_string_lossy())
        .unwrap();
    workspace.set_project_archived(&project.id, true).unwrap();
    drop(workspace);
    let mut archived = f.input("first");
    archived.folder = None;
    archived.links = vec![LinkRef {
        kind: LinkKind::Project,
        id: project.id,
    }];
    assert_eq!(
        f.chats.create(archived).await.unwrap_err().code,
        "project_archived"
    );

    let managed = format!("{}.chats", f.core().workspace_info().unwrap().path);
    assert!(
        !Path::new(&managed).exists(),
        "a refused Chat leaves no folder"
    );

    // The Chat is stored, then its first message cannot be saved.
    let input = f.input("first");
    f.chats.quit().await;
    let first = f.chats.create(input.clone()).await.unwrap();
    assert!(first.send_error.is_some());

    let again = f.chats.create(input).await.unwrap();
    assert_eq!(again.chat_id, first.chat_id);
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn repeating_a_new_chat_request_sends_its_first_message_once() {
    let f = Fixture::new().await;
    let input = f.input("first");

    let first = f.chats.create(input.clone()).await.unwrap();
    settle().await;
    let again = f.chats.create(input).await.unwrap();
    settle().await;

    assert_eq!(
        (again.chat_id.as_str(), again.send_error),
        (first.chat_id.as_str(), None)
    );
    assert_eq!(f.submitted(), ["first"]);
    assert_eq!(messages(&f.core(), &first.chat_id).unwrap().len(), 1);
    let not_a_uuid = NewChatInput {
        command_id: "../elsewhere".to_owned(),
        ..f.input("first")
    };
    assert!(f.chats.create(not_a_uuid).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_new_title_is_cut_at_a_word_and_earlier_title_receipts_still_resume() {
    let f = Fixture::new().await;
    let line =
        "Explain how the retry queue decides which Chats to send after a restart, in detail please";
    let mut input = f.input(line);
    let file = AttachmentInput {
        name: "notes.txt".to_owned(),
        data_url: "data:text/plain;base64,bm90ZXM=".to_owned(),
    };
    let snapshot =
        ChatAttachmentContent::from_data_url(&file.name, &file.data_url, MAX_BACKUP_FILE_BYTES)
            .unwrap();
    input.attachments.push(file);
    let earlier = f
        .core()
        .create_chat_for_first_message(
            &format!("{}:chat", input.command_id),
            NewChat {
                title: Some(line.chars().take(80).collect()),
                harness: input.harness_id.clone(),
                execution_folder: input.folder.clone().unwrap(),
                folder_managed: false,
                links: Vec::new(),
            },
            ChatStartPicks::default(),
            line,
            &[snapshot],
        )
        .unwrap();
    let mut changed_text = input.clone();
    changed_text.message.push_str("\nAnother request");
    let mut changed_file = input.clone();
    changed_file.attachments[0].data_url = "data:text/plain;base64,b3RoZXI=".to_owned();
    for changed in [changed_text, changed_file] {
        let conflict = f.chats.create(changed).await.unwrap_err();
        assert!(conflict.message.contains("different"), "{conflict:?}");
    }
    let resumed = f.chats.create(input.clone()).await.unwrap();
    assert_eq!(resumed.chat_id, earlier.id);
    assert_eq!(resumed.send_error, None);
    assert_eq!(f.chats.create(input).await.unwrap(), resumed);
    assert_eq!(messages(&f.core(), &earlier.id).unwrap().len(), 1);

    let fresh = f.chats.create(f.input(line)).await.unwrap();
    assert_eq!(
        f.core().chat(&fresh.chat_id).unwrap().title.as_deref(),
        Some("Explain how the retry queue decides which Chats to send after a restart, in…")
    );
}

#[tokio::test(start_paused = true)]
async fn restoring_while_new_chat_awaits_options_refuses_the_stale_save() {
    let f = Fixture::new().await;
    f.fake.set_options(codex_options());
    let (probing, finish_probe) = f.fake.hold_next_options();
    let mut input = f.input("From the earlier Workspace");
    input.folder = None;
    input.model = Some("gpt-b".to_owned());
    input.attachments = vec![AttachmentInput {
        name: "notes.txt".to_owned(),
        data_url: "data:text/plain;base64,bm90ZXM=".to_owned(),
    }];
    let folder = managed_chat_folders(&f.core())
        .unwrap()
        .join(&input.command_id);
    let backup = f.dir.path().join("valid.ticketd-backup");
    assert!(f.core().backup(&backup).unwrap());

    let creating = tokio::spawn({
        let chats = f.chats.clone();
        let input = input.clone();
        async move { chats.create(input).await }
    });
    probing.await.unwrap();
    let live = f.dir.path().join("workspace.sqlite3");
    f.chats
        .restore(backup, move |backup| {
            ticketd_core::WorkspaceSession::for_file(live)
                .and_then(|session| session.exclusive(|path| Workspace::restore(path, backup)))
        })
        .await
        .unwrap();
    finish_probe.send(()).unwrap();
    let refused = creating.await.unwrap().unwrap_err();
    assert_eq!(refused.code, "stale");
    assert!(
        f.core()
            .list_chats(ChatListFilter::Active)
            .unwrap()
            .is_empty()
    );
    assert!(!folder.exists());
    assert!(f.fake.opens().is_empty());

    let retried = f.chats.create(input).await.unwrap();
    assert_eq!(retried.send_error, None);
    assert!(folder.is_dir());
}

#[tokio::test(start_paused = true)]
async fn a_failed_managed_folder_creation_still_binds_the_first_message() {
    let f = Fixture::new().await;
    let mut input = f.input("Same title\nOriginal message");
    input.folder = None;
    input.attachments = vec![AttachmentInput {
        name: "notes.txt".to_owned(),
        data_url: "data:text/plain;base64,bm90ZXM=".to_owned(),
    }];
    let managed = managed_chat_folders(&f.core()).unwrap();
    let path = managed.join(&input.command_id);
    std::fs::create_dir_all(managed).unwrap();
    std::fs::write(&path, b"blocks the directory").unwrap();

    let first = f.chats.create(input.clone()).await.unwrap();
    assert!(first.send_error.unwrap().contains("could not create"));
    assert!(messages(&f.core(), &first.chat_id).unwrap().is_empty());
    std::fs::remove_file(&path).unwrap();

    let mut changed_bytes = input.clone();
    changed_bytes.attachments[0].data_url = "data:text/plain;base64,b3RoZXI=".to_owned();
    let changed_text = NewChatInput {
        message: "Same title\nDifferent message".to_owned(),
        ..input.clone()
    };
    for changed in [changed_bytes, changed_text] {
        let conflict = f.chats.create(changed).await.unwrap_err();
        assert!(conflict.message.contains("different"), "{conflict:?}");
        assert!(!path.exists());
    }

    // An equivalent data URL carries the same normalized media type and bytes.
    input.attachments[0].data_url = "data:text/plain;charset=utf-8;base64,bm90ZXM=".to_owned();
    assert_eq!(
        f.chats.create(input).await.unwrap(),
        Created {
            chat_id: first.chat_id.clone(),
            send_error: None,
        }
    );
    settle().await;
    assert!(path.is_dir());
    let workspace = f.core();
    let saved = messages(&workspace, &first.chat_id).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].text, "Same title\nOriginal message");
    let files = workspace
        .chat_message_attachment_contents(&first.chat_id, &saved[0].id)
        .unwrap();
    assert_eq!(files[0].bytes(), b"notes");
}

#[tokio::test(start_paused = true)]
async fn a_new_chat_retry_still_succeeds_after_its_first_input_is_replaced() {
    let f = Fixture::new().await;
    f.fake.fail_next_open(Problem {
        kind: ProblemKind::QuotaExhausted,
        message: "Test harness unavailable".to_owned(),
        detail: None,
        resets_at: None,
    });
    let mut input = f.input("Original");
    input.attachments = vec![AttachmentInput {
        name: "notes.txt".to_owned(),
        data_url: "data:text/plain;base64,bm90ZXM=".to_owned(),
    }];
    let first = f.chats.create(input.clone()).await.unwrap();
    assert_eq!(first.send_error, None);
    settle().await;

    let id = &first.chat_id;
    let original = f.core().chat_queue(id).unwrap().remove(0);
    let transfer = uuid::Uuid::new_v4().to_string();
    assert!(
        f.chats
            .confirm_queue_edit(id, &original.id, &transfer)
            .await
            .unwrap()
    );
    f.chats
        .send_linking_to(
            id,
            "Edited",
            SendMode::Queue,
            &[],
            Vec::new(),
            Some(QueueEditSave {
                command_id: uuid::Uuid::new_v4().to_string(),
                message_ids: vec![original.id.clone()],
            }),
            None,
            &[],
        )
        .await
        .unwrap();
    let edited = f.core().chat_queue(id).unwrap().remove(0);
    assert_ne!(edited.id, original.id);
    assert_eq!(edited.text, "Edited");
    let opens = f.fake.opens().len();

    assert_eq!(f.chats.create(input).await.unwrap(), first);
    settle().await;
    assert_eq!(f.fake.opens().len(), opens);
    assert!(f.submitted().is_empty());
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );
    assert_eq!(
        f.core().chat_queue(id).unwrap().as_slice(),
        std::slice::from_ref(&edited)
    );
}

#[tokio::test(start_paused = true)]
async fn an_attachment_allows_whitespace_within_the_message_byte_limit() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let files = || {
        vec![AttachmentInput {
            name: "notes.txt".to_owned(),
            data_url: "data:text/plain;base64,bm90ZXM=".to_owned(),
        }]
    };
    let whitespace = " \t\n";
    let blank = f
        .chats
        .send_linking_to(
            &id,
            whitespace,
            SendMode::Queue,
            &[],
            Vec::new(),
            None,
            None,
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(blank.message, "The message must not be empty");
    let oversized = " ".repeat(MAX_TEXT_BYTES + 1);
    let too_long = f
        .chats
        .send_linking_to(
            &id,
            &oversized,
            SendMode::Queue,
            &[],
            files(),
            None,
            None,
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(too_long.message, "The message is too long");

    f.chats
        .send_linking_to(
            &id,
            whitespace,
            SendMode::Queue,
            &[],
            files(),
            None,
            None,
            &[],
        )
        .await
        .unwrap();
    let queue = f.core().chat_queue(&id).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].text, whitespace);
    let attachments = f
        .core()
        .chat_message_attachment_contents(&id, &queue[0].id)
        .unwrap();
    assert_eq!(attachments[0].bytes(), b"notes");
}

#[tokio::test(start_paused = true)]
async fn capture_uses_the_workspace_filename_media_and_size_rules() {
    let f = Fixture::new().await;
    let input = |name: &str, data_url: &str| AttachmentInput {
        name: name.into(),
        data_url: data_url.into(),
    };
    let png = "data:application/octet-stream;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
    assert_eq!(
        f.chats
            .capture_attachment(input("transfer.png", png))
            .unwrap(),
        "image/png"
    );
    let mismatched = f
        .chats
        .capture_attachment(input("screen.png", "data:image/png;base64,bm90ZQ=="))
        .unwrap_err();
    assert!(mismatched.message.contains("file bytes"));
    assert!(
        f.chats
            .capture_attachment(input("bad\0name.png", png))
            .unwrap_err()
            .message
            .contains("invalid file name")
    );
    f.core().set_attachment_upload_limit(4).unwrap();
    assert!(
        f.chats
            .capture_attachment(input("transfer.png", png))
            .unwrap_err()
            .message
            .contains("limit")
    );
}

#[tokio::test(start_paused = true)]
async fn an_attachment_only_first_message_is_saved_and_replayed_once() {
    use ticketd_chat_host::{AppliesFrom, PermissionKind, Setting};

    let f = Fixture::new().await;
    let mut options = codex_options();
    options.permission = Some(Setting {
        current: Some("ask".into()),
        options: vec![
            ticketd_chat_host::SettingOption {
                resolved: None,
                permission: Some(PermissionKind::Ask),
                ..offered("ask", true)
            },
            ticketd_chat_host::SettingOption {
                resolved: None,
                permission: Some(PermissionKind::FullAccess),
                ..offered("full", false)
            },
        ],
        unchangeable: None,
        applies_from: AppliesFrom::NextRequest,
        answered_by: None,
    });
    f.fake.set_options(options);
    let input: NewChatInput = serde_json::from_value(json!({
        "command_id": uuid::Uuid::new_v4().to_string(),
        "harness_id": "codex",
        "folder": f.dir.path(),
        "links": [],
        "message": "",
        "model": "gpt-b",
        "permission": "ask",
        "attachments": [{ "name": "sample.txt", "dataUrl": "data:text/plain;base64,ZXhhY3QgYnl0ZXM=" }],
    }))
    .unwrap();
    let first = f.chats.create(input.clone()).await.unwrap();
    assert_eq!(first.send_error, None);
    settle().await;
    assert_eq!(f.fake.opens()[0].settings.model.as_deref(), Some("gpt-b"));
    assert_eq!(
        f.fake.opens()[0].settings.permission.as_deref(),
        Some("ask")
    );
    f.core().set_attachment_upload_limit(4).unwrap();
    let again = f.chats.create(input.clone()).await.unwrap();
    assert_eq!(again, first);
    settle().await;
    let mut changed = input.clone();
    changed.attachments[0].data_url = "data:text/plain;base64,ZGlmZmVyZW50".into();
    let conflict = f.chats.create(changed).await.unwrap_err();
    assert!(conflict.message.contains("different"), "{conflict:?}");
    for changed in [
        NewChatInput {
            model: Some("gpt-a".into()),
            ..input.clone()
        },
        NewChatInput {
            effort: Some("high".into()),
            ..input.clone()
        },
        NewChatInput {
            permission: Some("full".into()),
            ..input.clone()
        },
        NewChatInput {
            permission: Some("invalid".into()),
            ..input.clone()
        },
    ] {
        let conflict = f.chats.create(changed).await.unwrap_err();
        assert!(conflict.message.contains("different"), "{conflict:?}");
    }
    let fresh = NewChatInput {
        command_id: uuid::Uuid::new_v4().to_string(),
        ..input
    };
    assert!(f.chats.create(fresh).await.is_err());
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );

    let saved = messages(&f.core(), &first.chat_id).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].attachments[0].name, "sample.txt");
    let exported = f.dir.path().join("exported.txt");
    f.chats
        .export_attachment(&first.chat_id, &saved[0].attachments[0].id, &exported)
        .unwrap();
    assert_eq!(std::fs::read(exported).unwrap(), b"exact bytes");
    assert_eq!(f.submitted().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_committed_named_create_replays_without_a_live_profile() {
    let f = Fixture::new().await;
    let mut input = f.input("first");
    let account = ticketd_core::CodexAccount {
        recovery: None,
        id: uuid::Uuid::new_v4(),
        name: "Work".to_owned(),
    };
    input.codex_account_id = Some(account.id);
    let mut workspace = f.core();
    let chat = workspace
        .create_chat_for_first_message(
            &format!("{}:chat", input.command_id),
            NewChat {
                title: Some(input.message.clone()),
                harness: input.harness_id.clone(),
                execution_folder: input.folder.clone().unwrap(),
                folder_managed: false,
                links: vec![],
            },
            ChatStartPicks {
                codex_account: Some(&account),
                ..ChatStartPicks::default()
            },
            &input.message,
            &[],
        )
        .unwrap();
    workspace
        .save_chat_input(
            Some(&format!("{}:first", input.command_id)),
            &chat.id,
            &input.message,
        )
        .unwrap();
    drop(workspace);

    assert_eq!(
        f.chats.create(input.clone()).await.unwrap().chat_id,
        chat.id
    );
    assert!(f.fake.opens().is_empty());
    for id in [None, Some(uuid::Uuid::new_v4())] {
        let conflict = f
            .chats
            .create(NewChatInput {
                codex_account_id: id,
                ..input.clone()
            })
            .await
            .unwrap_err();
        assert!(conflict.message.contains("different"), "{conflict:?}");
    }
    let uncommitted = f
        .chats
        .create(NewChatInput {
            command_id: uuid::Uuid::new_v4().to_string(),
            ..input
        })
        .await
        .unwrap_err();
    assert!(
        uncommitted.message.contains("unavailable"),
        "{uncommitted:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_legacy_first_message_receipt_still_validates_requested_start_settings() {
    let f = Fixture::new().await;
    f.fake.set_options(codex_options());
    let input = f.input("first");
    let mut workspace = f.core();
    let chat = workspace
        .create_chat(
            Some(&format!("{}:chat", input.command_id)),
            NewChat {
                title: Some(input.message.clone()),
                harness: input.harness_id.clone(),
                execution_folder: input.folder.clone().unwrap(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap();
    workspace
        .save_chat_input(
            Some(&format!("{}:first", input.command_id)),
            &chat.id,
            &input.message,
        )
        .unwrap();
    drop(workspace);
    let invalid = NewChatInput {
        model: Some("missing".into()),
        ..input.clone()
    };
    let error = f.chats.create(invalid).await.unwrap_err();
    assert!(error.message.contains("not a model it offers"), "{error:?}");
    let valid = NewChatInput {
        model: Some("gpt-b".into()),
        ..input
    };
    assert_eq!(
        f.chats.create(valid).await.unwrap(),
        Created {
            chat_id: chat.id,
            send_error: None
        }
    );
    settle().await;
    assert!(f.submitted().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_list_is_not_read_again_for_checkpointed_text_and_shared_folders_are_named() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "x".repeat(200),
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (_, before, _) = f.chats.overview_digest().unwrap();
    let written = f.chats.digest();

    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: " and more".to_owned(),
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;

    assert_ne!(f.chats.digest(), written, "the checkpoint was written");
    assert_eq!(f.chats.overview_digest().unwrap().1, before);

    let other = f.chats.create(f.input("second")).await.unwrap().chat_id;
    settle().await;
    let titles = |opened: &Opened| {
        let shared = &opened.snapshot.chat.folder.shared_with;
        shared
            .iter()
            .map(|chat| chat.title.clone())
            .collect::<Vec<_>>()
    };
    let (opened, _) = f.open(&other).await;
    assert_eq!(titles(&opened), ["first"]);
    // Each is named by its id too, so the popover can open it.
    assert_eq!(opened.snapshot.chat.folder.shared_with[0].id, id);
    let (opened, _) = f.open(&id).await;
    assert_eq!(titles(&opened), ["second"]);
}

#[tokio::test(start_paused = true)]
async fn folder_peers_open_and_refresh_without_reading_an_unrelated_chat() {
    let f = Fixture::new().await;
    let other_folder = f.dir.path().join("unrelated");
    std::fs::create_dir(&other_folder).unwrap();
    let mut workspace = f.core();
    let target = saved_folder_chat(&mut workspace, Some("Target"), f.dir.path());
    let peer = saved_folder_chat(&mut workspace, Some("Peer"), f.dir.path());
    let unrelated = saved_folder_chat(&mut workspace, Some("Unrelated"), &other_folder);
    drop(workspace);
    let (_, seen) = f.open(&target).await;

    // A malformed account in the other folder makes a full Chat read fail.
    let db = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    db.execute(
        "UPDATE chats SET codex_account = 'malformed' WHERE id = ?1",
        [&unrelated],
    )
    .unwrap();
    drop(db);
    assert!(f.core().chat(&unrelated).is_err());

    let (opened, _) = f.open(&target).await;
    let shared = &opened.snapshot.chat.folder.shared_with;
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].id, peer);
    assert_eq!(shared[0].title, "Peer");

    f.core()
        .set_chat_title(&peer, Some("Renamed peer"))
        .unwrap();
    crate::wake::CHANGED.notify();
    wait_until("the existing view refreshes the peer's title", || {
        seen.lock().unwrap().iter().any(|event| {
            event["chat"]["folder"]["shared_with"]
                == json!([{ "id": peer, "title": "Renamed peer", "retention": "active" }])
        })
    })
    .await;
}

#[tokio::test]
async fn folder_peers_follow_retention_moves_and_workspace_replacement() {
    let f = Fixture::new().await;
    let original = f.dir.path().join("original");
    let moved = f.dir.path().join("moved");
    std::fs::create_dir(&original).unwrap();
    let original = original.canonicalize().unwrap();
    let mut workspace = f.core();
    let target = saved_folder_chat(&mut workspace, Some("Current Chat"), &original);
    let pinned = saved_folder_chat(&mut workspace, Some("Pinned peer"), &original);
    workspace.set_chat_pinned(&pinned, true).unwrap();
    let untitled = saved_folder_chat(&mut workspace, None, &original);
    let archived = saved_folder_chat(&mut workspace, Some("Archived peer"), &original);
    workspace.set_chat_pinned(&archived, true).unwrap();
    workspace.set_chat_archived(&archived, true).unwrap();
    let newer_archive = saved_folder_chat(&mut workspace, Some("Newer archive"), &original);
    workspace.set_chat_archived(&newer_archive, true).unwrap();
    let ticket = workspace.create_ticket("Observed work").unwrap();
    let backup = f.dir.path().join("before-move.ticketd-backup");
    assert!(workspace.backup(&backup).unwrap());
    let complete = expected_folder_peers(&workspace, &target);
    assert_eq!(
        complete
            .iter()
            .map(|chat| chat.id.as_str())
            .collect::<Vec<_>>(),
        [
            &pinned[..],
            &untitled[..],
            &newer_archive[..],
            &archived[..]
        ]
    );
    drop(workspace);

    let (opened, seen) = f.open(&target).await;
    assert_eq!(opened.snapshot.chat.folder.shared_with, complete);
    assert!(opened.snapshot.chat.links.is_empty());

    async fn refresh(seen: &Arc<Mutex<Vec<Value>>>, peers: &[chat_view::SharedChat]) {
        let expected = json!(peers);
        crate::wake::CHANGED.notify();
        wait_until("the open Chat publishes its new folder peers", || {
            seen.lock()
                .unwrap()
                .iter()
                .rev()
                .any(|event| event["chat"]["folder"]["shared_with"] == expected)
        })
        .await;
    }

    f.chats
        .set_retention(&archived, Retention::Trash)
        .await
        .unwrap();
    refresh(&seen, &complete[..3]).await;
    f.chats
        .set_retention(&archived, Retention::Restore)
        .await
        .unwrap();
    let restored_peers = expected_folder_peers(&f.core(), &target);
    refresh(&seen, &restored_peers).await;

    // Simulate an accepted link observation that the Workspace has yet to settle.
    let db = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    db.execute(
        "INSERT INTO chat_link_observations (chat_id, action, kind, target_id, source)
         VALUES (?1, 'explicit_link', 'ticket', ?2, 'cli')",
        [&target, &ticket.id],
    )
    .unwrap();
    drop(db);
    crate::wake::CHANGED.notify();
    wait_until("the unresolved link appears in the open Chat", || {
        seen.lock().unwrap().iter().any(|event| {
            event["chat"]["links"][0]["id"] == ticket.id
                && event["chat"]["folder"]["shared_with"] == json!(restored_peers)
        })
    })
    .await;

    std::fs::rename(&original, &moved).unwrap();
    f.chats.recheck_folders().await.unwrap();
    let missing_peers = expected_folder_peers(&f.core(), &target);
    wait_until("the open Chat sees its missing folder", || {
        seen.lock().unwrap().iter().any(|event| {
            event["chat"]["folder"]["missing"] == true
                && event["chat"]["folder"]["shared_with"] == json!(missing_peers)
        })
    })
    .await;
    f.chats
        .set_folder(&target, moved.to_str().unwrap())
        .await
        .unwrap();
    refresh(&seen, &[]).await;
    let (moved_view, _) = f.open(&target).await;
    assert!(!moved_view.snapshot.chat.folder.missing);
    assert!(moved_view.snapshot.chat.folder.shared_with.is_empty());

    std::fs::rename(&moved, &original).unwrap();
    let live = f.dir.path().join("workspace.sqlite3");
    f.chats
        .restore(backup, move |backup| {
            crate::chat_commands::replace_workspace(
                &live,
                &backup,
                &crate::html_preview::PreviewHost::default(),
                || ticketd_core::WorkspaceSession::for_file(&live),
            )
        })
        .await
        .unwrap();
    let (replacement, _) = f.open(&target).await;
    assert_eq!(replacement.snapshot.chat.folder.shared_with, complete);
    assert!(!replacement.snapshot.chat.folder.missing);
    assert!(replacement.snapshot.chat.links.is_empty());
}

fn expected_folder_peers(workspace: &Workspace, target: &str) -> Vec<chat_view::SharedChat> {
    let folder = workspace.chat(target).unwrap().execution_folder;
    let mut chats = workspace.list_chats(ChatListFilter::Active).unwrap();
    chats.extend(workspace.list_chats(ChatListFilter::Archived).unwrap());
    chats
        .into_iter()
        .filter(|chat| chat.id != target && chat.execution_folder == folder)
        .map(|chat| {
            let retention = chat_view::retention(&chat);
            chat_view::SharedChat {
                id: chat.id,
                title: chat.title.unwrap_or_else(|| "Untitled Chat".to_owned()),
                retention,
            }
        })
        .collect()
}

fn saved_folder_chat(workspace: &mut Workspace, title: Option<&str>, folder: &Path) -> String {
    workspace
        .create_chat(
            None,
            NewChat {
                title: title.map(str::to_owned),
                harness: "codex".to_owned(),
                execution_folder: folder.to_string_lossy().into_owned(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap()
        .id
}

#[tokio::test(start_paused = true)]
async fn a_project_can_be_linked_found_and_named_to_the_agent_without_moving_the_chat() {
    let f = Fixture::new().await;
    let store = f.dir.path().join("store");
    std::fs::create_dir_all(&store).unwrap();
    let project = f
        .core()
        .create_project("Storefront", store.to_str().unwrap())
        .unwrap();
    let link = || LinkRef {
        kind: LinkKind::Project,
        id: project.id.clone(),
    };
    assert_eq!(
        serde_json::from_value::<LinkRef>(json!({ "kind": "project", "id": project.id })).unwrap(),
        link()
    );
    // With nothing typed, the recently updated records are offered.
    let ticket = f.core().create_ticket("Recent work").unwrap();
    let recent = f.chats.search_records("").unwrap();
    assert!(
        recent.iter().any(|record| matches!(
            record,
            LinkedRecord::Ticket { id, .. } if *id == ticket.id
        )),
        "{recent:?}"
    );
    let found = f.chats.search_records("store").unwrap();
    assert_eq!(
        found,
        [LinkedRecord::Project {
            id: project.id.clone(),
            title: "Storefront".to_owned(),
            archived: false,
        }]
    );

    let id = f.chat().await;
    let folder = f.core().chat(&id).unwrap().execution_folder;
    f.chats.set_link(&id, link(), true).await.unwrap();

    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.links, found);
    assert_eq!(f.core().chat(&id).unwrap().execution_folder, folder);
    assert_eq!(opened.snapshot.chat.folder.path, folder);
    // The reference block the agent is given names it (worded in the host's tests).
    let linked = f.core().chat_linked_records(&id).unwrap();
    assert_eq!(linked[0].kind, ChatLinkKind::Project);

    f.chats.set_link(&id, link(), false).await.unwrap();
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.chat.links.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_plan_can_be_found_and_linked_to_an_existing_chat() {
    let f = Fixture::new().await;
    let plan = f.core().create_plan("Product launch").unwrap();
    f.core().change_plan(&plan.id, None, Some(true)).unwrap();
    let found = f.chats.search_records("LAUNCH").unwrap();
    assert_eq!(
        found,
        [LinkedRecord::Plan {
            id: plan.id.clone(),
            title: plan.name,
        }]
    );

    let id = f.chat().await;
    let link = serde_json::from_value(json!({ "kind": "plan", "id": plan.id })).unwrap();
    f.chats.set_link(&id, link, true).await.unwrap();

    let (reopened, _) = f.open(&id).await;
    assert_eq!(reopened.snapshot.chat.links, found);
}

/// #368: the header names the folder's Project and branch; a list row names the
/// harness, the Project and the linked tickets.
#[tokio::test(start_paused = true)]
async fn the_branch_is_read_again_when_the_window_regains_focus() {
    let f = Fixture::new().await;
    let folder = f.dir.path().join("web-app");
    std::fs::create_dir_all(folder.join(".git")).unwrap();
    std::fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let mut input = f.input("first");
    input.folder = Some(folder.to_string_lossy().into_owned());
    let id = f.chats.create(input).await.unwrap().chat_id;
    settle().await;
    let (_view, seen) = f.open(&id).await;
    // Switched outside ticketd while the window was in the background.
    f.chats.set_focused(false).await;
    std::fs::write(folder.join(".git/HEAD"), "ref: refs/heads/rate-limit\n").unwrap();
    f.chats.set_focused(true).await;
    settle().await;
    let branch = seen
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|change| change["kind"] == "chat")
        .map(|change| change["chat"]["folder"]["branch"]["name"].clone());
    assert_eq!(branch, Some(json!("rate-limit")));
}

#[tokio::test(start_paused = true)]
async fn a_chat_names_its_folders_project_and_branch_and_its_row_names_its_tickets() {
    let f = Fixture::new().await;
    let folder = f.dir.path().join("web-app");
    std::fs::create_dir_all(folder.join(".git")).unwrap();
    std::fs::write(
        folder.join(".git/HEAD"),
        "ref: refs/heads/rate-limit-logins\n",
    )
    .unwrap();
    let project = f
        .core()
        .create_project("Web App", folder.to_str().unwrap())
        .unwrap();
    let first = f.core().create_ticket("Rate-limit failed logins").unwrap();
    let second = f.core().create_ticket("Show the wait").unwrap();
    let mut input = f.input("first");
    input.folder = Some(folder.to_string_lossy().into_owned());
    input.links = [&first, &second]
        .map(|ticket| LinkRef {
            kind: LinkKind::Ticket,
            id: ticket.id.clone(),
        })
        .to_vec();
    let id = f.chats.create(input).await.unwrap().chat_id;
    settle().await;

    let (opened, _) = f.open(&id).await;
    let named = Some(ProjectRef {
        id: project.id.clone(),
        title: "Web App".to_owned(),
    });
    assert_eq!(opened.snapshot.chat.folder.project, named);
    // New Chat names the same Project for the folder before any Chat uses it.
    assert_eq!(
        f.chats.folder_project(folder.to_str().unwrap()).unwrap(),
        named
    );
    assert_eq!(
        opened.snapshot.chat.folder.branch,
        Some(BranchView {
            kind: "branch",
            name: Some("rate-limit-logins".to_owned())
        })
    );

    let rows = f.chats.list(ChatListFilter::Active).unwrap();
    let row = rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(row.harness_id, "codex");
    assert_eq!(row.project, named);
    let references: Vec<&str> = row.tickets.iter().map(|t| t.reference.as_str()).collect();
    assert_eq!(
        references,
        [first.reference.as_str(), second.reference.as_str()]
    );
    assert_eq!(row.tickets[0].status, "Todo");
}

#[tokio::test(start_paused = true)]
async fn project_archive_updates_open_chat_contexts_and_cached_rows_in_place() {
    let f = Fixture::new().await;
    let folder = f.dir.path().join("web-app");
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.to_string_lossy().into_owned();
    let mut workspace = f.core();
    let project = workspace.create_project("Web App", &folder).unwrap();
    let make_chat = |workspace: &mut Workspace, links| {
        workspace
            .create_chat(
                None,
                NewChat {
                    title: Some("Quiet".to_owned()),
                    harness: "codex".to_owned(),
                    execution_folder: folder.clone(),
                    folder_managed: false,
                    links,
                },
            )
            .unwrap()
            .id
    };
    let inferred = make_chat(&mut workspace, Vec::new());
    let explicit = make_chat(
        &mut workspace,
        vec![ChatLink {
            id: project.id.clone(),
            kind: ChatLinkKind::Project,
        }],
    );
    assert!(f.chats.refresh_projects().unwrap());
    let (_, inferred_feed) = f.open(&inferred).await;
    let (_, explicit_feed) = f.open(&explicit).await;
    settle().await;
    let (_, before, _) = f.chats.overview_digest().unwrap();
    assert!(
        before
            .iter()
            .all(|row| row.project.as_ref().unwrap().title == "Web App")
    );
    let built = f.chats.rows_built.load(Ordering::SeqCst);

    workspace.create_ticket("An unrelated ticket").unwrap();
    assert!(!f.chats.refresh_projects().unwrap());
    workspace.set_project_archived(&project.id, true).unwrap();
    assert!(f.chats.refresh_projects().unwrap());
    settle().await;

    let latest = |feed: &Mutex<Vec<Value>>| {
        let feed = feed.lock().unwrap();
        assert!(feed.iter().all(|change| change["kind"] != "resync"));
        feed.iter()
            .rev()
            .find(|change| change["kind"] == "chat")
            .unwrap()["chat"]
            .clone()
    };
    assert!(latest(&inferred_feed)["folder"]["project"].is_null());
    let explicit_state = latest(&explicit_feed);
    assert_eq!(explicit_state["links"][0]["title"], "Web App (archived)");
    assert_eq!(explicit_state["links"][0]["archived"], true);
    assert_eq!(
        explicit_state["folder"]["project"]["title"],
        "Web App (archived)"
    );
    let (_, rows, _) = f.chats.overview_digest().unwrap();
    assert!(
        rows.iter()
            .find(|row| row.id == inferred)
            .unwrap()
            .project
            .is_none()
    );
    assert_eq!(
        rows.iter()
            .find(|row| row.id == explicit)
            .unwrap()
            .project
            .as_ref()
            .unwrap()
            .title,
        "Web App (archived)"
    );
    assert_eq!(f.chats.rows_built.load(Ordering::SeqCst), built);

    workspace.set_project_archived(&project.id, false).unwrap();
    assert!(f.chats.refresh_projects().unwrap());
    settle().await;
    assert_eq!(
        latest(&inferred_feed)["folder"]["project"]["title"],
        "Web App"
    );
    assert_eq!(latest(&explicit_feed)["links"][0]["archived"], false);
}

fn failure(kind: ProblemKind) -> Problem {
    Problem {
        kind,
        message: "said by the harness".to_owned(),
        detail: None,
        resets_at: None,
    }
}

fn failed_turn(turn: &str, problem: Problem) -> EventKind {
    EventKind::TurnEnded {
        turn: NativeTurnId::new(turn),
        outcome: TurnOutcome::Failed(problem),
        submissions: Vec::new(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_failure_of_the_last_turn_is_told_as_past_and_a_live_one_is_not() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let kinds = [
        (ProblemKind::QuotaExhausted, ChatProblemKind::UsageLimit),
        (ProblemKind::LoginRequired, ChatProblemKind::NotSignedIn),
        (
            ProblemKind::PermissionUnavailable,
            ChatProblemKind::SandboxUnavailable,
        ),
        (ProblemKind::SessionInUse, ChatProblemKind::SessionInUse),
    ];
    for (turn, (kind, shown_as)) in kinds.into_iter().enumerate() {
        let turn = format!("turn-{}", turn + 1);
        f.emit(failed_turn(&turn, failure(kind))).await;
        let shown = f.wait_for_problem(&id, shown_as).await;
        assert!(shown.past, "{shown_as:?}");
        assert!(!shown.blocks_send, "{shown_as:?}");
        // It says why the last turn stopped; it does not stop the next message.
        f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
        settle().await;
        wait_until("the next message is submitted", || {
            f.submitted().len() == turn_number(&turn) + 1
        })
        .await;
    }

    // The same kind met when the harness cannot be started is the present state.
    f.emit(failed_turn("turn-5", failure(ProblemKind::Other)))
        .await;
    f.fake.lose_process().await;
    settle().await;
    f.fake.fail_next_open(failure(ProblemKind::LoginRequired));
    f.chats.send(&id, "blocked", SendMode::Auto).await.unwrap();
    let shown = f.wait_for_problem(&id, ChatProblemKind::NotSignedIn).await;
    assert!(!shown.past);
    assert!(shown.blocks_send);
    assert_eq!(shown.title, "Codex isn't signed in");
}

fn turn_number(turn: &str) -> usize {
    turn.trim_start_matches("turn-").parse().unwrap()
}

#[tokio::test(start_paused = true)]
async fn antigravity_sign_in_problem_supplies_the_command_and_only_additional_detail() {
    let antigravity = &ticketd_core::harnesses::ANTIGRAVITY;
    let f = Fixture::with_adapter(FakeAdapter::new(
        antigravity,
        Capabilities {
            steering: Capability::Unsupported {
                reason: "Antigravity queues messages".to_owned(),
            },
        },
    ))
    .await;
    for (message, expected_detail) in [
        (antigravity.sign_in_guidance, None),
        (
            "The credentials for this profile expired",
            Some("The credentials for this profile expired"),
        ),
    ] {
        f.fake.fail_next_open(Problem {
            message: message.to_owned(),
            ..failure(ProblemKind::LoginRequired)
        });
        let id = f
            .chats
            .create(f.input("First message"))
            .await
            .unwrap()
            .chat_id;
        wait_until("the failed sign-in saves the paused queue", || {
            f.core().chat(&id).unwrap().queue_paused
        })
        .await;
        let (opened, _) = f.open(&id).await;
        let chat = opened.snapshot.chat;
        let problem = chat.problem.unwrap();
        assert_eq!(problem.kind, ChatProblemKind::NotSignedIn);
        assert_eq!(problem.title, "Antigravity isn't signed in");
        assert_eq!(problem.command.as_deref(), Some("agy"));
        assert_eq!(problem.message.as_deref(), expected_detail);
        assert!(chat.queue_paused);
        assert_eq!(chat.queue[0].text, "First message");
    }
}

#[tokio::test]
async fn checking_again_recovers_chat_storage_without_sending_input() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("saved"),
        text: "Saved response".to_owned(),
    })
    .await;
    wait_until("the pre-failure response saves", || {
        f.core().chat_snapshot(&id, 20).unwrap().items.iter().any(
            |item| matches!(item, ChatItem::Message(message) if message.text == "Saved response"),
        )
    })
    .await;
    f.chats.send(&id, "queued", SendMode::Queue).await.unwrap();
    f.chats.resume_queue(&id).await.unwrap();

    f.storage_failed.store(true, Ordering::SeqCst);
    f.emit(EventKind::MessageCompleted {
        turn: turn(),
        item: NativeItemId::new("unsaved"),
        text: "Unsaved response".to_owned(),
    })
    .await;
    wait_until("Check again is offered after the storage failure", || {
        matches!(
            f.chats.live(&id).problem,
            Some(ChatProblem::StorageFailed { ref detail }) if detail.contains("Workspace I/O failed")
        )
    })
    .await;
    let error = f.chats.check_again(&id).await.unwrap_err();
    assert!(error.message.contains("Workspace I/O failed"));

    f.storage_failed.store(false, Ordering::SeqCst);
    let (opened, seen) = f.open(&id).await;
    assert_eq!(
        opened.snapshot.chat.problem.unwrap().kind,
        ChatProblemKind::Failed
    );

    assert!(!opened.snapshot.chat.saving_history);

    f.chats.check_again(&id).await.unwrap();
    wait_until(
        "the interrupted Turn's recovery card replaces the live storage problem",
        || {
            seen.lock()
                .unwrap()
                .iter()
                .any(|update| update["kind"] == "chat" && update["chat"]["problem"]["past"] == true)
        },
    )
    .await;
    let (opened, _) = f.open(&id).await;
    let recovery = opened.snapshot.chat.problem.unwrap();
    assert!(recovery.past);
    assert!(!recovery.blocks_send);
    assert_eq!(recovery.title, "Stopped when Chat storage failed");
    assert_eq!(opened.snapshot.chat.queue[0].text, "queued");
    assert_eq!(f.submitted(), ["first"]);
    assert_eq!(f.fake.opens().len(), 1);
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item, Item::Response { text, .. } if text == "Saved response"
    )));
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item, Item::Response { text, .. } if text == "Unsaved response"
    )));
    let stopped = f.core().chat_latest_turn(&id).unwrap().unwrap();
    assert_eq!(stopped.state, ChatTurnState::Unknown);
    assert_eq!(
        TurnEnding::of(&stopped),
        Some(TurnEnding::StoppedByTicketd(StopReason::StorageFailed)),
    );

    f.chats.resume_queue(&id).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_submissions(2))
        .await
        .expect("resuming the queue sends the waiting input");
    assert_eq!(f.submitted(), ["first", "queued"]);
}

#[tokio::test(start_paused = true)]
async fn checking_again_after_a_past_sign_in_failure_reports_what_the_probe_finds() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.emit(failed_turn("turn-1", failure(ProblemKind::LoginRequired)))
        .await;
    let (_, seen) = f.open(&id).await;
    let row = |f: &Fixture| f.chats.list(ChatListFilter::Active).unwrap().remove(0);
    assert_eq!(row(&f).problem, Some(ChatProblemKind::NotSignedIn));
    assert!(
        row(&f).problem_past,
        "the row says it as the last turn's too"
    );
    assert!(row(&f).needs_you, "the failed turn still needs action");

    // Still signed out: the check says so and the notice stays.
    let installed = |login| Inspection::Installed {
        executable: PathBuf::from("harness"),
        version: Some("1.0".to_owned()),
        login,
        capabilities: ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unknown {
                reason: String::new(),
            },
        },
    };
    f.fake.set_inspection(installed(LoginState::SignedOut));
    assert!(f.chats.check_again(&id).await.is_err());
    // A sign-in the probe cannot see is not taken as being in order.
    f.fake.set_inspection(installed(LoginState::Unknown));
    let unseen = f.chats.check_again(&id).await.unwrap_err();
    assert!(unseen.message.contains("cannot check"), "{unseen:?}");
    let (opened, _) = f.open(&id).await;
    assert_eq!(
        opened.snapshot.chat.problem.map(|p| p.kind),
        Some(ChatProblemKind::NotSignedIn)
    );

    // Signing in fixes the condition. The failed turn still needs a decision.
    f.fake.set_inspection(installed(LoginState::SignedIn));
    f.chats.check_again(&id).await.unwrap();
    settle().await;
    assert_eq!(seen.lock().unwrap().last().unwrap()["kind"], "resync");
    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.problem, None);
    assert_eq!(opened.snapshot.chat.activity, "failed");
    assert_eq!(row(&f).problem, None);
    assert!(
        row(&f).needs_you,
        "looking at the failed turn leaves it waiting"
    );
    assert_eq!(row(&f).status.word, "Failed");
    assert_eq!(f.submitted(), ["first"], "checking sent nothing");

    // A later turn that fails the same way is told again.
    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    settle().await;
    f.emit(failed_turn("turn-2", failure(ProblemKind::LoginRequired)))
        .await;
    // The end of the turn is saved in the background, and a save that meets another one
    // still writing is tried again after 125 ms, so wait for the Workspace to hold it.
    wait_until("the second failure is saved to the Workspace", || {
        f.core()
            .chat_latest_turn(&id)
            .unwrap()
            .is_some_and(|turn| turn.native_turn_id.as_deref() == Some("turn-2"))
    })
    .await;
    let (opened, _) = f.open(&id).await;
    assert_eq!(
        opened.snapshot.chat.problem.map(|p| p.kind),
        Some(ChatProblemKind::NotSignedIn)
    );
}

#[tokio::test(start_paused = true)]
async fn a_usage_limit_shows_its_reset_time_when_the_provider_gave_one() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let mut limit = failure(ProblemKind::QuotaExhausted);
    limit.resets_at = Some(1_730_948_100);
    f.emit(failed_turn("turn-1", limit)).await;
    let (opened, _) = f.open(&id).await;
    let shown = opened.snapshot.chat.problem.unwrap();
    assert_eq!(
        (shown.kind, shown.past),
        (ChatProblemKind::UsageLimit, true)
    );
    assert_eq!(shown.resets_at, Some(1_730_948_100));

    // Without a reset time from the provider there is none to show.
    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    settle().await;
    f.emit(failed_turn("turn-2", failure(ProblemKind::QuotaExhausted)))
        .await;
    let (opened, _) = f.open(&id).await;
    let shown = opened.snapshot.chat.problem.unwrap();
    assert_eq!(
        (shown.kind, shown.resets_at),
        (ChatProblemKind::UsageLimit, None)
    );
}

#[tokio::test(start_paused = true)]
async fn schedule_continue_validates_time_keeps_tray_alive_and_fires_once_without_rescheduling() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let mut limit = failure(ProblemKind::QuotaExhausted);
    limit.resets_at = Some(1_730_948_100);
    f.emit(failed_turn("turn-1", limit)).await;
    settle().await;

    // Invalid and past reset times are refused.
    assert!(f.chats.schedule_continue(&id, "not-a-time").await.is_err());
    assert!(
        f.chats
            .schedule_continue(&id, "2020-01-01T00:00:00Z")
            .await
            .is_err()
    );

    let future = chrono::Utc::now() + chrono::Duration::hours(2);
    let future_str = future.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    f.chats.schedule_continue(&id, &future_str).await.unwrap();
    let (opened, _) = f.open(&id).await;
    assert_eq!(
        opened.snapshot.chat.continue_at.as_deref(),
        Some(future_str.as_str())
    );
    assert!(f.chats.continues_scheduled());
    assert_eq!(
        close_action(
            f.chats.stopping(),
            f.chats.automations_on() || f.chats.continues_scheduled()
        ),
        CloseAction::KeepRunning
    );
    // Scheduled continuation does not count as active work for Quit confirmation.
    assert_eq!(f.chats.stopping(), Stopping::default());

    // Cancel clears it and allows exiting when the window closes.
    f.chats.cancel_continue(&id).await.unwrap();
    assert!(!f.chats.continues_scheduled());
    assert_eq!(
        close_action(
            f.chats.stopping(),
            f.chats.automations_on() || f.chats.continues_scheduled()
        ),
        CloseAction::Exit
    );

    // Re-schedule: does not fire early, fires once when due, marks turn TicketdContinue,
    // and never reschedules automatically when hit by the usage limit again.
    f.chats.schedule_continue(&id, &future_str).await.unwrap();
    let before = future - chrono::Duration::minutes(1);
    assert_eq!(f.chats.continue_due_at(before).await.unwrap(), 0);
    assert!(f.chats.continues_scheduled());

    let submissions_before = f.fake.written().len();
    assert_eq!(f.chats.continue_due_at(future).await.unwrap(), 1);
    settle().await;
    assert!(!f.chats.continues_scheduled());
    assert_eq!(f.chats.continue_due_at(future).await.unwrap(), 0);
    let new_submissions: Vec<_> = f
        .fake
        .written()
        .into_iter()
        .skip(submissions_before)
        .filter_map(|command| match command {
            Written::Submit(sub) => Some(sub),
            _ => None,
        })
        .collect();
    assert_eq!(new_submissions.len(), 1);
    assert_eq!(new_submissions[0].text, "Continue where you left off.");

    // Second usage limit returns the card with the new reset time without rescheduling.
    wait_until("continuation turn started", || {
        f.core()
            .chat_latest_turn(&id)
            .ok()
            .flatten()
            .is_some_and(|turn| turn.state == ticketd_core::ChatTurnState::Active)
    })
    .await;
    let continued_native = f
        .core()
        .chat_latest_turn(&id)
        .unwrap()
        .unwrap()
        .native_turn_id
        .unwrap();
    let mut second_limit = failure(ProblemKind::QuotaExhausted);
    second_limit.resets_at = Some(1_900_000_000);
    f.emit(failed_turn(&continued_native, second_limit)).await;
    wait_until("continuation turn failed", || {
        f.core()
            .chat_latest_turn(&id)
            .ok()
            .flatten()
            .is_some_and(|turn| turn.state == ticketd_core::ChatTurnState::Failed)
    })
    .await;
    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.continue_at, None);
    let shown = opened.snapshot.chat.problem.unwrap_or_else(|| {
        panic!(
            "expected usage limit problem; activity={}, items={:?}",
            opened.snapshot.chat.activity, opened.snapshot.items
        )
    });
    assert_eq!(shown.kind, ChatProblemKind::UsageLimit);
    assert_eq!(shown.resets_at, Some(1_900_000_000));
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Turn { origin: Some(origin), .. } if origin.by == "ticketd_continue"
    )));
}

#[tokio::test(start_paused = true)]
async fn an_unavailable_capability_is_a_notice_line_and_never_hides_why_a_turn_stopped() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.emit(EventKind::Notice {
        turn: Some(NativeTurnId::new("turn-1")),
        kind: NoticeKind::CapabilityUnavailable,
        message: "Codex could not start the MCP server github: exited with 1".to_owned(),
        detail: None,
    })
    .await;

    // It is a line in the conversation that names what is unavailable; it is not the
    // Chat's problem, and the Chat keeps working and is not counted.
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Marker { reason: "warning", message: Some(said), .. }
            if said == "Codex could not start the MCP server github: exited with 1"
    )));
    assert_eq!(opened.snapshot.chat.problem, None);
    assert_eq!(opened.snapshot.chat.activity, "working");
    assert_eq!(f.chats.overview().unwrap().needs_you, 0);

    // A usage limit that then stops the turn is still told, with its reset time.
    let mut limit = failure(ProblemKind::QuotaExhausted);
    limit.resets_at = Some(1_730_948_100);
    f.emit(failed_turn("turn-1", limit)).await;
    let (opened, _) = f.open(&id).await;
    let shown = opened.snapshot.chat.problem.unwrap();
    assert_eq!(
        (shown.kind, shown.past),
        (ChatProblemKind::UsageLimit, true)
    );
    assert_eq!(shown.resets_at, Some(1_730_948_100));

    // Reading a sign-in failure leaves it in Needs you until the person acts.
    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    settle().await;
    f.emit(failed_turn("turn-2", failure(ProblemKind::LoginRequired)))
        .await;
    let (opened, _) = f.open(&id).await;
    let shown = opened.snapshot.chat.problem.unwrap();
    assert_eq!(
        (shown.kind, shown.past),
        (ChatProblemKind::NotSignedIn, true)
    );
    assert!(shown.command.is_some(), "the harness's own sign-in command");
    let row = f.chats.list(ChatListFilter::Active).unwrap().remove(0);
    assert_eq!(
        (row.problem, row.needs_you),
        (Some(ChatProblemKind::NotSignedIn), true)
    );
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);
}

#[tokio::test(start_paused = true)]
async fn a_refused_resend_asks_the_person_again_and_says_what_happened() {
    let f = Fixture::new().await;
    f.fake.script_submit(SubmitReply::LoseProcess);
    let id = f.chats.create(f.input("first")).await.unwrap().chat_id;
    settle().await;
    let (opened, _) = f.open(&id).await;
    let message_id = opened.snapshot.chat.problem.unwrap().message_id.unwrap();
    f.fake
        .script_submit(SubmitReply::Reject("busy elsewhere".to_owned()));

    let resend = UncertainDecision::Resend;
    f.chats
        .resolve_uncertain(&id, &message_id, resend)
        .await
        .unwrap();
    let workspace = f.core();
    wait_until("the Workspace records the refused resend", || {
        workspace.chat_snapshot(&id, 10).is_ok_and(|snapshot| {
            snapshot.items.iter().any(|item| {
                matches!(item, ChatItem::Message(message)
                if message.id == message_id && message.attempts.last().is_some_and(|attempt| {
                    attempt.delivery == ChatDelivery::Rejected
                }))
            })
        })
    })
    .await;

    let (opened, _) = f.open(&id).await;
    // The first attempt may still have arrived: the message does not read "Not sent".
    assert_eq!(user_deliveries(&opened), ["uncertain"]);
    let problem = opened.snapshot.chat.problem.unwrap();
    assert_eq!(problem.kind, ChatProblemKind::UncertainDelivery);
    assert_eq!(problem.message_id.as_deref(), Some(message_id.as_str()));
    let said = problem.message.unwrap();
    assert!(said.contains("busy elsewhere"), "{said}");
    assert!(!said.contains("queue"), "{said}");
    assert!(opened.snapshot.chat.queue.is_empty());
    assert_eq!(f.chats.overview().unwrap().needs_you, 1);

    // The person can decide again; setting it aside sends nothing more.
    let discard = UncertainDecision::Discard;
    f.chats
        .resolve_uncertain(&id, &message_id, discard)
        .await
        .unwrap();
    let host = f.chats.host().unwrap();
    wait_until("the refused resend has finished saving its pause", || {
        host.live().get(&id).is_some_and(|live| !live.saving)
    })
    .await;
    f.chats.resume_queue(&id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    let (opened, _) = f.open(&id).await;
    assert_eq!(user_deliveries(&opened), ["set_aside"]);
    assert_eq!(f.submitted(), ["first", "first"]);
    let said = opened.snapshot.chat.problem.and_then(|p| p.message);
    assert!(!said.unwrap_or_default().contains("back in the queue"));
}

#[tokio::test(start_paused = true)]
async fn restore_does_not_replace_the_workspace_while_a_harness_is_still_opening() {
    let f = Fixture::new().await;
    let open = f.fake.hold_next_open();
    let chat = f.chat().await;
    let backup = f.dir.path().join("valid.ticketd-backup");
    assert!(f.core().backup(&backup).unwrap());

    let refused = f
        .chats
        .restore(backup, |_| panic!("restore replaced the workspace"))
        .await
        .unwrap_err();
    assert!(refused.contains("still opening or stopping"), "{refused}");
    assert!(f.fake.opens().is_empty());
    assert_eq!(f.core().chat_queue(&chat).unwrap()[0].text, "first");

    open.send(()).unwrap();
    settle().await;
    assert!(matches!(f.fake.written().as_slice(), [Written::Close(_)]));
    f.chats.resume_queue(&chat).await.unwrap();
    wait_until("the held message has been sent", || {
        !f.submitted().is_empty()
    })
    .await;
    assert_eq!(f.submitted(), ["first"]);
}

#[tokio::test(start_paused = true)]
async fn a_backup_that_cannot_be_restored_stops_no_chat() {
    let f = Fixture::new().await;
    f.chat().await;
    let not_a_backup = f.dir.path().join("notes.txt");
    std::fs::write(&not_a_backup, "not a database").unwrap();
    // Each refusal is a sentence for a person, as the restore review words it.
    let backups = [
        (
            f.dir.path().join("missing.ticketd-backup"),
            "That backup file wasn't found.",
        ),
        (not_a_backup, "This isn't a ticketd backup."),
        (
            f.dir.path().join("workspace.sqlite3"),
            "This is the current workspace.",
        ),
    ];

    for (backup, reason) in backups {
        let refused = f
            .chats
            .restore(backup.clone(), |_| {
                Err(ticketd_core::Error::Backup("replaced".into()))
            })
            .await
            .unwrap_err();

        assert_eq!(refused, reason, "{backup:?}");
        assert_eq!(f.chats.working(), 1, "{backup:?} stopped the Chat");
    }
    assert!(
        !f.fake
            .written()
            .iter()
            .any(|written| matches!(written, Written::Close(_)))
    );
}

/// What a backup lacks is more than tables (columns, triggers and unique indexes too),
/// so the refusal names it without calling it one kind of thing.
#[test]
fn an_incomplete_backup_is_refused_listing_what_it_lacks_without_calling_it_tables() {
    let reason = refusal(BackupCheck::MissingTables {
        tables: vec!["notes".to_owned(), "chat_turns.ending".to_owned()],
    });

    assert_eq!(
        reason.as_deref(),
        Some("This backup is incomplete. It is missing: notes, chat_turns.ending.")
    );
}

#[test]
fn a_restore_that_replaced_the_data_is_a_success_whatever_followed_it() {
    let safety = || Some(PathBuf::from("/backups/safety.sqlite3"));
    let clean = restore_outcome(safety(), None, Ok(()), 0);
    assert_eq!(
        clean.safety_path.as_deref(),
        Some("/backups/safety.sqlite3")
    );
    assert_eq!(clean.warning, None);

    let unstopped = restore_outcome(safety(), None, Ok(()), 2);
    assert_eq!(
        unstopped.safety_path.as_deref(),
        Some("/backups/safety.sqlite3")
    );
    assert!(unstopped.warning.unwrap().contains("2 Chat"));

    let unchecked = restore_outcome(
        safety(),
        Some("The final Workspace directory sync failed.".into()),
        Err(failed("disk")),
        1,
    );
    assert_eq!(
        unchecked.safety_path.as_deref(),
        Some("/backups/safety.sqlite3")
    );
    let warning = unchecked.warning.unwrap();
    assert!(
        warning.contains("sync failed") && warning.contains("disk") && warning.contains("1 Chat")
    );

    let into_empty = restore_outcome(None, None, Ok(()), 0);
    assert_eq!(into_empty.safety_path, None);
    assert_eq!(into_empty.warning, None);
    let encoded = serde_json::to_value(&into_empty).unwrap();
    assert!(encoded.get("safety_path").is_none(), "{encoded}");
}

fn responses<'a>(changes: &'a [Value], item: &str) -> Vec<&'a str> {
    changes
        .iter()
        .filter(|change| {
            change["item"]["kind"] == "response"
                && change["item"]["id"]
                    .as_str()
                    .is_some_and(|id| id.ends_with(item))
        })
        .map(|change| change["item"]["state"].as_str().unwrap())
        .collect()
}

/// L1, L2: a turn that starts after the view attached streams as streaming, its
/// working line counts from its own start, and a turn that ended leaves no response
/// reading as cut off.
#[tokio::test(start_paused = true)]
async fn a_turn_started_after_the_view_attached_streams_and_times_from_its_own_start() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let (_, seen) = f.open(&id).await;
    // A Chat change while turn-1 is active, so the view holds the Chat with that turn.
    f.chats
        .set_retention(&id, Retention::Archive)
        .await
        .unwrap();
    settle().await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    tokio::time::sleep(Duration::from_millis(20)).await;

    f.chats.send(&id, "second", SendMode::Auto).await.unwrap();
    settle().await;
    f.emit(EventKind::TextDelta {
        turn: NativeTurnId::new("turn-2"),
        item: NativeItemId::new("m2"),
        text: "Hel".to_owned(),
    })
    .await;
    // Past a checkpoint: the stored, unfinished text reaches the view as a record.
    tokio::time::sleep(Duration::from_secs(2)).await;

    let changes = seen.lock().unwrap().clone();
    let current = f.core().chat(&id).unwrap().active_turn.unwrap();
    let chat = changes.iter().rev().find(|c| c["kind"] == "chat").unwrap();
    assert_eq!(chat["chat"]["doing"]["since"], json!(current.started_at));
    let states = responses(&changes, ":m2");
    assert!(states.len() >= 2, "streamed and checkpointed: {states:?}");
    assert!(
        states.iter().all(|state| *state == "streaming"),
        "{states:?}"
    );

    // The harness ended the turn without a final text: nothing was lost, so it is
    // complete, not "Incomplete".
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Interrupted,
        submissions: Vec::new(),
    })
    .await;
    let changes = seen.lock().unwrap().clone();
    assert_eq!(responses(&changes, ":m2").last(), Some(&"complete"));
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::Response { state: "complete", text, .. } if text == "Hel"
    )));
}

/// L3: what the agent changed in ticketd during a turn is a records row after the turn
/// and the list row's latest change.
#[tokio::test(start_paused = true)]
async fn what_the_agent_changed_in_ticketd_is_shown_after_its_turn_and_on_the_list() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Reset email").unwrap();
    let id = f.chat().await;
    let (_, seen) = f.open(&id).await;
    let moved = ticketd_core::TicketPatch {
        status: Some(ticketd_core::Status::InProgress),
        editing_agent: Some("codex".into()),
        ..Default::default()
    };
    f.core().change_ticket(&ticket.reference, moved).unwrap();
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;

    let status = json!({
        "kind": "status",
        "reference": ticket.reference,
        "title": "Reset email",
        "from": "Todo",
        "to": "In progress",
    });
    let changes = seen.lock().unwrap().clone();
    let records = changes
        .iter()
        .find(|change| change["item"]["kind"] == "records")
        .expect("a records row");
    assert_eq!(records["item"]["changes"], json!([status]));
    assert_eq!(records["item"]["net"], json!([status]));
    let rows = f.chats.list(ChatListFilter::Active).unwrap();
    assert_eq!(
        serde_json::to_value(&rows[0]).unwrap()["first_change"],
        status
    );

    // Trashed since, the receipt says so instead of linking it.
    f.core().set_trashed(&ticket.reference, true, None).unwrap();
    let (opened, _) = f.open(&id).await;
    let gone = opened.snapshot.items.iter().find_map(|item| match item {
        Item::Records { gone, net_gone, .. } => Some((gone.clone(), net_gone.clone())),
        _ => None,
    });
    assert_eq!(gone, Some((vec![Some("trashed")], vec![Some("trashed")])));
}

/// A turn longer than the list row's history window still counts its changed files:
/// its turn record is read on its own, not from that window.
#[tokio::test(start_paused = true)]
async fn a_long_turn_still_says_how_many_files_it_changed_on_the_list() {
    use ticketd_chat_host::{FileChange, FileChangeKind};
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.append_completed_steps(&id, SUMMARY_ITEMS + 5);
    f.emit(EventKind::FilesChanged {
        turn: turn(),
        files: vec![FileChange {
            path: "/work/src/limiter.ts".to_owned(),
            kind: FileChangeKind::Added,
            added_lines: Some(48),
            removed_lines: Some(0),
            confirmed: true,
        }],
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    let rows = f.chats.list(ChatListFilter::Active).unwrap();
    let row = rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(row.status.detail.as_deref(), Some("1 file changed"));
}

/// A failed turn older than the list row's history window is still the Chat's last
/// turn: the row tells it, so "Check again" must be able to clear it.
#[tokio::test(start_paused = true)]
async fn checking_again_clears_a_failed_turn_older_than_the_history_window() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.emit(failed_turn("turn-1", failure(ProblemKind::LoginRequired)))
        .await;
    f.wait_for_turn(&id, ChatTurnState::Failed).await;
    f.append_completed_steps(&id, SUMMARY_ITEMS + 5);
    let row = |f: &Fixture| f.chats.list(ChatListFilter::Active).unwrap().remove(0);
    assert_eq!(row(&f).problem, Some(ChatProblemKind::NotSignedIn));

    f.fake.set_inspection(Inspection::Installed {
        executable: PathBuf::from("harness"),
        version: Some("1.0".to_owned()),
        login: LoginState::SignedIn,
        capabilities: ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unknown {
                reason: String::new(),
            },
        },
    });
    f.chats.check_again(&id).await.unwrap();
    settle().await;
    assert_eq!(row(&f).problem, None, "the probe cleared what the row told");
}

#[tokio::test(start_paused = true)]
async fn a_linked_record_in_trash_is_named_as_such() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Reset email").unwrap();
    let mut input = f.input("first");
    input.links = vec![LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id.clone(),
    }];
    let id = f.chats.create(input).await.unwrap().chat_id;
    settle().await;
    f.core().set_trashed(&ticket.reference, true, None).unwrap();
    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.trashed_links, [ticket.id]);
}

fn user_items(changes: &[Value]) -> Vec<(String, String)> {
    changes
        .iter()
        .filter(|change| change["kind"] == "item" && change["item"]["kind"] == "user")
        .map(|change| {
            let item = &change["item"];
            (
                item["text"].as_str().unwrap().to_owned(),
                item["delivery"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn last_queue(changes: &[Value]) -> Option<Value> {
    let chat = changes
        .iter()
        .rev()
        .find(|change| change["kind"] == "chat")?;
    Some(chat["chat"]["queue"].clone())
}

/// U15: a message sent into a failed Chat waits only for its session to open; it reads
/// as being sent, not as an item of the person's queue, and the queue stays paused.
#[tokio::test(start_paused = true)]
async fn a_message_waiting_for_its_session_to_open_reads_as_sending_not_queued() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.fake.lose_process().await;
    settle().await;
    f.chats.send(&id, "kept", SendMode::Queue).await.unwrap();
    settle().await;
    let (_, seen) = f.open(&id).await;

    let opening = f.fake.hold_next_open();
    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    settle().await;

    let changes = seen.lock().unwrap().clone();
    assert_eq!(
        user_items(&changes),
        [("again".to_owned(), "sending".to_owned())]
    );
    let queue = last_queue(&changes).unwrap();
    let texts: Vec<_> = queue
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["text"].clone())
        .collect();
    assert_eq!(texts, [json!("kept")], "explicit queue items stay queued");
    let (opened, _) = f.open(&id).await;
    assert!(
        opened.snapshot.chat.queue_paused,
        "the paused queue stays paused"
    );
    assert_eq!(opened.snapshot.chat.queue.len(), 1);
    assert_eq!(user_deliveries(&opened).last(), Some(&"sending"));

    opening.send(()).unwrap();
    settle().await;
    assert_eq!(f.submitted(), ["first", "again"], "nothing else is sent");
}

/// U15: when the session does not open, the message is back in the visible queue and
/// is no longer told as being sent; nothing resends it.
#[tokio::test(start_paused = true)]
async fn a_message_whose_session_did_not_open_is_back_in_the_queue() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.fake.lose_process().await;
    settle().await;
    let (_, seen) = f.open(&id).await;

    let opening = f.fake.hold_next_open();
    f.fake.fail_next_open(failure(ProblemKind::Other));
    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    settle().await;
    opening.send(()).unwrap();
    settle().await;

    assert_eq!(seen.lock().unwrap().last().unwrap()["kind"], "resync");
    let (opened, _) = f.open(&id).await;
    let texts: Vec<_> = opened
        .snapshot
        .chat
        .queue
        .iter()
        .map(|q| q.text.as_str())
        .collect();
    assert_eq!(texts, ["again"]);
    assert!(!user_deliveries(&opened).contains(&"sending"));
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(f.submitted(), ["first"], "nothing is resent automatically");
}

#[tokio::test(start_paused = true)]
async fn contact_lost_mid_turn_offers_recovery_without_claiming_failure() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("m1"),
        text: "Half an ans".to_owned(),
    })
    .await;
    f.fake.lose_process().await;
    f.wait_for_turn(&id, ChatTurnState::Unknown).await;

    let (opened, _) = f.open(&id).await;
    let markers = opened
        .snapshot
        .items
        .iter()
        .filter(|item| matches!(item, Item::Marker { message: Some(text), .. } if text.starts_with("Contact with")))
        .count();
    assert_eq!(markers, 1);
    assert_eq!(opened.snapshot.chat.activity, "interrupted");
    let problem = opened
        .snapshot
        .chat
        .problem
        .expect("interrupted Turn recovery card");
    assert_eq!(problem.kind, ChatProblemKind::Failed);
    assert_eq!(problem.title, "Turn interrupted");
    assert!(problem.past);
    assert!(!problem.blocks_send);
}

/// L9: a Chat's folder that goes missing, or comes back, is seen when ticketd checks
/// folders again (window focus, "Check again"): open views and the list follow from the
/// Chat change log, with nothing else having to change first.
#[tokio::test(start_paused = true)]
async fn a_folder_that_comes_back_clears_the_missing_folder_state() {
    let f = Fixture::new().await;
    let folder = f.dir.path().join("work");
    std::fs::create_dir(&folder).unwrap();
    let mut input = f.input("first");
    input.folder = Some(folder.to_string_lossy().into_owned());
    let id = f.chats.create(input).await.unwrap().chat_id;
    settle().await;
    let (_, seen) = f.open(&id).await;
    let shown = |seen: &Arc<Mutex<Vec<Value>>>| {
        let seen = seen.lock().unwrap();
        let chat = seen.iter().rev().find(|change| change["kind"] == "chat");
        chat.map(|change| change["chat"]["problem"]["kind"].clone())
    };
    // The list is fetched again when the digest moves.
    let before = f.chats.digest();

    let moved = f.dir.path().join("moved");
    std::fs::rename(&folder, &moved).unwrap();
    f.chats.recheck_folders().await.unwrap();
    settle().await;
    assert_eq!(shown(&seen), Some(json!("folder_missing")));
    // With the folder gone there is nothing to type into.
    let has_composer = seen
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|change| change["kind"] == "chat")
        .map(|change| change["chat"]["has_composer"].clone());
    assert_eq!(has_composer, Some(json!(false)));
    let missing = f.chats.digest();
    assert_ne!(missing, before);

    std::fs::rename(&moved, &folder).unwrap();
    f.chats.recheck_folders().await.unwrap();
    settle().await;
    assert_eq!(shown(&seen), Some(Value::Null));
    assert_ne!(f.chats.digest(), missing);
    // Nothing changed since: checking again logs nothing.
    let settled = f.chats.digest();
    f.chats.recheck_folders().await.unwrap();
    assert_eq!(f.chats.digest(), settled);
}

#[test]
fn an_incompatible_harness_says_what_was_found_and_needed_once() {
    let status = harness_status(
        &ticketd_core::harnesses::CODEX,
        Inspection::Incompatible {
            executable: PathBuf::from("/opt/bin/codex"),
            version: Some("codex-cli 0.150.0".to_owned()),
            requirement: "Codex 0.163.0 or newer".to_owned(),
        },
    );
    assert_eq!(status.status, HarnessState::Incompatible);
    assert_eq!(
        status.message.as_deref(),
        Some("Found Codex 0.150.0 at `/opt/bin/codex`. ticketd needs Codex 0.163.0 or newer.")
    );
    assert_eq!(status.path.as_deref(), Some("/opt/bin/codex"));
    assert_eq!(status.version.as_deref(), Some("0.150.0"));
    assert_eq!(version_number("2.1.322 (Claude Code)"), "2.1.322");
}

/// Spec 21.3: a Chat in view never turns unread; any other one does until opened.
#[tokio::test(start_paused = true)]
async fn a_turn_that_ends_out_of_view_is_unread_until_the_chat_is_opened() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let row = |f: &Fixture| f.chats.list(ChatListFilter::Active).unwrap().remove(0);
    assert_eq!(row(&f).status.rank, Rank::Working);
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    assert_eq!(row(&f).status.rank, Rank::Done);
    assert_eq!(f.chats.overview().unwrap().unread, 1);

    let (_view, _) = f.open(&id).await;
    assert_eq!(row(&f).status.rank, Rank::Idle);
    assert_eq!(f.chats.overview().unwrap().unread, 0);
    assert_eq!(f.chats.in_view(), HashSet::from([id.clone()]));

    // Mark as unread, and mute: the row keeps its words, the dot comes back.
    f.chats.mark_unread(&id).await.unwrap();
    f.chats.set_muted(&id, true).await.unwrap();
    let marked = row(&f);
    assert!(marked.status.unread() && marked.muted);

    // Another turn ends while the Chat is open and the window has focus: seen.
    f.chats.send(&id, "again", SendMode::Auto).await.unwrap();
    settle().await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    assert!(!row(&f).status.unseen);

    // The window lost focus: the open Chat is not in view.
    f.chats.set_focused(false).await;
    assert!(f.chats.in_view().is_empty());
}

#[tokio::test]
async fn an_unseen_outcome_retries_after_a_writer_releases_only_while_in_view() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;
    let core = f.core();
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);

    let writer = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (first, _) = f.open(&id).await;
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);
    let checked_out = Ok(f.chats.workspace().unwrap());
    f.chats.close(first.subscription);
    writer.execute_batch("ROLLBACK").unwrap();
    assert!(
        f.chats
            .apply_pending_seen(first.subscription, checked_out)
            .is_none()
    );
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);

    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (_visible, _) = f.open(&id).await;
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);
    assert!(seen_workspace_locked(
        &f.chats.mark_read(&id).await.unwrap_err()
    ));
    assert!(seen_workspace_locked(
        &f.chats.mark_unread(&id).await.unwrap_err()
    ));
    writer.execute_batch("ROLLBACK").unwrap();
    wait_until("the open Chat marks the outcome seen", || {
        core.chat(&id).unwrap().seen_through > 0
    })
    .await;
}

#[tokio::test]
async fn a_pending_seen_write_retries_when_restore_leaves_the_original_feed() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;

    let writer = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (visible, _) = f.open(&id).await;
    let checked_out = Ok(f.chats.workspace().unwrap());

    lock(&f.chats.restore_state).replacing = true;
    let restore = RestoreAdmission(&f.chats);
    writer.execute_batch("ROLLBACK").unwrap();
    assert!(
        f.chats
            .apply_pending_seen(visible.subscription, checked_out)
            .is_none()
    );
    f.chats.retry_seen(visible.subscription, &id).await;
    assert!(
        *lock(&f.chats.feeds)[&visible.subscription]
            .seen_retry
            .borrow()
    );
    let core = f.core();
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);

    drop(restore);
    wait_until("the original open Chat retries its seen write", || {
        core.chat(&id).unwrap().seen_through > 0
    })
    .await;
}

#[tokio::test]
async fn a_failed_restore_reopens_the_original_chat_and_marks_its_outcome_seen() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;

    let mut core = f.core();
    let backup = f.dir.path().join("valid.ticketd-backup");
    assert!(core.backup(&backup).unwrap());
    let writer = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (original, changes) = f.open(&id).await;
    assert!(original.snapshot.chat.unseen);

    let (started, replacing) = oneshot::channel();
    let (finish, finishing) = oneshot::channel();
    let chats = f.chats.clone();
    let restore = tokio::spawn(async move {
        chats
            .restore(backup, move |_| {
                started.send(()).unwrap();
                let _ = finishing.blocking_recv();
                Err(ticketd_core::Error::Backup("replacement failed".into()))
            })
            .await
    });
    wait_until("restore stops admitting Chats", || {
        matches!(f.chats.automation_host(), Err(HostError::Restoring))
    })
    .await;
    writer.execute_batch("ROLLBACK").unwrap();
    tokio::time::timeout(Duration::from_secs(10), replacing)
        .await
        .unwrap()
        .unwrap();

    wait_until("the original host subscription closes", || {
        !lock(&f.chats.feeds).contains_key(&original.subscription)
    })
    .await;
    let resync_count = || {
        changes
            .lock()
            .unwrap()
            .iter()
            .filter(|change| change["kind"] == "resync")
            .count()
    };
    assert_eq!(resync_count(), 0);
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);

    finish.send(()).unwrap();
    assert!(
        restore
            .await
            .unwrap()
            .unwrap_err()
            .contains("replacement failed")
    );
    wait_until("the original view can resync", || resync_count() > 0).await;
    assert_eq!(resync_count(), 1);
    let (reopened, _) = f.open(&id).await;
    assert!(!reopened.snapshot.chat.unseen);
    assert!(core.chat(&id).unwrap().seen_through > 0);
    assert_eq!(f.fake.opens().len(), 1);
}

#[tokio::test]
async fn explicit_mark_unread_cancels_a_seen_retry_that_already_checked_out_the_workspace() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;

    let writer = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (visible, _) = f.open(&id).await;
    assert!(
        *lock(&f.chats.feeds)[&visible.subscription]
            .seen_retry
            .borrow()
    );
    let checked_out = Ok(f.chats.workspace().unwrap());

    writer.execute_batch("ROLLBACK").unwrap();
    f.chats.mark_unread(&id).await.unwrap();
    assert!(
        f.chats
            .apply_pending_seen(visible.subscription, checked_out)
            .is_none()
    );
    assert!(f.core().chat(&id).unwrap().marked_unread);

    f.chats.set_focused(false).await;
    let (unfocused, _) = f.open(&id).await;
    assert!(!unfocused.snapshot.chat.unseen);
    assert!(!f.core().chat(&id).unwrap().marked_unread);
}

#[test]
fn files_for_a_mention_are_found_by_name_in_the_folder_without_build_output_or_hidden_folders() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for path in [
        "src/auth/limiter.ts",
        "src/limits.md",
        "node_modules/x/limiter.js",
        ".git/limiter",
        "README.md",
    ] {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let found = folder_files(root, "limit");
    let paths: Vec<_> = found.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["src/limits.md", "src/auth/limiter.ts"]);
    assert!(!found[0].folder);
    // Nothing typed lists what is nearest the top first, folders included.
    let top = folder_files(root, "");
    assert_eq!(top[0].path, "README.md");
    assert!(top.iter().any(|file| file.path == "src" && file.folder));
}

#[tokio::test(start_paused = true)]
async fn a_ticket_lists_its_chats_and_records_mentioned_in_a_message_link_when_it_is_sent() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Reset email").unwrap();
    let link = || LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id.clone(),
    };
    let id = f.chat().await;
    let other = f.chat().await;
    assert!(f.chats.linked_to(&link()).unwrap().is_empty());

    f.chats
        .send_linking_to(
            &id,
            "Look at it",
            SendMode::Queue,
            &[link()],
            Vec::new(),
            None,
            None,
            &[],
        )
        .await
        .unwrap();
    let linked = f.chats.linked_to(&link()).unwrap();
    assert_eq!(
        linked.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        [id.as_str()]
    );
    assert_eq!(f.core().chat(&id).unwrap().links.len(), 1);
    assert!(f.core().chat(&other).unwrap().links.is_empty());

    // A record that cannot be linked refuses the message before anything is queued.
    let gone = LinkRef {
        kind: LinkKind::Document,
        id: "no-such-document".to_owned(),
    };
    let refused = f
        .chats
        .send_linking_to(
            &other,
            "And this",
            SendMode::Queue,
            &[gone],
            Vec::new(),
            None,
            None,
            &[],
        )
        .await;
    assert!(refused.is_err());
    let (opened, _) = f.open(&other).await;
    assert!(opened.snapshot.chat.queue.is_empty());

    // A trashed Chat is never listed on the ticket.
    f.chats.set_retention(&id, Retention::Trash).await.unwrap();
    assert!(f.chats.linked_to(&link()).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_ticket_lists_linked_sub_agents_durably_without_polluting_parent_chat_links() {
    let f = Fixture::new().await;
    let plan = f.core().create_plan("Auth plan").unwrap();
    let ticket = f.core().create_ticket("PKCE callback").unwrap();
    let link = || LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id.clone(),
    };
    let mut input = f.input("Plan & implement Auth");
    input.links = vec![LinkRef {
        kind: LinkKind::Plan,
        id: plan.id.clone(),
    }];
    let chat = f.chats.create(input).await.unwrap().chat_id;
    settle().await;

    f.start_sub_agent("sa-pkce", json!({ "description": "Check PKCE callback" }))
        .await;
    f.core()
        .set_sub_agent_ticket_link(&chat, "sa-pkce", &ticket.id, true)
        .unwrap();

    // While running, the sub-agent appears in linked_to with status "running".
    let live_linked = f.chats.linked_to(&link()).unwrap();
    assert_eq!(live_linked.len(), 1);
    assert_eq!(live_linked[0].id, chat);
    assert_eq!(
        live_linked[0].sub_agent.as_ref().map(|sub| (
            sub.id.as_str(),
            sub.title.as_str(),
            sub.status
        )),
        Some(("sa-pkce", "Check PKCE callback", "running"))
    );

    // After finishing, the sub-agent entry stays durably in linked_to, even though
    // the parent Chat links only to the Plan.
    f.end_sub_agent("sa-pkce").await;
    f.end_turn().await;
    let durable = f.chats.linked_to(&link()).unwrap();
    assert_eq!(durable.len(), 1);
    assert_eq!(durable[0].id, chat);
    assert_eq!(durable[0].title, "Plan & implement Auth");
    assert_eq!(
        durable[0]
            .sub_agent
            .as_ref()
            .map(|sub| (sub.id.as_str(), sub.title.as_str(), sub.status)),
        Some(("sa-pkce", "Check PKCE callback", "completed"))
    );
    assert_eq!(
        f.core().chat(&chat).unwrap().links,
        vec![ChatLink {
            kind: ChatLinkKind::Plan,
            id: plan.id,
        }],
        "parent chat links must stay free of sub-agent ticket links"
    );

    // Archiving the parent Chat keeps the entry with archived retention; trashing hides it.
    f.chats
        .set_retention(&chat, Retention::Archive)
        .await
        .unwrap();
    let archived = f.chats.linked_to(&link()).unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].retention, "archived");
    assert_eq!(
        archived[0].sub_agent.as_ref().map(|sub| sub.id.as_str()),
        Some("sa-pkce")
    );

    f.chats
        .set_retention(&chat, Retention::Trash)
        .await
        .unwrap();
    assert!(f.chats.linked_to(&link()).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn linked_to_skips_unrelated_chat_snapshots() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Linked lookup scope").unwrap();
    let other_ticket = f.core().create_ticket("Unlinked lookup scope").unwrap();

    let folder = f.dir.path().to_string_lossy().into_owned();
    let harness = f.fake.harness().key.as_str().to_owned();
    let mut workspace = f.core();
    let unrelated_active = workspace
        .create_chat(
            None,
            ticketd_core::NewChat {
                title: Some("Unrelated active".into()),
                harness: harness.clone(),
                execution_folder: folder.clone(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let unrelated_archived = workspace
        .create_chat(
            None,
            ticketd_core::NewChat {
                title: Some("Unrelated archived".into()),
                harness,
                execution_folder: folder,
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    drop(workspace);
    assert_ne!(unrelated_active, unrelated_archived);

    f.chats
        .set_retention(&unrelated_archived, Retention::Archive)
        .await
        .unwrap();
    let parent_chat = f.chat().await;
    f.start_sub_agent("sa-linked", json!({ "description": "Inspect target" }))
        .await;
    f.core()
        .set_sub_agent_ticket_link(&parent_chat, "sa-linked", &ticket.id, true)
        .unwrap();

    // Unlinked record builds zero Chat summaries even when active and archived Chats exist.
    let before_unlinked = f.chats.rows_built.load(Ordering::SeqCst);
    assert!(
        f.chats
            .linked_to(&LinkRef {
                kind: LinkKind::Ticket,
                id: other_ticket.id,
            })
            .unwrap()
            .is_empty()
    );
    assert_eq!(f.chats.rows_built.load(Ordering::SeqCst), before_unlinked);

    // Linked sub-agent builds a summary only for its parent Chat.
    let before_linked = f.chats.rows_built.load(Ordering::SeqCst);
    let rows = f
        .chats
        .linked_to(&LinkRef {
            kind: LinkKind::Ticket,
            id: ticket.id,
        })
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, parent_chat);
    assert_eq!(f.chats.rows_built.load(Ordering::SeqCst) - before_linked, 1);
}

#[test]
fn a_program_or_script_is_shown_in_its_folder_instead_of_run() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, "echo hi").unwrap();
        file_in(dir.path(), name).unwrap()
    };
    assert!(!runs_when_opened(&file("limiter.ts")).unwrap());
    assert!(!runs_when_opened(&file("notes.md")).unwrap());
    assert!(runs_when_opened(&file("deploy.command")).unwrap());
    assert!(runs_when_opened(&file("setup.sh")).unwrap());
    assert!(runs_when_opened(&file("install.BAT")).unwrap());
    assert!(runs_when_opened(&file("shortcut.lnk")).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let check = file("check");
        std::fs::set_permissions(check.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(runs_when_opened(&check).unwrap());
    }
}

#[test]
fn a_file_opens_only_inside_the_chat_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("work");
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("src/limiter.ts"), "").unwrap();
    std::fs::write(dir.path().join("secret.txt"), "").unwrap();
    let code = |path: &str| file_in(&folder, path).unwrap_err().code;
    // A step names it relative to the folder; a changed-files row, absolutely.
    assert!(file_in(&folder, "src/limiter.ts").is_ok());
    let absolute = folder.join("src/limiter.ts");
    assert!(file_in(&folder, &absolute.to_string_lossy()).is_ok());
    // No longer there.
    let gone = file_in(&folder, "src/gone.ts").unwrap_err();
    assert_eq!(gone.code, "gone");
    assert_eq!(gone.message, "gone.ts is no longer in this folder.");
    assert_eq!(code(&folder.join("src/gone.ts").to_string_lossy()), "gone");
    // Out of the folder, as written or through a link.
    assert_eq!(code("../secret.txt"), "failed");
    assert_eq!(code("../missing.txt"), "failed");
    assert_eq!(code("/etc/hosts"), "failed");
    assert_eq!(
        code(&dir.path().join("secret.txt").to_string_lossy()),
        "failed"
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), folder.join("link.txt")).unwrap();
        assert_eq!(code("link.txt"), "failed");
    }
}

#[tokio::test]
async fn a_long_codex_turn_reads_the_workspace_at_most_once_per_update_and_sends_only_what_changed()
{
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let messages = Arc::new(AtomicU64::new(0));
    let (sink, counted) = (seen.clone(), messages.clone());
    f.chats
        .open(
            &id,
            None,
            false,
            Arc::new(move |change| {
                counted.fetch_add(1, Ordering::SeqCst);
                let mut seen = sink.lock().unwrap();
                match change {
                    Value::Array(batch) => seen.extend(batch),
                    change => seen.push(change),
                }
                true
            }),
        )
        .await
        .unwrap();
    settle().await;
    let before_uses = f.chats.workspace_uses.load(Ordering::SeqCst);
    let before_messages = messages.load(Ordering::SeqCst);
    let mut updates = 0;
    for step in 0..50 {
        let item = format!("cmd-{step}");
        let id = format!(":{item}");
        f.emit(command_tool(&item, "cargo test", ToolStatus::Running))
            .await;
        wait_until("the running Step reaches the view", || {
            saw_saved_step(&seen.lock().unwrap(), &id, "running")
        })
        .await;
        f.emit(command_tool(&item, "cargo test", ToolStatus::Succeeded))
            .await;
        wait_until("the finished Step reaches the view", || {
            saw_saved_step(&seen.lock().unwrap(), &id, "done")
        })
        .await;
        // Codex reports its token use after every model call.
        f.emit(EventKind::ContextUsage(ticketd_chat_host::ContextUsage {
            used: 1000 + step,
            window: 200_000,
            categories: Vec::new(),
            compacts_at: None,
        }))
        .await;
        updates += 3;
    }
    let uses = f.chats.workspace_uses.load(Ordering::SeqCst) - before_uses;
    let sent = messages.load(Ordering::SeqCst) - before_messages;
    println!(
        "50-step Codex turn: {updates} host events, {uses} feed workspace uses, {sent} messages"
    );
    assert!(
        uses <= updates,
        "{uses} workspace uses for {updates} updates"
    );
    // Each step is sent running, then done; the context alone resends no item.
    let changes = seen.lock().unwrap().clone();
    let steps = changes
        .iter()
        .filter(|change| change["item"]["kind"] == "steps")
        .count();
    assert_eq!(steps, 100);
    let mut ids: Vec<_> = changes
        .iter()
        .filter(|change| change["kind"] == "item")
        .map(|change| (change["item"]["id"].clone(), change["item"].clone()))
        .collect();
    let all = ids.len();
    ids.dedup();
    assert_eq!(
        ids.len(),
        all,
        "an item is never sent twice unchanged in a row"
    );
}

#[tokio::test(start_paused = true)]
async fn a_row_reads_the_first_message_to_tell_a_cut_title_from_a_whole_one() {
    let f = Fixture::new().await;
    let mut core = f.core();
    let make = |core: &mut Workspace, title: &str, message: &str| {
        let chat = core
            .create_chat(
                None,
                NewChat {
                    title: Some(title.to_owned()),
                    harness: "codex".to_owned(),
                    execution_folder: f.dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        core.save_chat_input(None, &chat.id, message).unwrap();
        chat.id
    };
    let line = "Explain how the retry queue decides which Chats to send after a restart, in deta";
    assert_eq!(line.chars().count(), 80);
    let whole = make(&mut core, line, line);
    let cut_line = format!("{line}il please");
    let cut = make(&mut core, line, &cut_line);
    let (_, rows, _) = f.chats.overview_digest().unwrap();
    let title = |id: &str| rows.iter().find(|row| row.id == id).unwrap().title.clone();
    assert_eq!(title(&whole), line);
    assert_eq!(
        title(&cut),
        "Explain how the retry queue decides which Chats to send after a restart, in…"
    );
}

#[tokio::test(start_paused = true)]
async fn an_overview_wake_reads_again_only_the_chat_that_changed() {
    let f = Fixture::new().await;
    f.chat().await;
    let mut core = f.core();
    for _ in 0..99 {
        core.create_chat(
            None,
            NewChat {
                title: Some("Quiet".to_owned()),
                harness: "codex".to_owned(),
                execution_folder: f.dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    }
    f.chats.overview_digest().unwrap();
    f.emit(command_tool("cmd-1", "cargo test", ToolStatus::Running))
        .await;
    let built = f.chats.rows_built.load(Ordering::SeqCst);
    let started = std::time::Instant::now();
    let (_, rows, _) = f.chats.overview_digest().unwrap();
    println!(
        "overview wake, 100 Chats, one changed: {:?}",
        started.elapsed()
    );
    assert_eq!(rows.len(), 100);
    assert_eq!(f.chats.rows_built.load(Ordering::SeqCst) - built, 1);
}

#[tokio::test(start_paused = true)]
async fn a_step_s_whole_output_is_read_when_its_row_opens() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let output: String = (1..=100).map(|n| format!("test {n} ok\n")).collect();
    let EventKind::ToolUpdated {
        turn,
        item,
        title,
        detail,
        ..
    } = command_tool("cmd-1", "cargo test", ToolStatus::Succeeded)
    else {
        unreachable!()
    };
    f.emit(EventKind::ToolUpdated {
        turn,
        item,
        title,
        status: ToolStatus::Succeeded,
        output: Some(output.clone()),
        detail,
    })
    .await;
    let (opened, _) = f.open(&id).await;
    let step = opened
        .snapshot
        .items
        .iter()
        .find_map(|item| match item {
            Item::Steps { steps, .. } => steps.first().cloned(),
            _ => None,
        })
        .unwrap();
    assert!(step.output.unwrap().starts_with("test 81 ok\n"));
    let full = step.full_output.unwrap();
    assert_eq!(full.bytes, output.len());
    assert_eq!(
        f.chats.step_output(&id, &full.tool_id).unwrap(),
        Some(output)
    );
}

#[tokio::test]
async fn a_long_turn_keeps_previews_and_full_reads_through_a_late_approval_and_reopen() {
    use std::collections::HashSet;

    let mut measurements = Vec::new();
    for size in [64 * 1024, 1024 * 1024] {
        let f = Fixture::new().await;
        let id = f.chat().await;
        f.wait_for_turn(&id, ChatTurnState::Active).await;
        let (opened, seen) = f.open(&id).await;
        let output = |number| {
            if number == 0 {
                format!("match{}", " ".repeat(size - 5))
            } else {
                format!("{number:04}{}", "€".repeat((size - 4) / 3))
            }
        };
        for n in 0..100 {
            f.emit(EventKind::ToolUpdated {
                turn: turn(),
                item: NativeItemId::new(format!("long-command-{n}")),
                title: "commandExecution".to_owned(),
                status: ToolStatus::Succeeded,
                output: Some(output(n)),
                detail: Some(ProviderDetail::new(
                    "commandExecution",
                    &json!({
                        "type": "commandExecution",
                        "command": format!("rg needle file-{n}"),
                        "status": "completed",
                        "exitCode": 0,
                    })
                    .to_string(),
                )),
            })
            .await;
            // Keep 1 MiB outputs below the host's unpublished preview budget.
            if size == 1024 * 1024 || n % 3 == 2 || n == 99 {
                let command = format!("long-command-{n}");
                let saved = format!("the open view sees saved command {n} at {size} bytes");
                wait_until(&saved, || {
                    saw_saved_step(&seen.lock().unwrap(), &command, "done")
                })
                .await;
            }
        }
        let mut ids = HashSet::new();
        let mut steps: Vec<Value> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|change| &change["item"])
            .filter(|item| {
                item["steps"][0]["state"] == "done"
                    && item["steps"][0]["started_at"].is_string()
                    && item["id"]
                        .as_str()
                        .is_some_and(|id| ids.insert(id.to_owned()))
            })
            .cloned()
            .collect();
        assert_eq!(steps.len(), 100);
        let tail = "€".repeat(1365);
        let blank_tail = " ".repeat(4096);
        let check_steps = |steps: &[Value]| {
            for (n, item) in steps.iter().enumerate() {
                let tool = item["id"].as_str().unwrap();
                assert!(tool.ends_with(&format!(":long-command-{n}")));
                let step = &item["steps"][0];
                assert_eq!(step["kind"], "search");
                assert_eq!(step["state"], "done");
                assert_eq!(step["no_matches"], false);
                assert_eq!(
                    step["output"].as_str(),
                    Some(if n == 0 {
                        blank_tail.as_str()
                    } else {
                        tail.as_str()
                    })
                );
                assert_eq!(step["full_output"]["tool_id"], tool);
                assert_eq!(step["full_output"]["bytes"], size);
                assert_eq!(f.chats.step_output(&id, tool).unwrap(), Some(output(n)));
            }
        };
        check_steps(&steps);

        f.emit(EventKind::InteractionRequested(InteractionRequest {
            request: NativeRequestId::new("late-approval"),
            turn: Some(turn()),
            owner: None,
            item: Some(NativeItemId::new("long-command-0")),
            kind: InteractionKind::Approval {
                proposed_edits: None,
                description: "Search the file".to_owned(),
                reason: None,
                decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
            },
            detail: None,
        }))
        .await;
        let request_id = || {
            seen.lock().unwrap().iter().find_map(|change| {
                let item = &change["item"];
                (item["kind"] == "request").then(|| item["id"].as_str().unwrap().to_owned())
            })
        };
        wait_until("the late approval reaches the open view", || {
            request_id().is_some()
        })
        .await;
        f.chats
            .answer(
                &id,
                &request_id().unwrap(),
                Answer::Choice {
                    option_id: "deny".to_owned(),
                },
            )
            .await
            .unwrap();
        let decided_step = || {
            seen.lock().unwrap().iter().find_map(|change| {
                let item = &change["item"];
                (item["steps"][0]["decision"] == "You declined this").then(|| item.clone())
            })
        };
        wait_until("the settled Step refolds with the late decision", || {
            decided_step().is_some()
        })
        .await;
        steps[0]["steps"][0]["decision"] = json!("You declined this");
        assert_eq!(decided_step().unwrap(), steps[0]);
        let retained = |subscription| {
            lock(&f.chats.feeds)
                .get(&subscription)
                .unwrap()
                .retained_output_capacity
        };
        let live = retained(opened.subscription);

        f.start_sub_agent(
            "late-worker",
            json!({ "description": "Finish after the Main agent" }),
        )
        .await;
        f.end_turn().await;
        f.wait_for_turn(&id, ChatTurnState::Completed).await;
        f.end_sub_agent("late-worker").await;
        wait_until(
            "the Sub-agent's completion reaches the view after the Main agent's Turn",
            || {
                seen.lock().unwrap().iter().any(|change| {
                    let item = &change["item"];
                    item["kind"] == "sub_agent"
                        && item["sub_agent"] == "late-worker"
                        && item["status"] == "completed"
                })
            },
        )
        .await;
        f.chats.close(opened.subscription);
        let (opened, next_seen) = f.open(&id).await;
        let reopened: Vec<_> = opened
            .snapshot
            .items
            .iter()
            .filter(|item| matches!(item, Item::Steps { steps, .. } if steps[0].kind == "search"))
            .map(|item| serde_json::to_value(item).unwrap())
            .collect();
        assert_eq!(reopened, steps);
        check_steps(&reopened);
        let reopened = retained(opened.subscription);
        measurements.push((size, live, reopened));
        let another = f
            .core()
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".to_owned(),
                    execution_folder: f.dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        assert_eq!(
            f.chats
                .step_output(&another.id, steps[0]["id"].as_str().unwrap())
                .unwrap(),
            None
        );

        f.chats
            .send(&id, "Run another Turn", SendMode::Auto)
            .await
            .unwrap();
        f.wait_for_turn(&id, ChatTurnState::Active).await;
        f.emit(EventKind::ToolUpdated {
            turn: NativeTurnId::new("turn-2"),
            item: NativeItemId::new("next-command"),
            title: "commandExecution".to_owned(),
            status: ToolStatus::Succeeded,
            output: Some("ok".to_owned()),
            detail: None,
        })
        .await;
        wait_until("the next Turn's Step appears", || {
            saw_saved_step(&next_seen.lock().unwrap(), "next-command", "done")
        })
        .await;
        assert_eq!(retained(opened.subscription), (2, 0));
        assert_eq!(
            f.chats
                .step_output(&id, steps[0]["id"].as_str().unwrap())
                .unwrap(),
            Some(output(0))
        );
    }
    for (size, live, reopened) in measurements {
        assert_eq!(
            [live, reopened],
            [(0, 409_501); 2],
            "retained (full, preview) bytes in the live and reopened views for {size}-byte commands",
        );
    }
}

#[tokio::test]
async fn a_completed_step_remains_visible_during_locked_stop_and_replays_once() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let (opened, seen) = f.open(&id).await;
    let output = "é".repeat(32 * 1024);
    let mut saved = command_tool("saved-command", "cargo test", ToolStatus::Succeeded);
    if let EventKind::ToolUpdated { output: body, .. } = &mut saved {
        *body = Some(output.clone());
    }
    f.emit(saved).await;
    f.emit(command_tool(
        "locked-command",
        "cargo test",
        ToolStatus::Running,
    ))
    .await;
    wait_until(
        "a completed and a running Step are saved before locking",
        || {
            let seen = seen.lock().unwrap();
            saw_saved_step(&seen, "saved-command", "done")
                && saw_saved_step(&seen, "locked-command", "running")
                && !f.chats.live(&id).saving
        },
    )
    .await;
    let path = f.dir.path().join("workspace.sqlite3");
    let before = ticketd_core::ChatJournalCutoff::capture(&path)
        .unwrap()
        .accepted();
    f.storage_locked.store(true, Ordering::SeqCst);
    let mut command = command_tool("locked-command", "cargo test", ToolStatus::Succeeded);
    if let EventKind::ToolUpdated {
        output: pending, ..
    } = &mut command
    {
        *pending = Some(output.clone());
    }
    f.emit(command).await;
    let preview = || {
        seen.lock().unwrap().iter().find_map(|update| {
            let item = &update["item"];
            (item["steps"][0]["state"] == "done"
                && item["id"]
                    .as_str()
                    .is_some_and(|id| id.ends_with("locked-command")))
            .then(|| item.clone())
        })
    };
    wait_until("the unsaved completed Step reaches the open view", || {
        preview().is_some()
    })
    .await;
    let item = preview().unwrap();
    let tool_id = item["id"].as_str().unwrap();
    assert_eq!(item["steps"][0]["output"], "é".repeat(2048));
    assert_eq!(item["steps"][0]["state"], "done");
    assert_eq!(item["steps"][0]["full_output"]["bytes"], output.len());
    assert_eq!(f.core().chat_tool_output(&id, tool_id).unwrap(), None);
    assert_eq!(
        lock(&f.chats.feeds)[&opened.subscription].retained_output_capacity,
        (output.len(), 4096)
    );
    let (mixed, told) = f.open(&id).await;
    assert!(!mixed.snapshot.chat.saving_history);
    wait_until("the save that lasts is told", || {
        told.lock()
            .unwrap()
            .iter()
            .any(|change| change["kind"] == "chat" && change["chat"]["saving_history"] == true)
    })
    .await;
    let pending = mixed
        .snapshot
        .items
        .iter()
        .find_map(|item| match item {
            Item::Steps { id, steps, .. } if id == tool_id => steps.first(),
            _ => None,
        })
        .unwrap();
    assert!(pending.started_at.is_some());
    assert_eq!(pending.state, "done");
    assert_eq!(pending.output.as_deref(), Some("é".repeat(2048).as_str()));
    assert_eq!(
        lock(&f.chats.feeds)[&mixed.subscription].retained_output_capacity,
        (output.len(), 4096),
        "the already saved Step releases its copy while the overlaid completion keeps its full output",
    );
    wait_until(
        "the local journal accepts the output while the Workspace is locked",
        || {
            ticketd_core::ChatJournalCutoff::capture(&path)
                .is_ok_and(|cutoff| cutoff.accepted() > before)
        },
    )
    .await;
    f.chats.stop(&id).await.unwrap();
    assert!(
        f.fake
            .written()
            .iter()
            .any(|write| matches!(write, Written::Interrupt(_)))
    );
    assert_eq!(f.core().chat_tool_output(&id, tool_id).unwrap(), None);

    // Quit with the drain blocked while the accepted output only exists in the local journal.
    f.chats.close(opened.subscription);
    f.chats.close(mixed.subscription);
    let Fixture {
        dir: _dir, chats, ..
    } = f;
    let _ = chats.quit().await;
    drop(chats);
    let restarted = Chats::new(
        Arc::new(move || ticketd_core::WorkspaceSession::for_file(&path)?.workspace()),
        vec![Arc::new(FakeAdapter::codex())],
        Vec::new(),
        None,
    );
    let reopened = restarted
        .open(&id, None, false, Arc::new(|_| true))
        .await
        .unwrap();
    let steps: Vec<_> = reopened
        .snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Steps { id, steps, .. } if id == tool_id => Some(steps),
            _ => None,
        })
        .collect();
    assert_eq!(steps.len(), 1);
    assert_eq!(
        steps[0][0].output.as_deref(),
        Some("é".repeat(2048).as_str())
    );
    assert_eq!(restarted.step_output(&id, tool_id).unwrap(), Some(output));
    assert_eq!(
        lock(&restarted.feeds)[&reopened.subscription].retained_output_capacity,
        (0, 8192)
    );
}

#[test]
fn stopping_a_task_maps_the_hosts_refusals_to_the_contract_codes() {
    use ticketd_chat_host::HostError;
    let code = |error: HostError| ChatFailure::from(error).code;
    assert_eq!(code(HostError::BackgroundTaskGone), "stale");
    assert_eq!(code(HostError::BackgroundTaskUnconfirmed), "unconfirmed");
    assert_eq!(
        code(HostError::BackgroundTaskNotStopped("no".to_owned())),
        "failed"
    );
}

#[test]
fn a_failed_background_action_logs_the_chat_and_the_kind_but_not_the_failure_text() {
    let dir = tempfile::tempdir().unwrap();
    let logs = ticketd_diagnostics::DesktopLogs::open(dir.path(), Default::default());
    logs.with_default(|| {
        log_failure::<()>(
            Some("chat-1"),
            "mark the Chat seen",
            Err(failed("the agent said: Quarterly plan for jdoe")),
        );
    });

    let groups = logs.recent_errors();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].kind, "failed");
    let mut text = String::new();
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "log") {
            text.push_str(&std::fs::read_to_string(path).unwrap());
        }
    }
    assert!(text.contains("\"chat_id\":\"chat-1\""), "{text}");
    assert!(!text.contains("jdoe"), "{text}");
}

// The ticket label: who is at work on a ticket (T-UB238, spec decisions 16 and 17).

use crate::ticket_agents::TicketAgentView;
use ticketd_chat_host::{NativeSubAgentId, SubAgentOutcome, SubAgentStart};
use ticketd_core::{ChatObservation, ChatOwner, ChatPlannedWrite, ChatToolState, TicketWorkAction};

impl Fixture {
    /// A Chat linked to `ticket_id` whose first turn runs.
    async fn linked_chat(&self, ticket_id: &str) -> String {
        let mut input = self.input("first");
        input.links = vec![LinkRef {
            kind: LinkKind::Ticket,
            id: ticket_id.to_owned(),
        }];
        let created = self.chats.create(input).await.unwrap();
        settle().await;
        created.chat_id
    }

    fn agents(&self, ticket_id: &str) -> Vec<TicketAgentView> {
        self.chats.ticket_agents(ticket_id).unwrap()
    }

    async fn end_turn(&self) {
        self.emit(EventKind::TurnEnded {
            turn: turn(),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await;
    }

    async fn start_sub_agent(&self, id: &str, native: serde_json::Value) {
        self.emit(EventKind::SubAgentStarted(SubAgentStart {
            sub_agent: NativeSubAgentId::new(id),
            run: None,
            parent: None,
            tool: None,
            started_by_person: false,
            background: true,
            native,
        }))
        .await;
    }

    async fn end_sub_agent(&self, id: &str) {
        self.emit(EventKind::SubAgentEnded {
            sub_agent: NativeSubAgentId::new(id),
            run: None,
            outcome: SubAgentOutcome::Completed,
            detail: None,
        })
        .await;
    }

    /// The `ticketd` CLI of the sub-agent's shell Step writes an Activity on the ticket.
    fn sub_agent_writes(&self, chat_id: &str, sub_agent: &str, reference: &str) {
        let mut host = self.core();
        let step = |state| ChatObservation::Tool {
            tool_id: format!("run-1:{sub_agent}-bash"),
            turn_id: None,
            owner: ChatOwner::SubAgent {
                native_id: sub_agent.to_owned(),
            },
            name: "Bash".to_owned(),
            input: String::new(),
            state,
            output: None,
        };
        host.record_chat_observations(
            chat_id,
            vec![
                step(ChatToolState::Running),
                ChatObservation::ShellStep {
                    tool_id: format!("run-1:{sub_agent}-bash"),
                    writes: Vec::<ChatPlannedWrite>::new(),
                },
            ],
        )
        .unwrap();
        let mut cli = self.core();
        cli.act_for_chat(chat_id).unwrap();
        cli.add_activity(
            reference,
            "Added a case for a request with no key.",
            Some("codex"),
        )
        .unwrap();
        host.record_chat_observations(chat_id, vec![step(ChatToolState::Completed)])
            .unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_linked_chat_is_an_agent_on_its_ticket_while_its_turn_runs() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    let other = f.core().create_ticket("Unrelated").unwrap();
    let chat_id = f.linked_chat(&ticket.id).await;

    let agents = f.agents(&ticket.id);

    assert_eq!(agents.len(), 1, "{agents:?}");
    let main = &agents[0];
    assert_eq!(main.id, chat_id);
    assert_eq!(main.chat_id, chat_id);
    assert_eq!(main.retention, "active");
    assert_eq!(main.sub_agent, None);
    assert_eq!(main.harness_name, "Codex");
    assert_eq!(
        main.model, None,
        "no model reported: the desktop says Codex"
    );
    assert_eq!(main.title, main.chat_title);
    assert!(!main.started_at.is_empty());
    assert_eq!(main.approval, None);
    assert!(f.agents(&other.id).is_empty(), "another ticket has none");

    f.end_turn().await;
    assert!(
        f.agents(&ticket.id).is_empty(),
        "a Chat at rest is not at work"
    );
}

#[tokio::test(start_paused = true)]
async fn the_main_agents_model_is_the_chats_reported_one_in_words() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    f.linked_chat(&ticket.id).await;
    f.emit(EventKind::SettingsState(HarnessSettings {
        model: Some(ticketd_chat_host::Setting {
            current: Some("gpt-b".to_owned()),
            options: vec![offered("gpt-a", true), offered("gpt-b", false)],
            unchangeable: None,
            applies_from: ticketd_chat_host::AppliesFrom::NextTurn,
            answered_by: None,
        }),
        ..HarnessSettings::default()
    }))
    .await;

    assert_eq!(f.agents(&ticket.id)[0].model.as_deref(), Some("GPT-B"));
}

#[tokio::test(start_paused = true)]
async fn the_main_agent_says_what_it_does_in_words() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    f.linked_chat(&ticket.id).await;
    assert_eq!(f.agents(&ticket.id)[0].doing, None);

    f.emit(command_tool(
        "cmd-1",
        "npm test -- rate-limit",
        ToolStatus::Running,
    ))
    .await;
    assert_eq!(
        f.agents(&ticket.id)[0].doing.as_deref(),
        Some("Running npm test -- rate-limit")
    );

    f.emit(command_tool(
        "cmd-1",
        "npm test -- rate-limit",
        ToolStatus::Succeeded,
    ))
    .await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage" }),
    )
    .await;
    f.start_sub_agent(
        "sa-bypass",
        json!({ "description": "Find limiter bypasses" }),
    )
    .await;
    assert_eq!(
        f.agents(&ticket.id)[0].doing.as_deref(),
        Some("Waiting for 2 sub-agents")
    );
    f.end_sub_agent("sa-bypass").await;
    assert_eq!(
        f.agents(&ticket.id)[0].doing.as_deref(),
        Some("Waiting for 1 sub-agent")
    );
}

#[tokio::test(start_paused = true)]
async fn a_sub_agent_counts_only_through_a_credited_write_and_only_while_it_runs() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    // A Chat that is not linked to the ticket.
    let chat_id = f.chat().await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage", "model": "claude-sonnet-5-5-20260301" }),
    )
    .await;
    assert!(
        f.agents(&ticket.id).is_empty(),
        "a sub-agent that wrote nothing here is not linked, and its Chat is not either"
    );

    f.sub_agent_writes(&chat_id, "sa-tests", &ticket.reference);

    let agents = f.agents(&ticket.id);
    let [sub] = agents.as_slice() else {
        panic!("only the credited sub-agent is at work here: {agents:?}")
    };
    assert_eq!(sub.id, format!("{chat_id}:sa-tests"));
    assert_eq!(sub.sub_agent.as_deref(), Some("sa-tests"));
    assert_eq!(sub.title, "Check limiter test coverage");
    // The session lists no models, so the model reads as the harness reported it.
    assert_eq!(sub.model.as_deref(), Some("claude-sonnet-5-5-20260301"));
    assert_eq!(sub.doing, None, "a sub-agent's title is its line");

    f.end_sub_agent("sa-tests").await;
    assert!(
        f.agents(&ticket.id).is_empty(),
        "finished work leaves the label"
    );
}

#[tokio::test(start_paused = true)]
async fn the_main_agent_of_an_unlinked_chat_counts_when_its_own_write_is_credited() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    let chat_id = f.chat().await;
    let mut cli = f.core();
    cli.act_for_chat(&chat_id).unwrap();
    cli.add_activity(&ticket.reference, "Looking into it.", Some("codex"))
        .unwrap();

    let agents = f.agents(&ticket.id);
    assert_eq!(agents.len(), 1, "{agents:?}");
    assert_eq!(agents[0].id, chat_id);
    assert_eq!(agents[0].sub_agent, None);

    f.end_turn().await;
    assert!(f.agents(&ticket.id).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_waiting_on_the_person_is_the_agents_approval() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    f.linked_chat(&ticket.id).await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("approval-1"),
        turn: Some(turn()),
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "npm test -- rate-limit".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
        },
        detail: None,
    }))
    .await;

    let agents = f.agents(&ticket.id);
    assert_eq!(
        agents[0]
            .approval
            .as_ref()
            .map(|approval| approval.summary.as_str()),
        Some("npm test -- rate-limit")
    );
}

#[tokio::test(start_paused = true)]
async fn a_sub_agents_own_view_lists_the_records_it_changed() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    let chat_id = f.linked_chat(&ticket.id).await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage" }),
    )
    .await;
    f.sub_agent_writes(&chat_id, "sa-tests", &ticket.reference);
    f.end_sub_agent("sa-tests").await;

    let (opened, _) = f.open(&chat_id).await;
    let items = serde_json::to_value(&opened.snapshot.items).unwrap();
    let records: Vec<&Value> = items
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "records" && item["owner"] == "sa-tests")
        .collect();
    assert_eq!(records.len(), 1, "{items:#}");
    assert_eq!(
        records[0]["net"],
        json!([{
            "kind": "update",
            "reference": ticket.reference,
            "excerpt": "Added a case for a request with no key.",
        }])
    );
}

#[tokio::test(start_paused = true)]
async fn a_sub_agents_approval_is_its_own_entry_on_the_ticket_before_it_writes_anything() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    f.linked_chat(&ticket.id).await;
    f.start_sub_agent(
        "sa-tests",
        json!({
            "description": "Check limiter test coverage",
            "model": "claude-sonnet-5-5",
            "model_name": "Claude Sonnet 5.5",
        }),
    )
    .await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("approval-1"),
        turn: None,
        owner: Some(NativeSubAgentId::new("sa-tests")),
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "npm test -- rate-limit".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
        },
        detail: None,
    }))
    .await;

    let agents = f.agents(&ticket.id);
    let asking = agents
        .iter()
        .find(|agent| agent.sub_agent.as_deref() == Some("sa-tests"))
        .unwrap_or_else(|| panic!("the sub-agent's own entry: {agents:?}"));
    assert_eq!(asking.model.as_deref(), Some("Claude Sonnet 5.5"));
    assert_eq!(
        asking
            .approval
            .as_ref()
            .map(|approval| approval.summary.as_str()),
        Some("npm test -- rate-limit")
    );
    let main = agents.iter().find(|agent| agent.sub_agent.is_none());
    assert_eq!(
        main.and_then(|main| main.approval.as_ref()),
        None,
        "the main agent asks nothing"
    );
}

#[tokio::test(start_paused = true)]
async fn the_chats_list_row_names_the_sub_agent_that_asks_for_approval() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    f.linked_chat(&ticket.id).await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage" }),
    )
    .await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("approval-1"),
        turn: None,
        owner: Some(NativeSubAgentId::new("sa-tests")),
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "npm test -- rate-limit".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
        },
        detail: None,
    }))
    .await;

    let row = f.chats.list(ChatListFilter::Active).unwrap().remove(0);
    assert_eq!(row.status.word, "Approval needed");
    assert_eq!(
        row.status.detail.as_deref(),
        Some("Check limiter test coverage"),
        "the sub-agent, not the command it wants to run"
    );
}

impl Fixture {
    /// A sub-agent asks for approval; its request belongs to no turn.
    async fn sub_agent_asks(&self, sub_agent: &str, request: &str) {
        self.emit(EventKind::InteractionRequested(InteractionRequest {
            request: NativeRequestId::new(request),
            turn: None,
            owner: Some(NativeSubAgentId::new(sub_agent)),
            item: None,
            kind: InteractionKind::Approval {
                proposed_edits: None,
                description: "npm test -- rate-limit".to_owned(),
                reason: None,
                decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
            },
            detail: None,
        }))
        .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_sub_agent_asking_after_the_main_turn_ended_still_puts_its_ticket_in_the_digest() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    f.linked_chat(&ticket.id).await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage" }),
    )
    .await;
    f.sub_agent_asks("sa-tests", "approval-1").await;
    f.end_turn().await;

    let agents = f.agents(&ticket.id);
    assert_eq!(
        agents
            .iter()
            .map(|agent| agent.sub_agent.as_deref())
            .collect::<Vec<_>>(),
        [Some("sa-tests")],
        "the direct read shows the asking sub-agent: {agents:?}"
    );
    let digest = f.chats.ticket_agents_digest().unwrap();
    assert_eq!(
        digest.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
        [ticket.id.as_str()],
        "the watcher can track what the direct read shows"
    );
}

#[tokio::test(start_paused = true)]
async fn a_linked_sub_agents_question_in_the_digest_names_the_exact_live_request() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Windows QA").unwrap();
    let chat = f.linked_chat(&ticket.id).await;
    f.start_sub_agent("sa-windows", json!({ "description": "Run Windows QA" }))
        .await;
    let prompt = "Which Windows build should I use?";
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("windows-question"),
        turn: None,
        owner: Some(NativeSubAgentId::new("sa-windows")),
        item: None,
        kind: InteractionKind::Question {
            questions: vec![ticketd_chat_host::Question {
                id: "build".to_owned(),
                prompt: prompt.to_owned(),
                options: vec![choice("Release candidate", None)],
                multi_select: false,
            }],
        },
        detail: None,
    }))
    .await;
    f.end_turn().await;

    let digest = f.chats.ticket_agents_digest().unwrap();
    let (_, agents) = digest.iter().find(|(id, _)| id == &ticket.id).unwrap();
    let worker = agents
        .iter()
        .find(|agent| agent.question.is_some())
        .unwrap();
    assert_eq!(worker.chat_id, chat);
    assert_eq!(worker.sub_agent.as_deref(), Some("sa-windows"));
    let question = worker.question.as_ref().unwrap();
    assert_eq!(question.summary, prompt);
    assert!(!question.id.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_running_linked_sub_agent_appears_immediately_on_the_ticket_before_any_write() {
    let f = Fixture::new().await;
    let plan = f.core().create_plan("Auth plan").unwrap();
    let ticket = f.core().create_ticket("Review PKCE schema").unwrap();
    let mut input = f.input("first");
    input.links = vec![LinkRef {
        kind: LinkKind::Plan,
        id: plan.id.clone(),
    }];
    let chat = f.chats.create(input).await.unwrap().chat_id;
    settle().await;
    f.start_sub_agent(
        "sa-review",
        json!({
            "description": "Review PKCE schema diff",
            "model": "claude-haiku-4-5",
            "model_name": "Claude Haiku 4.5",
        }),
    )
    .await;

    assert!(f.agents(&ticket.id).is_empty());
    assert!(f.chats.ticket_agents_digest().unwrap().is_empty());

    f.core()
        .set_sub_agent_ticket_link(&chat, "sa-review", &ticket.id, true)
        .unwrap();

    let agents = f.agents(&ticket.id);
    assert_eq!(agents.len(), 1, "expected linked sub-agent: {agents:?}");
    assert_eq!(agents[0].chat_id, chat);
    assert_eq!(agents[0].sub_agent.as_deref(), Some("sa-review"));
    assert_eq!(agents[0].title, "Review PKCE schema diff");
    assert_eq!(agents[0].model.as_deref(), Some("Claude Haiku 4.5"));
    assert_eq!(
        f.chats.ticket_agents_digest().unwrap(),
        [(ticket.id.clone(), agents.clone())],
        "the digest immediately surfaces the running linked sub-agent"
    );

    // Credited writes and pending requests deduplicate cleanly with the link.
    f.sub_agent_writes(&chat, "sa-review", &ticket.reference);
    assert_eq!(f.agents(&ticket.id).len(), 1);

    // Parent Chat links remain untouched.
    assert_eq!(
        f.core().chat(&chat).unwrap().links,
        vec![ChatLink {
            kind: ChatLinkKind::Plan,
            id: plan.id,
        }]
    );

    // Once finished, the sub-agent leaves the live working bar and digest.
    f.end_sub_agent("sa-review").await;
    assert!(f.agents(&ticket.id).is_empty());
    assert!(f.chats.ticket_agents_digest().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_handoff_approval_after_finish_stays_on_the_latest_explicit_ticket() {
    let f = Fixture::new().await;
    let mut core = f.core();
    let linked = core.create_ticket("Initial fix").unwrap();
    let handoff = core.create_ticket("Review the related fix").unwrap();
    let chat = f.linked_chat(&linked.id).await;
    core.act_for_chat(&chat).unwrap();
    for ticket in [&linked, &handoff] {
        core.record_ticket_work(
            &ticket.reference,
            TicketWorkAction::Start,
            "Verify the fix",
            None,
        )
        .unwrap();
        core.record_ticket_work(
            &ticket.reference,
            TicketWorkAction::Finish,
            "Checks passed",
            None,
        )
        .unwrap();
    }
    assert!(f.chats.ticket_agents_digest().unwrap().is_empty());

    let command = "Record the separate review status";
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("handoff-approval"),
        turn: Some(turn()),
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: command.to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
        },
        detail: None,
    }))
    .await;

    assert!(f.agents(&linked.id).is_empty());
    let agents = f.agents(&handoff.id);
    assert_eq!(
        agents.len(),
        1,
        "the finished focus still owns its pending approval"
    );
    assert_eq!(agents[0].chat_id, chat);
    assert!(agents[0].request_after_finish);
    assert!(agents[0].work.is_none());
    let approval = agents[0].approval.as_ref().unwrap();
    assert_eq!(approval.summary, command);
    assert_eq!(
        f.chats.ticket_agents_digest().unwrap(),
        [(handoff.id, agents.clone())]
    );

    f.chats
        .answer(
            &chat,
            &approval.id,
            Answer::Choice {
                option_id: "allow".to_owned(),
            },
        )
        .await
        .unwrap();
    settle().await;
    assert!(f.chats.ticket_agents_digest().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_unrelated_sub_agents_approval_is_not_added_to_a_ticket_another_one_wrote_to() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    // A Chat the ticket is not linked to: only sa-tests wrote to the ticket.
    let chat_id = f.chat().await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage" }),
    )
    .await;
    f.start_sub_agent(
        "sa-bypass",
        json!({ "description": "Find limiter bypasses" }),
    )
    .await;
    f.sub_agent_writes(&chat_id, "sa-tests", &ticket.reference);
    f.sub_agent_asks("sa-bypass", "approval-1").await;

    let agents = f.agents(&ticket.id);
    assert_eq!(
        agents
            .iter()
            .map(|agent| agent.sub_agent.as_deref())
            .collect::<Vec<_>>(),
        [Some("sa-tests")],
        "sa-bypass never wrote to the ticket and its Chat is not linked: {agents:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_request_still_waiting_keeps_its_asker_after_the_history_window_moved_past_it() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    let id = f.linked_chat(&ticket.id).await;
    f.start_sub_agent(
        "sa-tests",
        json!({ "description": "Check limiter test coverage" }),
    )
    .await;
    f.sub_agent_asks("sa-tests", "approval-1").await;
    let core = f.core();
    wait_until("the approval reaches the Workspace", || {
        core.chat_snapshot(&id, SUMMARY_ITEMS)
            .unwrap()
            .items
            .iter()
            .any(|item| matches!(item, ChatItem::Interaction(_)))
    })
    .await;
    f.append_completed_steps(&id, SUMMARY_ITEMS + 5);

    let row = f.chats.list(ChatListFilter::Active).unwrap().remove(0);
    assert_eq!(row.status.word, "Approval needed");
    assert_eq!(
        row.status.detail.as_deref(),
        Some("Check limiter test coverage"),
        "the row names the sub-agent that asks, not the command"
    );
    let agents = f.agents(&ticket.id);
    let asking = agents
        .iter()
        .find(|agent| agent.sub_agent.as_deref() == Some("sa-tests"))
        .unwrap_or_else(|| panic!("the asking sub-agent keeps its own entry: {agents:?}"));
    assert_eq!(
        asking
            .approval
            .as_ref()
            .map(|approval| approval.summary.as_str()),
        Some("npm test -- rate-limit")
    );
}

#[tokio::test(start_paused = true)]
async fn the_overview_digest_moves_with_the_set_and_with_a_field() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    let before = f.chats.ticket_agents_digest().unwrap();
    assert!(before.is_empty());

    f.linked_chat(&ticket.id).await;
    let started = f.chats.ticket_agents_digest().unwrap();
    assert_ne!(started, before, "an agent started");

    f.emit(command_tool("cmd-1", "npm test", ToolStatus::Running))
        .await;
    let doing = f.chats.ticket_agents_digest().unwrap();
    assert_ne!(doing, started, "its step changed");
    assert_eq!(
        f.chats.ticket_agents_digest().unwrap(),
        doing,
        "nothing moved"
    );

    f.end_turn().await;
    assert!(f.chats.ticket_agents_digest().unwrap().is_empty());
}

#[test]
fn an_approval_comes_first_then_chat_by_chat_main_agent_before_its_sub_agents() {
    use crate::ticket_agents::order;
    let agent = |chat: &str, sub: Option<&str>, started: &str, approval: bool| TicketAgentView {
        id: format!("{chat}:{sub:?}"),
        chat_id: chat.to_owned(),
        started_agent_id: None,
        agent_name: None,
        agent_id: None,
        for_this_chat_only: false,
        retention: "active",
        chat_title: chat.to_owned(),
        sub_agent: sub.map(str::to_owned),
        harness_id: "claude-code".to_owned(),
        harness_name: "Claude Code".to_owned(),
        model: None,
        title: chat.to_owned(),
        started_at: started.to_owned(),
        doing: None,
        question: None,
        request_after_finish: false,
        work: None,
        approval: approval.then(|| crate::ticket_agents::RequestView {
            id: "request".to_owned(),
            summary: "npm test".to_owned(),
        }),
    };
    // (agent, the Chat's latest activity)
    let mut rows = vec![
        (
            agent("old", Some("b"), "2026-11-27T10:03:00Z", false),
            "2026-11-27T10:00:00Z".to_owned(),
        ),
        (
            agent("new", Some("late"), "2026-11-27T10:04:00Z", false),
            "2026-11-27T10:09:00Z".to_owned(),
        ),
        (
            agent("new", None, "2026-11-27T10:05:00Z", false),
            "2026-11-27T10:09:00Z".to_owned(),
        ),
        (
            agent("new", Some("early"), "2026-11-27T10:01:00Z", false),
            "2026-11-27T10:09:00Z".to_owned(),
        ),
        (
            agent("old", None, "2026-11-27T10:02:00Z", false),
            "2026-11-27T10:00:00Z".to_owned(),
        ),
        (
            agent("old", Some("asks"), "2026-11-27T10:06:00Z", true),
            "2026-11-27T10:00:00Z".to_owned(),
        ),
    ];
    order(&mut rows);
    let order: Vec<_> = rows
        .iter()
        .map(|(agent, _)| (agent.chat_id.as_str(), agent.sub_agent.as_deref()))
        .collect();
    assert_eq!(
        order,
        vec![
            ("old", Some("asks")),
            ("new", None),
            ("new", Some("early")),
            ("new", Some("late")),
            ("old", None),
            ("old", Some("b")),
        ]
    );
}

/// What the command sends is what the ticket's label reads: the desktop tests parse and
/// open the same file (`TicketAgentCommand.test.tsx`).
#[tokio::test(start_paused = true)]
async fn the_command_sends_what_the_desktops_label_reads() {
    let f = Fixture::with_adapter(FakeAdapter::claude()).await;
    let ticket = f.core().create_ticket("Rate limiter").unwrap();
    let mut input = f.input("Review the rate limiter");
    input.links = vec![LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id.clone(),
    }];
    let chat_id = f.chats.create(input).await.unwrap().chat_id;
    settle().await;
    // Claude Code starts its turn on its own word.
    f.emit(EventKind::TurnStarted {
        turn: turn(),
        origin: None,
    })
    .await;
    let model = |current: &str, models: &[(&str, &str)]| {
        Some(ticketd_chat_host::Setting {
            current: Some(current.to_owned()),
            options: models
                .iter()
                .map(|(id, label)| ticketd_chat_host::SettingOption {
                    resolved: None,
                    label: (*label).to_owned(),
                    ..offered(id, false)
                })
                .collect(),
            unchangeable: None,
            applies_from: ticketd_chat_host::AppliesFrom::NextTurn,
            answered_by: None,
        })
    };
    f.emit(EventKind::SettingsState(HarnessSettings {
        model: model(
            "claude-opus-5-5",
            &[
                ("claude-opus-5-5", "Claude Opus 5.5"),
                ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
            ],
        ),
        ..HarnessSettings::default()
    }))
    .await;
    f.start_sub_agent(
        "sa-tests",
        json!({
            "description": "Check limiter test coverage",
            "model": "claude-sonnet-5-5-20260301",
        }),
    )
    .await;
    f.sub_agent_writes(&chat_id, "sa-tests", &ticket.reference);

    let mut sent = serde_json::to_value(f.agents(&ticket.id)).unwrap();
    // What differs from one run to the next: the Chat's id and the clock.
    for agent in sent.as_array_mut().unwrap() {
        let agent = agent.as_object_mut().unwrap();
        for (key, value) in agent.iter_mut() {
            match (key.as_str(), value.as_str()) {
                ("started_at", _) => *value = json!("2026-11-27T10:00:00Z"),
                (_, Some(text)) if text.starts_with(&chat_id) => {
                    *value = json!(text.replacen(&chat_id, "c-limiter", 1));
                }
                _ => {}
            }
        }
    }
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../../src/features/chats/ticket-agents-command.fixture.json"
    ))
    .unwrap();
    assert_eq!(
        sent,
        expected,
        "the command now sends:\n{}",
        serde_json::to_string_pretty(&sent).unwrap()
    );
}

fn reviewed_by(fixture: &Fixture, chat: Option<&str>) -> ticketd_core::Ticket {
    let mut workspace = fixture.core();
    let ticket = workspace.create_ticket("Review the rail").unwrap();
    if let Some(chat) = chat {
        workspace.act_for_chat(chat).unwrap();
    }
    workspace
        .change_ticket(
            &ticket.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::InReview),
                ..Default::default()
            },
        )
        .unwrap()
}

async fn review_chat(fixture: &Fixture) -> String {
    let chat = fixture.chat().await;
    tokio::time::timeout(
        Duration::from_secs(10),
        fixture.fake.wait_for_submissions(1),
    )
    .await
    .expect("the review Chat's first input reaches the harness");
    fixture
        .emit(EventKind::SessionIdentified {
            native_session: NativeSessionId::new("review-session"),
        })
        .await;
    chat
}

async fn return_review(
    fixture: &Fixture,
    ticket: &ticketd_core::Ticket,
) -> crate::review_commands::SendBackResponse {
    crate::review_commands::send_back_to_chat(
        &fixture.chats,
        &ticket.reference,
        "Handle a narrow window.".to_owned(),
        "return-review",
        ticket.status_history_number.unwrap(),
    )
    .await
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn review_handoff_resumes_the_credited_idle_chat_once_and_undo_reports_delivery() {
    let f = Fixture::new().await;
    let chat = review_chat(&f).await;
    let ticket = reviewed_by(&f, Some(&chat));
    f.end_turn().await;

    assert_eq!(
        return_review(&f, &ticket).await.ticket.status,
        ticketd_core::Status::InProgress
    );
    settle().await;
    return_review(&f, &ticket).await;
    settle().await;

    let updates = f.core().activities(&ticket.reference, 10, 0).unwrap();
    let [update] = updates.as_slice() else {
        panic!("expected one saved review update: {updates:?}");
    };
    let messages = f.submitted();
    let [_, handoff] = messages.as_slice() else {
        panic!("expected the original turn plus one review handoff: {messages:?}");
    };
    assert!(handoff.contains(&format!(
        "ticketd activity show {} {}",
        ticket.reference, update.id
    )));
    assert!(!handoff.contains("Handle a narrow window."));
    assert!(matches!(
        f.core().review_handoff_status(&ticket.reference, "return-review").unwrap(),
        Some(ReviewHandoff::Sent { chat_id }) if chat_id == chat
    ));

    let restored = crate::review_commands::undo_send_back_in_chat(
        &f.chats,
        &ticket.reference,
        "return-review",
        "undo-review",
    )
    .await
    .unwrap();
    assert_eq!(restored.ticket.status, ticketd_core::Status::InReview);
    assert_eq!(restored.notified_chat_id.as_deref(), Some(chat.as_str()));
    assert!(
        f.core()
            .activities(&ticket.reference, 10, 0)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn review_handoff_queues_in_order_waits_for_pause_and_can_be_undone() {
    let f = Fixture::new().await;
    let chat = review_chat(&f).await;
    let ticket = reviewed_by(&f, Some(&chat));
    f.chats
        .send(&chat, "Earlier queued input", SendMode::Queue)
        .await
        .unwrap();
    return_review(&f, &ticket).await;
    settle().await;

    assert_eq!(f.submitted(), ["first"]);
    let queue = f.core().chat_queue(&chat).unwrap();
    assert_eq!(queue.len(), 2);
    assert_eq!(queue[0].text, "Earlier queued input");
    assert!(queue[1].text.contains(&ticket.reference));
    let handoff_id = queue[1].id.clone();

    f.core().set_chat_queue_paused(&chat, true).unwrap();
    f.end_turn().await;
    assert_eq!(f.submitted(), ["first"]);

    let restored = crate::review_commands::undo_send_back_in_chat(
        &f.chats,
        &ticket.reference,
        "return-review",
        "undo-review",
    )
    .await
    .unwrap();
    assert_eq!(restored.ticket.status, ticketd_core::Status::InReview);
    assert_eq!(restored.notified_chat_id, None);
    assert!(!restored.delivery_unconfirmed);
    assert_eq!(f.core().chat_queue(&chat).unwrap().len(), 1);
    assert!(
        f.core()
            .try_record_chat_queue_submission(
                &chat,
                &handoff_id,
                "racing-attempt",
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap()
            .is_none()
    );
    f.chats.resume_queue(&chat).await.unwrap();
    wait_until("the queue goes on", || f.submitted().len() > 1).await;
    assert_eq!(f.submitted(), ["first", "Earlier queued input"]);
}

#[tokio::test(start_paused = true)]
async fn review_handoff_undo_reports_unconfirmed_delivery_after_it_commits() {
    let f = Fixture::new().await;
    let id = review_chat(&f).await;
    let ticket = reviewed_by(&f, Some(&id));
    f.end_turn().await;
    return_review(&f, &ticket).await;
    settle().await;

    let path = f.dir.path().join("workspace.sqlite3");
    let opened = AtomicBool::new(false);
    let chats = Chats::new(
        Arc::new(move || {
            if opened.swap(true, Ordering::SeqCst) {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    None,
                )
                .into());
            }
            ticketd_core::WorkspaceSession::for_file(&path)?.workspace()
        }),
        Vec::new(),
        Vec::new(),
        None,
    );
    let restored = crate::review_commands::undo_send_back_in_chat(
        &chats,
        &ticket.reference,
        "return-review",
        "undo-review",
    )
    .await
    .unwrap();

    assert_eq!(restored.ticket.status, ticketd_core::Status::InReview);
    assert_eq!(restored.notified_chat_id, None);
    assert!(restored.delivery_unconfirmed);
    assert!(
        f.core()
            .activities(&ticket.reference, 10, 0)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn review_handoff_leaves_uncredited_or_archived_reviews_saved() {
    for archived in [false, true] {
        let f = Fixture::new().await;
        let chat = review_chat(&f).await;
        let ticket = reviewed_by(&f, archived.then_some(chat.as_str()));
        if archived {
            f.core().set_chat_archived(&chat, true).unwrap();
        }
        f.end_turn().await;

        let result = return_review(&f, &ticket).await;
        let delivery = serde_json::to_value(&result.review_delivery).unwrap();
        assert_eq!(result.ticket.status, ticketd_core::Status::InProgress);
        assert_eq!(
            delivery["status"]["reason"],
            if archived { "archived" } else { "no_credit" }
        );
        assert_eq!(
            f.core().activities(&ticket.reference, 10, 0).unwrap().len(),
            1
        );
        assert_eq!(f.submitted(), ["first"]);
    }
}

#[tokio::test(start_paused = true)]
async fn review_handoff_keeps_the_ticket_when_the_adapter_refuses_or_cannot_confirm_delivery() {
    for uncertain in [false, true] {
        let f = Fixture::new().await;
        let chat = review_chat(&f).await;
        let ticket = reviewed_by(&f, Some(&chat));
        f.end_turn().await;
        f.fake.script_submit(if uncertain {
            SubmitReply::LoseProcess
        } else {
            SubmitReply::Reject("Harness refused the handoff.".to_owned())
        });

        return_review(&f, &ticket).await;
        settle().await;
        let delivery = serde_json::to_value(
            f.chats
                .review_handoff_status(&ticket.reference, "return-review")
                .unwrap(),
        )
        .unwrap();
        if uncertain {
            assert_eq!(delivery["status"]["kind"], "uncertain");
        } else {
            assert_eq!(delivery["status"]["kind"], "queued");
            assert_eq!(delivery["problem"], "Harness refused the handoff.");
        }
        assert_eq!(
            f.core().show_ticket(&ticket.reference).unwrap().status,
            ticketd_core::Status::InProgress
        );
        assert_eq!(
            f.core().activities(&ticket.reference, 10, 0).unwrap().len(),
            1
        );
        return_review(&f, &ticket).await;
        settle().await;
        assert_eq!(f.submitted().len(), 2);
        if !uncertain {
            let host = f.chats.host().unwrap();
            wait_until("the refused handoff finishes saving", || {
                host.live().get(&chat).is_some_and(|live| !live.saving)
            })
            .await;
            f.chats.resume_queue(&chat).await.unwrap();
            wait_until("the Harness receives the resumed handoff", || {
                f.submitted().len() >= 3
            })
            .await;
            let messages = f.submitted();
            assert_eq!(messages.len(), 3);
            assert_eq!(messages[1], messages[2]);
            assert_eq!(
                f.core().activities(&ticket.reference, 10, 0).unwrap().len(),
                1
            );
        }
    }
}

#[tokio::test]
async fn review_handoff_reopens_the_dormant_chat_through_its_saved_native_session() {
    let f = Fixture::new().await;
    let id = review_chat(&f).await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let ticket = reviewed_by(&f, Some(&id));
    f.end_turn().await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;
    assert!(f.chats.quit().await.is_empty());

    // The closed desktop releases its journal owner before the next one starts.
    let Fixture { dir, chats, .. } = f;
    drop(chats);
    let path = dir.path().join("workspace.sqlite3");
    let adapter = FakeAdapter::codex();
    let restarted = Chats::new(
        Arc::new(move || ticketd_core::WorkspaceSession::for_file(&path)?.workspace()),
        vec![Arc::new(adapter.clone())],
        Vec::new(),
        None,
    );
    crate::review_commands::send_back_to_chat(
        &restarted,
        &ticket.reference,
        "Handle a narrow window.".to_owned(),
        "return-review",
        ticket.status_history_number.unwrap(),
    )
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(10), adapter.wait_for_submissions(1))
        .await
        .expect("the dormant Chat opens and receives the review handoff");

    let opens = adapter.opens();
    let [opened] = opens.as_slice() else {
        panic!("expected one resume: {opens:?}");
    };
    assert_eq!(opened.chat_id, id);
    assert!(matches!(
        &opened.session,
        ticketd_chat_host::SessionStart::Resume(session) if session == &NativeSessionId::new("review-session")
    ));
    assert!(matches!(
        adapter.written().as_slice(),
        [Written::Submit(input)] if input.text.contains(&ticket.reference)
    ));
}

#[tokio::test]
async fn review_handoff_does_not_start_fresh_even_with_earlier_input_queued() {
    let adapter = || {
        FakeAdapter::new(
            &ticketd_core::harnesses::ANTIGRAVITY,
            Capabilities {
                steering: Capability::Unsupported {
                    reason: "fixture waits for the next turn".to_owned(),
                },
            },
        )
    };
    let f = Fixture::with_adapter(adapter()).await;
    let id = review_chat(&f).await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let ticket = reviewed_by(&f, Some(&id));
    f.end_turn().await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;
    assert!(f.chats.quit().await.is_empty());
    let mut workspace = f.core();
    workspace
        .save_chat_input(None, &id, "Earlier queued input")
        .unwrap();

    let Fixture { dir, chats, .. } = f;
    drop(chats);
    let path = dir.path().join("workspace.sqlite3");
    let adapter = adapter();
    adapter.fail_next_open(Problem {
        kind: ProblemKind::NativeHistoryUnavailable,
        message: "The saved history is gone.".to_owned(),
        detail: None,
        resets_at: None,
    });
    let restarted = Chats::new(
        Arc::new(move || ticketd_core::WorkspaceSession::for_file(&path)?.workspace()),
        vec![Arc::new(adapter.clone())],
        Vec::new(),
        None,
    );
    crate::review_commands::send_back_to_chat(
        &restarted,
        &ticket.reference,
        "Handle a narrow window.".to_owned(),
        "return-review",
        ticket.status_history_number.unwrap(),
    )
    .await
    .unwrap();
    wait_until(
        "the failed native reopen pauses the queue in the Workspace",
        || workspace.chat(&id).unwrap().queue_paused,
    )
    .await;
    wait_until(
        "the review handoff reports the native reopen failure",
        || {
            restarted
                .review_handoff_status(&ticket.reference, "return-review")
                .unwrap()
                .problem
                .is_some()
        },
    )
    .await;

    assert!(adapter.opens().is_empty(), "a fresh session must not open");
    assert!(adapter.written().is_empty());
    assert!(workspace.chat(&id).unwrap().queue_paused);
    assert_eq!(workspace.chat_queue(&id).unwrap().len(), 2);
    let delivery = serde_json::to_value(
        restarted
            .review_handoff_status(&ticket.reference, "return-review")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(delivery["problem"], "The saved history is gone.");

    adapter.fail_next_open(failure(ProblemKind::NativeHistoryUnavailable));
    assert!(restarted.check_again(&id).await.is_err());
    assert!(
        adapter.opens().is_empty(),
        "Check again must preserve history"
    );
    assert!(adapter.written().is_empty());
    assert_eq!(workspace.chat_queue(&id).unwrap().len(), 2);

    crate::review_commands::undo_send_back_in_chat(
        &restarted,
        &ticket.reference,
        "return-review",
        "undo-review",
    )
    .await
    .unwrap();
    adapter.fail_next_open(failure(ProblemKind::NativeHistoryUnavailable));
    restarted.check_again(&id).await.unwrap();
    let opens = adapter.opens();
    let [opened] = opens.as_slice() else {
        panic!("expected the normal fallback after Undo: {opens:?}");
    };
    assert!(matches!(
        &opened.session,
        ticketd_chat_host::SessionStart::New
    ));
    assert!(adapter.written().is_empty());
}

#[tokio::test]
async fn review_handoff_prevents_fresh_fallback_during_native_resume() {
    let f = Fixture::with_adapter(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unknown {
                reason: "fixture".to_owned(),
            },
        },
    ))
    .await;
    let id = review_chat(&f).await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let ticket = reviewed_by(&f, Some(&id));
    f.end_turn().await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;

    let opening = f.fake.hold_next_open();
    f.fake
        .fail_next_open(failure(ProblemKind::NativeHistoryUnavailable));
    let host = f.chats.host().unwrap();
    let chat = id.clone();
    let resume = tokio::spawn(async move { host.resume(&chat, ResumeMode::Native).await });
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_open_attempts(2))
        .await
        .expect("the native reopen begins before the handoff");
    return_review(&f, &ticket).await;
    opening.send(()).unwrap();

    assert!(resume.await.unwrap().is_err());
    wait_until(
        "the failed native reopen pauses the queue in the Workspace",
        || f.core().chat(&id).unwrap().queue_paused,
    )
    .await;
    assert_eq!(f.fake.opens().len(), 1, "a fresh session must not open");
    assert_eq!(f.submitted(), ["first"]);
    assert!(f.core().chat(&id).unwrap().queue_paused);
    assert!(matches!(
        f.core().review_handoff_status(&ticket.reference, "return-review").unwrap(),
        Some(ReviewHandoff::Queued { chat_id }) if chat_id == id
    ));
}

#[tokio::test(start_paused = true)]
async fn uncertain_review_handoff_cannot_be_resent_to_a_fresh_session() {
    let f = Fixture::with_adapter(FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Unknown {
                reason: "fixture".to_owned(),
            },
        },
    ))
    .await;
    let id = review_chat(&f).await;
    let ticket = reviewed_by(&f, Some(&id));
    f.end_turn().await;
    f.fake.script_submit(SubmitReply::LoseProcess);
    return_review(&f, &ticket).await;
    settle().await;

    let feedback = &f.core().activities(&ticket.reference, 10, 0).unwrap()[0].id;
    assert!(f.core().chat_queue(&id).unwrap().is_empty());
    f.fake
        .fail_next_open(failure(ProblemKind::NativeHistoryUnavailable));
    f.chats
        .resolve_uncertain(&id, feedback, UncertainDecision::Resend)
        .await
        .unwrap();
    settle().await;

    assert_eq!(
        f.fake.opens().len(),
        1,
        "resend must preserve native history"
    );
    assert_eq!(
        f.submitted().len(),
        2,
        "the uncertain attempt is not repeated"
    );

    let mut core = f.core();
    core.record_chat_session(
        &id,
        "replacement-session",
        ticketd_core::ChatSessionOrigin::FreshSession,
    )
    .unwrap();
    let error = core
        .record_chat_resubmission(&id, feedback, "resend-in-replacement")
        .unwrap_err();
    assert!(error.to_string().contains("the original session"));
    assert!(matches!(
        core.review_handoff_status(&ticket.reference, "return-review").unwrap(),
        Some(ReviewHandoff::Uncertain { chat_id }) if chat_id == id
    ));
}

#[tokio::test(start_paused = true)]
async fn review_handoff_does_not_dispatch_before_a_fresh_runtime_identifies_itself() {
    let f = Fixture::new().await;
    let id = review_chat(&f).await;
    let ticket = reviewed_by(&f, Some(&id));
    f.end_turn().await;
    f.chats.resume(&id, HistorySelection::None).await.unwrap();
    assert_eq!(f.fake.opens().len(), 2);
    let stored = f.core().chat(&id).unwrap();
    assert!(!stored.queue_paused);
    assert_eq!(
        stored.native_session_id.as_deref(),
        Some("review-session"),
        "the new runtime has not yet reported its own ID"
    );

    return_review(&f, &ticket).await;
    settle().await;
    assert_eq!(f.submitted(), ["first"]);
    assert!(f.core().chat(&id).unwrap().queue_paused);
    assert!(matches!(
        f.core().review_handoff_status(&ticket.reference, "return-review").unwrap(),
        Some(ReviewHandoff::Queued { chat_id }) if chat_id == id
    ));
}

fn init_worktree_project(source: &Path) {
    std::fs::create_dir(source).unwrap();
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
        worktree_git::git(source, args);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn slow_worktree_creation_leaves_chat_admission_responsive() {
    use std::os::unix::fs::PermissionsExt;

    let f = Fixture::new().await;
    let source = f.dir.path().join("project");
    init_worktree_project(&source);
    f.core()
        .create_project("Project", source.to_str().unwrap())
        .unwrap();
    let hooks = source.join(".git/hooks");
    let hook = hooks.join("post-checkout");
    std::fs::write(
        &hook,
        r#"#!/bin/sh
hooks_dir=$(dirname "$0")
: > "$hooks_dir/entered"
attempts=0
while [ ! -f "$hooks_dir/release" ]; do
    [ "$attempts" -lt 500 ] || exit 1
    attempts=$((attempts + 1))
    sleep 0.05
done
"#,
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    worktree_git::git(
        &source,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );

    let mut input = f.input("Start in a new checkout");
    input.folder = Some(source.to_str().unwrap().to_owned());
    input.new_worktree = Some(ticketd_core::NewManagedWorktree {
        base_ref: "main".into(),
        branch: "ticketd/slow-checkout".into(),
    });
    let chats = Arc::clone(&f.chats);
    let create = tokio::spawn(async move { chats.create(input).await });
    let entered = hooks.join("entered");
    tokio::time::timeout(Duration::from_secs(10), async {
        while !entered.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Git reached the checkout hook");

    let chats = Arc::clone(&f.chats);
    let admission = tokio::task::spawn_blocking(move || chats.changed());
    let responsive = tokio::time::timeout(Duration::from_secs(3), admission).await;
    std::fs::write(hooks.join("release"), "").unwrap();
    responsive
        .expect("Chat admission remains responsive during Git checkout")
        .unwrap()
        .unwrap();
    assert_eq!(create.await.unwrap().unwrap().send_error, None);
}

#[tokio::test(start_paused = true)]
async fn first_send_retries_a_failed_save_and_launch_in_the_same_owned_worktree() {
    let f = Fixture::new().await;
    let source = f.dir.path().join("project");
    init_worktree_project(&source);
    let project = f
        .core()
        .create_project("Project", source.to_str().unwrap())
        .unwrap();
    let mut input = f.input("Keep this prompt");
    input.links.push(LinkRef {
        kind: LinkKind::Project,
        id: project.id.clone(),
    });
    input.folder = Some(source.to_string_lossy().into_owned());
    input.new_worktree = Some(ticketd_core::NewManagedWorktree {
        base_ref: "refs/heads/main".into(),
        branch: "ticketd/try".into(),
    });
    let choices = f
        .chats
        .worktree_branch_choices(source.to_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(choices.default_ref, "refs/heads/main");

    let db = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER refuse_worktree_chat BEFORE INSERT ON chat_worktrees
         BEGIN SELECT RAISE(ABORT, 'fixture: Chat association failed'); END;",
    )
    .unwrap();
    let save_failure = f.chats.create(input.clone()).await.unwrap_err();
    assert!(save_failure.message.contains("Chat association failed"));
    let prepared_before_save = save_failure.prepared_worktree.unwrap();
    assert_eq!(prepared_before_save.id.to_string(), input.command_id);
    assert!(
        f.core()
            .list_chats(ChatListFilter::Active)
            .unwrap()
            .is_empty()
    );
    db.execute_batch("DROP TRIGGER refuse_worktree_chat;")
        .unwrap();

    let ticket = f
        .core()
        .create_ticket_in_project("Another association", Some(&project.id))
        .unwrap();
    let mut changed_ticket = input.clone();
    changed_ticket.links.push(LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id,
    });
    let different = f.chats.create(changed_ticket).await.unwrap_err();
    assert!(
        different
            .message
            .contains("already used for different content")
    );
    assert!(different.prepared_worktree.is_none());

    f.fake.fail_next_open(Problem {
        kind: ProblemKind::Other,
        message: "Install the missing harness dependency".to_owned(),
        detail: None,
        resets_at: None,
    });
    let refused = f.chats.create(input.clone()).await.unwrap_err();
    assert!(
        refused
            .message
            .contains("Install the missing harness dependency")
    );
    assert!(f.submitted().is_empty());
    let created_chat = &f.core().list_chats(ChatListFilter::Active).unwrap()[0].id;
    f.core().set_project_archived(&project.id, true).unwrap();
    let owned = f.core().managed_worktrees().unwrap();
    assert_eq!(owned.len(), 1);
    let prepared = refused.prepared_worktree.unwrap();
    assert_eq!(prepared.id, owned[0].id);
    assert_eq!(Some(prepared.path.as_str()), owned[0].path.to_str());
    assert_eq!(prepared, prepared_before_save);

    let mut changed = input.clone();
    changed.message = "A different prompt".to_owned();
    let mismatch = f.chats.create(changed).await.unwrap_err();
    assert!(mismatch.prepared_worktree.is_none());
    assert!(
        mismatch
            .message
            .contains("already used for different content"),
        "{mismatch:?}"
    );
    let mut fresh = input.clone();
    fresh.command_id = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        f.chats.create(fresh).await.unwrap_err().code,
        "project_archived"
    );
    assert_eq!(f.core().managed_worktrees().unwrap(), owned);

    let retried = f.chats.create(input.clone()).await.unwrap();
    assert_eq!(&retried.chat_id, created_chat);
    assert_eq!(retried.send_error, None);
    settle().await;
    assert_eq!(f.submitted(), ["Keep this prompt"]);
    assert_eq!(
        f.fake
            .opens()
            .last()
            .unwrap()
            .working_directory
            .canonicalize()
            .unwrap(),
        owned[0].path.canonicalize().unwrap()
    );
    assert_eq!(
        f.core().chat_worktree_id(&retried.chat_id).unwrap(),
        Some(owned[0].id)
    );
    assert_eq!(f.chats.create(input).await.unwrap(), retried);
    assert_eq!(f.core().managed_worktrees().unwrap(), owned);
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn reuse_keeps_the_worktree_and_chat_history_through_folder_recovery() {
    let f = Fixture::new().await;
    let mut workspace = f.core();
    let source = f.dir.path().join("source");
    init_worktree_project(&source);
    let project = workspace
        .create_project("Project", source.to_str().unwrap())
        .unwrap();
    let ticket = workspace
        .create_ticket_in_project("Search index", Some(&project.id))
        .unwrap();
    let worktree = workspace
        .create_managed_worktree(
            uuid::Uuid::new_v4(),
            &source,
            Some(&ticket.id),
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "search-index".into(),
            },
        )
        .unwrap();
    assert_eq!(
        f.chats.worktree_folders().unwrap(),
        std::slice::from_ref(&worktree)
    );
    let input: NewChatInput = serde_json::from_value(json!({
        "command_id": uuid::Uuid::new_v4(),
        "harness_id": f.fake.harness().key.as_str(),
        "folder": worktree.path,
        "worktree_id": worktree.id,
        "links": [{"kind": "ticket", "id": ticket.id}],
        "message": "A shared first message"
    }))
    .unwrap();
    let mut without_identity = input.clone();
    without_identity.worktree_id = None;
    let blocked = f.chats.create(without_identity).await.unwrap_err();
    assert_eq!(blocked.code, "worktree_selection_required");
    assert!(
        workspace
            .list_chats(ChatListFilter::Active)
            .unwrap()
            .is_empty()
    );
    let created = f.chats.create(input.clone()).await.unwrap();
    settle().await;
    assert_eq!(f.chats.create(input).await.unwrap(), created);
    let id = &created.chat_id;
    assert_eq!(workspace.chat_worktree_id(id).unwrap(), Some(worktree.id));
    assert_eq!(
        workspace.managed_worktrees().unwrap(),
        std::slice::from_ref(&worktree)
    );
    let opened_folder = || {
        f.fake
            .opens()
            .last()
            .unwrap()
            .working_directory
            .canonicalize()
            .unwrap()
    };
    assert_eq!(opened_folder(), worktree.path.canonicalize().unwrap());
    f.fake.lose_process().await;
    settle().await;

    f.chats
        .host()
        .unwrap()
        .resume(id, ResumeMode::Native)
        .await
        .unwrap();
    assert_eq!(opened_folder(), worktree.path.canonicalize().unwrap());
    f.fake.lose_process().await;
    settle().await;

    let moved = f.dir.path().join("moved");
    std::fs::rename(&worktree.path, moved).unwrap();
    std::fs::create_dir(&worktree.path).unwrap();
    f.chats.recheck_folders().await.unwrap();
    let (opened, _) = f.open(id).await;
    assert_eq!(
        opened.snapshot.chat.problem.unwrap().kind,
        ChatProblemKind::FolderMissing
    );
    assert!(
        opened.snapshot.items.iter().any(
            |item| matches!(item, Item::User { text, .. } if text == "A shared first message")
        )
    );
    assert!(
        f.chats
            .host()
            .unwrap()
            .resume(id, ResumeMode::Native)
            .await
            .is_err()
    );
    f.chats
        .set_folder(id, source.to_str().unwrap())
        .await
        .unwrap();
    f.chats
        .host()
        .unwrap()
        .resume(id, ResumeMode::Native)
        .await
        .unwrap();
    assert_eq!(opened_folder(), source.canonicalize().unwrap());
    assert_eq!(workspace.chat_worktree_id(id).unwrap(), Some(worktree.id));
}

#[tokio::test(start_paused = true)]
async fn sub_agent_view_exposes_ordered_linked_tickets_trashed_state_and_unlink_suppression() {
    use crate::chat_view::SubAgentLinkedTicket;

    let f = Fixture::new().await;
    let mut workspace = f.core();
    let t1 = workspace.create_ticket("First sub-agent ticket").unwrap();
    let t2 = workspace.create_ticket("Trashed sub-agent ticket").unwrap();
    let t3 = workspace.create_ticket("Third sub-agent ticket").unwrap();
    workspace.set_trashed(&t2.reference, true, None).unwrap();

    let chat_id = f.chat().await;
    f.start_sub_agent(
        "sa-links",
        json!({ "description": "Investigate linked tickets" }),
    )
    .await;

    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-links", &t1.id, true)
            .await
            .unwrap()
    );
    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-links", &t2.id, true)
            .await
            .unwrap()
    );
    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-links", &t3.id, true)
            .await
            .unwrap()
    );
    // Re-linking an already linked Ticket is idempotent.
    assert!(
        !f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-links", &t1.id, true)
            .await
            .unwrap()
    );

    let (opened, changes) = f.open(&chat_id).await;
    let agent = opened
        .snapshot
        .chat
        .sub_agents
        .iter()
        .find(|agent| agent.native_id == "sa-links")
        .expect("sa-links in sub_agents");
    assert_eq!(
        agent.linked_tickets,
        vec![
            SubAgentLinkedTicket {
                project_status: None,
                id: t1.id.clone(),
                reference: t1.reference.clone(),
                title: t1.title.clone(),
                status: "Todo".to_owned(),
                trashed: false,
            },
            SubAgentLinkedTicket {
                project_status: None,
                id: t2.id.clone(),
                reference: t2.reference.clone(),
                title: t2.title.clone(),
                status: "Todo".to_owned(),
                trashed: true,
            },
            SubAgentLinkedTicket {
                project_status: None,
                id: t3.id.clone(),
                reference: t3.reference.clone(),
                title: t3.title.clone(),
                status: "Todo".to_owned(),
                trashed: false,
            },
        ]
    );
    // Sub-agent links never leak into the parent Chat's links.
    assert!(opened.snapshot.chat.links.is_empty());

    // Unlinking emits a resync on open views and records suppression.
    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-links", &t1.id, false)
            .await
            .unwrap()
    );
    settle().await;
    {
        let recorded = lock(&changes);
        assert!(
            recorded.iter().any(|change| change["kind"] == "resync"),
            "expected resync after unlink: {recorded:?}"
        );
    }

    // Subsequent agent write to the unlinked Ticket remains suppressed.
    f.sub_agent_writes(&chat_id, "sa-links", &t1.reference);
    let (after_write, _) = f.open(&chat_id).await;
    let agent = after_write
        .snapshot
        .chat
        .sub_agents
        .iter()
        .find(|agent| agent.native_id == "sa-links")
        .unwrap();
    assert_eq!(
        agent
            .linked_tickets
            .iter()
            .map(|ticket| ticket.id.as_str())
            .collect::<Vec<_>>(),
        vec![t2.id.as_str(), t3.id.as_str()]
    );

    // Explicit Undo (re-link with present=true) clears suppression and restores the Ticket.
    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-links", &t1.id, true)
            .await
            .unwrap()
    );
    let (after_undo, _) = f.open(&chat_id).await;
    let agent = after_undo
        .snapshot
        .chat
        .sub_agents
        .iter()
        .find(|agent| agent.native_id == "sa-links")
        .unwrap();
    assert_eq!(
        agent
            .linked_tickets
            .iter()
            .map(|ticket| ticket.id.as_str())
            .collect::<Vec<_>>(),
        vec![t2.id.as_str(), t3.id.as_str(), t1.id.as_str()]
    );
}

#[tokio::test(start_paused = true)]
async fn set_sub_agent_ticket_link_reports_committed_write_when_host_notification_fails() {
    let f = Fixture::new().await;
    let t1 = f
        .core()
        .create_ticket("Ticket kept linked on notify failure")
        .unwrap();
    let chat_id = f.chat().await;
    f.start_sub_agent(
        "sa-notify-fail",
        json!({ "description": "Sub-agent link survives host shutdown" }),
    )
    .await;

    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-notify-fail", &t1.id, true)
            .await
            .unwrap()
    );

    // Turning off the host forces `host.notify_changed` to fail after SQLite commits.
    let host = f.chats.started_host().expect("started host");
    host.turn_off().await;

    let unlinked = f
        .chats
        .set_sub_agent_ticket_link(&chat_id, "sa-notify-fail", &t1.id, false)
        .await
        .expect("committed unlink must not fail on host notification error");
    assert!(unlinked);
    assert!(
        f.core()
            .ticket_linked_sub_agents(&t1.id)
            .unwrap()
            .is_empty()
    );

    let relinked = f
        .chats
        .set_sub_agent_ticket_link(&chat_id, "sa-notify-fail", &t1.id, true)
        .await
        .expect("committed relink must not fail on host notification error");
    assert!(relinked);
    assert_eq!(
        f.core().ticket_linked_sub_agents(&t1.id).unwrap(),
        vec![ticketd_core::TicketLinkedSubAgent {
            chat_id,
            sub_agent_id: "sa-notify-fail".to_owned(),
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn set_sub_agent_ticket_link_updates_sub_agent_link_digest_for_completed_sub_agent() {
    let f = Fixture::new().await;
    let ticket = f
        .core()
        .create_ticket("Completed sub-agent link ticket")
        .unwrap();
    let chat_id = f.chat().await;
    f.start_sub_agent(
        "sa-digest",
        json!({ "description": "Sub-agent completes with linked ticket" }),
    )
    .await;
    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-digest", &ticket.id, true)
            .await
            .unwrap()
    );
    f.end_sub_agent("sa-digest").await;

    let before_overview = f.chats.overview_digest().unwrap().1;
    let before_digest = f.chats.sub_agent_link_digest().unwrap();
    assert_eq!(
        before_digest,
        vec![(chat_id.clone(), "sa-digest".to_owned(), ticket.id.clone())]
    );

    assert!(
        f.chats
            .set_sub_agent_ticket_link(&chat_id, "sa-digest", &ticket.id, false)
            .await
            .unwrap()
    );

    let after_overview = f.chats.overview_digest().unwrap().1;
    let after_digest = f.chats.sub_agent_link_digest().unwrap();
    assert_eq!(
        after_overview, before_overview,
        "removing a sub-agent link need not change parent Chat summaries"
    );
    assert!(
        after_digest.is_empty(),
        "sub_agent_link_digest must change so chat-overview refreshes Ticket linked Chats"
    );
}

#[tokio::test]
async fn an_explicit_chat_preview_reads_scratch_content_without_an_observation() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("scratch.txt");
    std::fs::write(&file, "scratch content").unwrap();
    let path = file.to_str().unwrap();
    let before = serde_json::to_value(f.core().chat_snapshot(&id, 100).unwrap()).unwrap();

    assert_eq!(f.chats.has_local_file(&id, path).unwrap(), json!("ask"));
    assert!(f.chats.preview_local_file(&id, path).is_err());
    let preview = f
        .chats
        .preview_clicked_file(&id, path, |_| panic!("a local file needs no consent"))
        .unwrap()
        .unwrap();
    let preview = serde_json::to_value(preview).unwrap();
    assert_eq!(preview["kind"], "text");
    assert_eq!(preview["text"], "scratch content");
    assert_eq!(
        serde_json::to_value(f.core().chat_snapshot(&id, 100).unwrap()).unwrap(),
        before
    );
}

#[tokio::test]
async fn a_recording_can_only_open_its_checked_original_while_its_own_tab_is_active() {
    let f = Fixture::new().await;
    let chat = f.chat().await;
    let other = f.chat().await;
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("demo.wav");
    std::fs::write(&path, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
    let preview = f
        .chats
        .preview_clicked_file(&chat, path.to_str().unwrap(), |_| false)
        .unwrap()
        .unwrap();
    let preview = serde_json::to_value(preview).unwrap();
    let id = preview["recording_id"].as_str().unwrap();
    assert!(f.chats.recording_original(&chat, id).is_err());
    f.chats
        .open_recording(&chat, id, "http://tauri.localhost".into())
        .unwrap();
    assert!(f.chats.recording_original(&other, id).is_err());
    let original = f.chats.recording_original(&chat, id).unwrap();
    assert_eq!(original.path().file_name(), path.file_name());
    original.revalidate().unwrap();
    f.chats.close_recording(id);
    assert!(f.chats.recording_original(&chat, id).is_err());

    let retry = f
        .chats
        .preview_clicked_file(&chat, path.to_str().unwrap(), |_| false)
        .unwrap()
        .unwrap();
    let retry = serde_json::to_value(retry).unwrap();
    let id = retry["recording_id"].as_str().unwrap();
    assert!(
        f.chats
            .start_recording(&chat, id, |_| Err(
                std::io::ErrorKind::AddrNotAvailable.into()
            ))
            .is_err()
    );
    f.chats
        .recording_original(&chat, id)
        .unwrap()
        .revalidate()
        .unwrap();
    assert!(f.chats.recording_original(&other, id).is_err());
    f.chats.close_recording(id);
    assert!(f.chats.recording_original(&chat, id).is_err());

    let picked = f
        .chats
        .pick_file_with_player(
            "main",
            || Some(path.clone()),
            |_| true,
            |_| Err(std::io::ErrorKind::AddrNotAvailable.into()),
        )
        .unwrap()
        .unwrap();
    let picked = serde_json::to_value(picked).unwrap();
    assert_eq!(picked["view"]["kind"], "unreadable");
    let receipt = picked["external_id"].as_str().unwrap();
    assert!(
        f.chats
            .picked_file_original("other", receipt, |_| false)
            .is_err()
    );
    f.chats
        .picked_file_original("main", receipt, |_| false)
        .unwrap()
        .revalidate()
        .unwrap();
}

#[tokio::test]
async fn a_picked_fallback_is_bound_to_its_window_and_original() {
    let f = Fixture::new().await;
    let path = f.dir.path().join("legacy.doc");
    std::fs::write(&path, b"old format").unwrap();
    let pick = || {
        let picked = f
            .chats
            .pick_file_preview(
                "main",
                "http://tauri.localhost".into(),
                || Some(path.clone()),
                |_| false,
            )
            .unwrap()
            .unwrap();
        let response = serde_json::to_value(picked).unwrap();
        assert_eq!(response["view"]["kind"], "unreadable");
        response["external_id"].as_str().unwrap().to_owned()
    };

    let receipt = pick();
    assert!(
        f.chats
            .picked_file_original("another-window", &receipt, |_| false)
            .is_err()
    );
    let original = f
        .chats
        .picked_file_original("main", &receipt, |_| false)
        .unwrap();
    assert_eq!(original.path(), path);
    original.revalidate().unwrap();
    drop(original);
    f.chats.close_file_preview("", &receipt);
    assert!(
        f.chats
            .picked_file_original("main", &receipt, |_| false)
            .is_err()
    );

    let receipt = pick();
    std::fs::rename(&path, f.dir.path().join("moved.doc")).unwrap();
    std::fs::write(&path, b"old format").unwrap();
    assert!(
        f.chats
            .picked_file_original("main", &receipt, |_| false)
            .is_err()
    );
}

#[tokio::test]
async fn chat_comment_revision_is_scoped_and_survives_a_fresh_read() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let folder = f.dir.path().join("comments");
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("notes.txt");
    std::fs::write(&path, "before").unwrap();
    let clicked = |path: &Path| {
        serde_json::to_value(
            f.chats
                .preview_clicked_file(&id, path.to_str().unwrap(), |_| false)
                .unwrap()
                .unwrap(),
        )
        .unwrap()
    };
    let fresh = || {
        serde_json::to_value(
            f.chats
                .preview_local_file(&id, "comments/notes.txt")
                .unwrap(),
        )
        .unwrap()
    };
    let original = clicked(&path);
    let reread = fresh();
    assert!(original["revision"].is_string());
    assert_eq!(original["revision"], reread["revision"]);
    assert_ne!(original["refresh_id"], reread["refresh_id"]);

    std::fs::rename(&path, folder.join("moved.txt")).unwrap();
    std::fs::write(&path, "before").unwrap();
    assert_ne!(original["revision"], fresh()["revision"]);

    let outside = tempfile::tempdir().unwrap();
    let scratch = outside.path().join("notes.txt");
    std::fs::write(&scratch, "scratch").unwrap();
    assert!(clicked(&scratch)["revision"].is_string());
}

#[tokio::test]
async fn a_table_comment_checks_the_exact_working_file_revision() {
    let f = Fixture::new().await;
    let chat = f.chat().await;
    let other = f.chat().await;
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("prices.csv");
    std::fs::write(&path, "Item,Price\nPears,8").unwrap();
    let name = path.to_str().unwrap();
    let preview = serde_json::to_value(
        f.chats
            .preview_clicked_file(&chat, name, |_| false)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let revision = preview["revision"].as_str().unwrap();
    let count = lock(&f.chats.restore_state).file_previews.len();

    assert!(
        f.chats
            .check_file_comment_revision(&chat, name, revision)
            .is_ok()
    );
    assert!(
        f.chats
            .check_file_comment_revision(&other, name, revision)
            .is_err()
    );
    assert_eq!(lock(&f.chats.restore_state).file_previews.len(), count);

    std::fs::write(&path, "Item,Price\nPears,9").unwrap();
    assert!(
        f.chats
            .check_file_comment_revision(&chat, name, revision)
            .is_err()
    );

    f.chats
        .close_file_preview(&chat, preview["refresh_id"].as_str().unwrap());
    assert!(
        f.chats
            .check_file_comment_revision(&chat, name, revision)
            .is_err()
    );
}

#[tokio::test]
async fn chat_comment_verification_does_not_allocate_a_preview_or_renew_outside_access() {
    use ticketd_core::chat_line_comments::LineComment;

    let f = Fixture::new().await;
    let chat = f.chat().await;
    let other = f.chat().await;
    let inside = "notes.txt";
    let scratch = tempfile::tempdir().unwrap();
    let outside = scratch.path().join("scratch.txt");
    let text = "first\r\nsecond\rthird\n";
    std::fs::write(f.dir.path().join(inside), text).unwrap();
    std::fs::write(&outside, text).unwrap();
    let outside = outside.to_str().unwrap();
    let local_preview =
        serde_json::to_value(f.chats.preview_local_file(&chat, inside).unwrap()).unwrap();
    let outside_preview = serde_json::to_value(
        f.chats
            .preview_clicked_file(&chat, outside, |_| false)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let comment = |path: &str, preview: &serde_json::Value| -> LineComment {
        serde_json::from_value(json!({
            "lineText": "third",
            "recipient": null,
            "location": {
                "source": { "kind": "file", "path": path },
                "path": path,
                "revision": preview["revision"],
                "line": 3,
                "side": "new"
            }
        }))
        .unwrap()
    };
    f.chats
        .close_file_preview(&chat, local_preview["refresh_id"].as_str().unwrap());
    let count = lock(&f.chats.restore_state).file_previews.len();
    for _ in 0..2 {
        let comments = [
            comment(inside, &local_preview),
            comment(outside, &outside_preview),
        ];
        assert_eq!(
            f.chats
                .validate_line_comments(&chat, &comments, None)
                .unwrap(),
            None
        );
    }
    assert_eq!(lock(&f.chats.restore_state).file_previews.len(), count);
    assert!(
        f.chats
            .validate_line_comments(&other, &[comment(outside, &outside_preview)], None)
            .is_err()
    );
    assert!(
        f.chats
            .validate_line_comments(
                &chat,
                &[comment(outside, &outside_preview)],
                Some("other-recipient".into())
            )
            .unwrap_err()
            .message
            .contains("different recipient")
    );
    f.chats
        .close_file_preview(&chat, outside_preview["refresh_id"].as_str().unwrap());
    assert!(
        f.chats
            .validate_line_comments(&chat, &[comment(outside, &outside_preview)], None)
            .is_err()
    );
    std::fs::write(f.dir.path().join(inside), "first\r\nsecond\rfourth\n").unwrap();
    assert!(
        f.chats
            .validate_line_comments(&chat, &[comment(inside, &local_preview)], None)
            .unwrap_err()
            .message
            .contains("changed")
    );
}

#[tokio::test]
async fn chat_comment_changed_after_preflight_refuses_send_and_queue() {
    let f = Fixture::new().await;
    let chat = f.chat().await;
    f.wait_for_turn(&chat, ChatTurnState::Active).await;
    assert!(f.core().chat_queue(&chat).unwrap().is_empty());
    let name = "notes.txt";
    let path = f.dir.path().join(name);
    std::fs::write(&path, "first\nsecond\n").unwrap();
    let preview = serde_json::to_value(f.chats.preview_local_file(&chat, name).unwrap()).unwrap();
    let anchor = json!({
        "lineText": "second",
        "recipient": null,
        "location": {
            "source": { "kind": "file", "path": name },
            "path": name,
            "revision": preview["revision"],
            "line": 2,
            "side": "new"
        }
    });
    let comments = [serde_json::from_value(anchor.clone()).unwrap()];
    f.chats
        .validate_line_comments(&chat, &comments, None)
        .unwrap();
    std::fs::write(&path, "first\nchanged\n").unwrap();

    for (mode, action) in [(SendMode::Auto, "send"), (SendMode::Queue, "queue")] {
        let guard = serde_json::from_value(json!({
            "action": action, "recipient": null, "lines": [anchor.clone()],
            "selections": [], "pictures": []
        }))
        .unwrap();
        let error = f
            .chats
            .send_sharing(
                &chat,
                "Please check line 2.",
                mode,
                &[],
                Vec::new(),
                None,
                None,
                &[],
                &[],
                Some(guard),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, "comment_changed");
        assert!(error.message.contains("changed"));
    }
    let workspace = f.chats.workspace().unwrap();
    assert!(workspace.chat_queue(&chat).unwrap().is_empty());
}

#[tokio::test]
async fn chat_file_refresh_detects_in_place_edits_and_keeps_the_original_receipt() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let file = f.dir.path().join("notes.txt");
    std::fs::write(&file, "before").unwrap();
    let modified = file.metadata().unwrap().modified().unwrap();
    let preview =
        serde_json::to_value(f.chats.preview_local_file(&id, "notes.txt").unwrap()).unwrap();
    let receipt = preview["refresh_id"].as_str().unwrap();
    assert_eq!(preview["kind"], "text");
    assert_eq!(preview["text"], "before");
    assert_eq!(preview["size"], 6);
    assert!(preview["modified_ms"].is_u64());
    assert!(
        f.chats
            .reread_file(&id, receipt, None, Some(0))
            .unwrap()
            .is_none()
    );

    std::fs::write(&file, "after!").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let refreshed = f
        .chats
        .reread_file(&id, receipt, None, Some(0))
        .unwrap()
        .unwrap();
    let refreshed = serde_json::to_value(refreshed).unwrap();
    assert_eq!(refreshed["text"], "after!");
    assert_eq!(refreshed["size"], preview["size"]);
    assert_eq!(refreshed["modified_ms"], preview["modified_ms"]);
    assert_eq!(refreshed["refresh_id"], preview["refresh_id"]);
    assert_eq!(refreshed["refresh_version"], 1);
    assert!(
        f.chats
            .reread_file(&id, receipt, None, Some(1))
            .unwrap()
            .is_none()
    );
    let resynced = f
        .chats
        .reread_file(&id, receipt, None, Some(0))
        .unwrap()
        .unwrap();
    assert_eq!(serde_json::to_value(resynced).unwrap(), refreshed);
}

#[tokio::test]
async fn chat_file_refresh_does_not_evict_other_open_previews() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let file = f.dir.path().join("changes.txt");
    std::fs::write(f.dir.path().join("notes.txt"), "notes").unwrap();
    std::fs::write(&file, "original").unwrap();
    let notes =
        serde_json::to_value(f.chats.preview_local_file(&id, "notes.txt").unwrap()).unwrap();
    let original =
        serde_json::to_value(f.chats.preview_local_file(&id, "changes.txt").unwrap()).unwrap();
    let notes_id = notes["refresh_id"].as_str().unwrap();
    let changes_id = original["refresh_id"].as_str().unwrap();
    for version in 0..130 {
        std::fs::write(&file, format!("edit {version}")).unwrap();
        let edit = f
            .chats
            .reread_file(&id, changes_id, None, Some(version))
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::to_value(edit).unwrap()["refresh_id"],
            changes_id
        );
    }
    assert!(
        f.chats
            .reread_file(&id, notes_id, None, Some(0))
            .unwrap()
            .is_none()
    );
    f.chats.close_file_preview(&id, changes_id);
    assert_eq!(
        f.chats
            .reread_file(&id, changes_id, None, None)
            .unwrap_err()
            .code,
        "stale"
    );
}

#[tokio::test]
async fn archived_chat_log_pages_are_revision_checked_without_polling() {
    use std::io::Write;

    let f = Fixture::new().await;
    let id = f.chat().await;
    let path = f.dir.path().join("archive.log");
    std::fs::write(&path, "archived line\n".repeat(450_000)).unwrap();
    let live =
        serde_json::to_value(f.chats.preview_local_file(&id, "archive.log").unwrap()).unwrap();
    f.core().set_chat_archived(&id, true).unwrap();
    let preview =
        serde_json::to_value(f.chats.preview_local_file(&id, "archive.log").unwrap()).unwrap();
    let receipt = preview["refresh_id"].as_str().unwrap();
    let start = preview["start"].as_u64().unwrap();
    assert_eq!(preview["refresh_paused"], true);
    let earlier = f
        .chats
        .reread_file(&id, receipt, Some(start), Some(0))
        .unwrap()
        .unwrap();
    let earlier = serde_json::to_value(earlier).unwrap();
    assert_eq!(earlier["start"], 0);
    assert_eq!(earlier["total_bytes"], preview["total_bytes"]);
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut writer = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    writer.write_all(b"X").unwrap();
    writer.set_modified(modified).unwrap();
    drop(writer);
    assert_eq!(
        f.chats
            .reread_file(
                &id,
                live["refresh_id"].as_str().unwrap(),
                Some(start),
                Some(0)
            )
            .unwrap_err()
            .code,
        "log_changed"
    );
    assert_eq!(
        f.chats
            .reread_file(&id, receipt, Some(start), Some(0))
            .unwrap_err()
            .code,
        "log_changed"
    );
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"appended\n")
        .unwrap();
    assert!(
        f.chats
            .reread_file(&id, receipt, None, Some(0))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        f.chats
            .reread_file(&id, receipt, Some(start), Some(0))
            .unwrap_err()
            .code,
        "log_changed"
    );

    f.core().set_chat_archived(&id, false).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(
        f.chats
            .reread_file(&id, receipt, Some(start), Some(0))
            .unwrap_err()
            .code,
        "gone"
    );
    assert_eq!(
        f.chats
            .reread_file(&id, receipt, None, Some(0))
            .unwrap_err()
            .code,
        "gone"
    );
}

#[tokio::test]
async fn chat_file_refresh_rejects_missing_and_replaced_scratch_files() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let outside = tempfile::tempdir().unwrap();
    for replaced in [false, true] {
        let file = outside.path().join("scratch.txt");
        std::fs::write(&file, "original").unwrap();
        let preview = f
            .chats
            .preview_clicked_file(&id, file.to_str().unwrap(), |_| {
                panic!("a local file needs no consent")
            })
            .unwrap()
            .unwrap();
        let preview = serde_json::to_value(preview).unwrap();
        let receipt = preview["refresh_id"].as_str().unwrap();
        std::fs::rename(&file, outside.path().join(format!("moved-{replaced}.txt"))).unwrap();
        if replaced {
            std::fs::write(&file, "replacement").unwrap();
        }
        assert_eq!(
            f.chats
                .reread_file(&id, receipt, None, None)
                .unwrap_err()
                .code,
            if replaced { "replaced" } else { "gone" }
        );
        assert_eq!(
            f.chats
                .reread_file(&id, receipt, None, None)
                .unwrap_err()
                .code,
            "stale"
        );
    }
}

#[tokio::test]
async fn chat_file_refresh_is_bound_to_the_chat_folder_and_workspace_generation() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let other_id = f.chat().await;
    std::fs::write(f.dir.path().join("notes.txt"), "notes").unwrap();
    let preview =
        serde_json::to_value(f.chats.preview_local_file(&id, "notes.txt").unwrap()).unwrap();
    let receipt = preview["refresh_id"].as_str().unwrap();
    assert_eq!(
        f.chats
            .reread_file(&other_id, receipt, None, None)
            .unwrap_err()
            .code,
        "stale"
    );
    let outside = tempfile::tempdir().unwrap();
    f.core()
        .set_chat_execution_folder(&id, outside.path().to_str().unwrap(), false)
        .unwrap();
    assert_eq!(
        f.chats
            .reread_file(&id, receipt, None, None)
            .unwrap_err()
            .code,
        "stale"
    );

    f.core()
        .set_chat_execution_folder(&id, f.dir.path().to_str().unwrap(), false)
        .unwrap();
    assert_eq!(
        f.chats
            .reread_file(&id, receipt, None, None)
            .unwrap_err()
            .code,
        "stale"
    );
    let preview =
        serde_json::to_value(f.chats.preview_local_file(&id, "notes.txt").unwrap()).unwrap();
    let receipt = preview["refresh_id"].as_str().unwrap();
    lock(&f.chats.restore_state).generation += 1;
    assert_eq!(
        f.chats
            .reread_file(&id, receipt, None, None)
            .unwrap_err()
            .code,
        "stale"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn an_explicit_chat_preview_rechecks_its_workspace_after_consent() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let path = r"\\file-server.invalid\share\scratch.txt";
    assert_eq!(f.chats.has_local_file(&id, path).unwrap(), json!("ask"));
    assert!(
        f.chats
            .preview_clicked_file(&id, path, |_| false)
            .unwrap()
            .is_none()
    );
    let error = f.chats.preview_clicked_file(&id, path, |request| {
        assert!(matches!(request, ticketd_core::ClickedChatFileConsent::Network(target) if target == Path::new(path)));
        lock(&f.chats.restore_state).generation += 1;
        true
    }).unwrap_err();
    assert!(error.message.contains(RESTORING_WORKSPACE), "{error:?}");
}

#[tokio::test]
async fn a_chat_reads_only_bounded_passive_images_inside_its_folder() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let root = f.dir.path();
    let outside = tempfile::tempdir().unwrap();
    let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00\x3b";
    let inside = root.join("image.gif");
    std::fs::write(&inside, gif).unwrap();
    std::fs::write(outside.path().join("image.gif"), gif).unwrap();
    std::fs::write(root.join("pretend.png"), b"<html>not an image</html>").unwrap();
    let large = root.join("large.gif");
    std::fs::write(&large, gif).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&large)
        .unwrap()
        .set_len(17 * 1024 * 1024)
        .unwrap();

    let relative = f.chats.read_local_image(&id, "image.gif").unwrap();
    assert_eq!(relative, "data:image/gif;base64,R0lGODlhAQABAAAAADs=");
    assert_eq!(
        f.chats
            .read_local_image(&id, inside.to_str().unwrap())
            .unwrap(),
        relative
    );
    for path in [
        "../outside.gif",
        "sub/../image.gif",
        "pretend.png",
        "large.gif",
        outside.path().join("image.gif").to_str().unwrap(),
    ] {
        assert!(f.chats.read_local_image(&id, path).is_err(), "{path}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.path().join("image.gif"), root.join("escape.gif"))
            .unwrap();
        assert!(f.chats.read_local_image(&id, "escape.gif").is_err());
    }
}

#[tokio::test]
async fn a_chat_reads_structured_diffs_for_its_literal_worktree_paths() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let root = f.dir.path();
    let path = root.join("file.txt");
    worktree_git::git(root, &["init", "--quiet"]);
    std::fs::write(&path, "same\nold\n").unwrap();
    worktree_git::git(root, &["add", "--", "file.txt"]);
    worktree_git::git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "Initial",
        ],
    );
    std::fs::write(&path, "same\nnew\n").unwrap();
    let relative = f.chats.file_diff(&id, "file.txt", None).unwrap();
    let absolute = f
        .chats
        .file_diff(&id, path.to_str().unwrap(), None)
        .unwrap();
    assert_eq!(relative, absolute);
    assert_eq!(
        serde_json::to_value(relative).unwrap(),
        json!({
            "path": "file.txt", "binary": false,
            "revision": absolute.revision.expect("editable diff carries its revision"),
            "hunks": [{"old_start": 1, "old_count": 2, "new_start": 1, "new_count": 2,
                "lines": [{"kind": "context", "text": "same"}, {"kind": "remove", "text": "old"}, {"kind": "add", "text": "new"}]}]
        })
    );
    std::fs::write(&path, "x\n".repeat(25_000)).unwrap();
    let large = f.chats.file_diff(&id, "file.txt", None).unwrap_err();
    assert!(
        large.message.contains("too many lines to preview"),
        "{large:?}"
    );
    assert!(f.chats.file_diff(&id, "nested/../file.txt", None).is_err());
    #[cfg(unix)]
    {
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("escape.txt")).unwrap();
        assert!(f.chats.file_diff(&id, "escape.txt", None).is_err());
    }
}

#[tokio::test]
async fn a_chat_previews_small_edits_with_bounded_context_despite_git_diff_opts() {
    const FIXTURE: &str = "TICKETD_TEST_CHAT_DIFF_OPTS";
    if std::env::var_os(FIXTURE).is_none() {
        // Isolate the inherited Git setting from other tests in this process.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("chats::tests::a_chat_previews_small_edits_with_bounded_context_despite_git_diff_opts")
            .env(FIXTURE, "1")
            .env("GIT_DIFF_OPTS", "--unified=21000")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let f = Fixture::new().await;
    let id = f.chat().await;
    let root = f.dir.path();
    let path = root.join("file.txt");
    let context = "same\n".repeat(10_500);
    worktree_git::git(root, &["init", "--quiet"]);
    std::fs::write(&path, format!("{context}old\n{context}")).unwrap();
    worktree_git::git(root, &["add", "--", "file.txt"]);
    worktree_git::git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "Initial",
        ],
    );
    std::fs::write(&path, format!("{context}new\n{context}")).unwrap();

    let diff = f.chats.file_diff(&id, "file.txt", None).unwrap();
    let [hunk] = diff.hunks.as_slice() else {
        panic!("expected one hunk");
    };
    assert_eq!(
        hunk.lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["same", "same", "same", "old", "new", "same", "same", "same"]
    );
}

#[tokio::test]
async fn a_chat_opened_in_git_metadata_cannot_read_the_checkouts_head() {
    let f = Fixture::new().await;
    let root = f.dir.path();
    worktree_git::git(root, &["init", "--quiet"]);
    std::fs::write(root.join("file.txt"), "outside the Chat\n").unwrap();
    worktree_git::git(root, &["add", "--", "file.txt"]);
    worktree_git::git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "Initial",
        ],
    );
    let metadata = root.join(".git");
    let chat = f
        .core()
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".to_owned(),
                execution_folder: metadata.to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();

    let absent = f.chats.file_diff(&chat.id, "file.txt", None).unwrap();
    assert!(absent.baseline_missing && absent.hunks.is_empty());
    std::fs::write(metadata.join("file.txt"), "inside the Chat\n").unwrap();
    let present = f.chats.file_diff(&chat.id, "file.txt", None).unwrap();
    assert!(present.baseline_missing && present.hunks.is_empty());
}

#[tokio::test]
async fn an_antigravity_step_without_a_saved_patch_uses_the_git_diff() {
    let f = Fixture::new().await;
    let root = f.dir.path();
    let mut workspace = f.core();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "antigravity".to_owned(),
                execution_folder: root.to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    worktree_git::git(root, &["init", "--quiet"]);
    std::fs::create_dir(root.join("old")).unwrap();
    std::fs::write(root.join("old/deleted.txt"), "gone\n").unwrap();
    std::fs::write(root.join("edit.txt"), "same").unwrap();
    worktree_git::git(root, &["add", "--", "edit.txt", "old/deleted.txt"]);
    worktree_git::git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "Initial",
        ],
    );
    std::fs::write(root.join("edit.txt"), "same\n").unwrap();
    std::fs::write(root.join("created.txt"), "").unwrap();
    std::fs::remove_dir_all(root.join("old")).unwrap();
    for (id, path, old) in [
        ("edit", "edit.txt", json!("")),
        ("create", "created.txt", json!(null)),
    ] {
        workspace.record_chat_observations(&chat.id, vec![ticketd_core::ChatObservation::Tool {
            tool_id: id.to_owned(),
            turn_id: None,
            owner: ChatOwner::Main,
            name: "Edit".to_owned(),
            input: json!({"kind": "edit", "content": [{"type": "diff", "path": path, "oldText": old, "newText": ""}]}).to_string(),
            state: ticketd_core::ChatToolState::Completed,
            output: None,
        }]).unwrap();
    }

    let edited = f
        .chats
        .file_diff(&chat.id, "edit.txt", Some("edit"))
        .unwrap();
    assert_eq!(
        serde_json::to_value(&edited.hunks[0].lines).unwrap(),
        json!([
            {"kind":"remove", "text":"same", "no_newline":true}, {"kind":"add", "text":"same"},
        ])
    );
    let created = f
        .chats
        .file_diff(&chat.id, "created.txt", Some("create"))
        .unwrap();
    assert_eq!(created.change, Some(ticketd_core::ChatFileDiffKind::Added));
    let deleted = f
        .chats
        .file_diff(&chat.id, "old/deleted.txt", None)
        .unwrap();
    assert_eq!(
        deleted.change,
        Some(ticketd_core::ChatFileDiffKind::Deleted)
    );
    assert_eq!(deleted.hunks[0].lines[0].text, "gone");
}

#[tokio::test]
async fn an_edit_step_can_preview_its_recorded_diff_after_the_file_changes_again() {
    let f = Fixture::new().await;
    let chat = f.chat().await;
    let other = f.chat().await;
    std::fs::write(f.dir.path().join("file.txt"), "newer\n").unwrap();
    f.core()
        .record_chat_observations(
            &chat,
            vec![ticketd_core::ChatObservation::Tool {
        tool_id: "edit".to_owned(),
        turn_id: None,
        owner: ChatOwner::Main,
        name: "Edit".to_owned(),
        input: json!({"type": "fileChange", "changes": [{
            "path": "file.txt", "kind": {"type": "update"}, "diff": "@@ -3 +3 @@\n-old\n+new\n",
        }]}).to_string(),
        state: ticketd_core::ChatToolState::Completed,
        output: None,
    }],
        )
        .unwrap();

    let diff = f.chats.file_diff(&chat, "file.txt", Some("edit")).unwrap();
    let [hunk] = diff.hunks.as_slice() else {
        panic!("expected the recorded hunk")
    };
    assert_eq!(hunk.old_start, 3);
    assert_eq!(
        hunk.lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["old", "new"]
    );
    assert!(f.chats.file_diff(&other, "file.txt", Some("edit")).is_err());
}

#[tokio::test]
async fn a_changed_file_report_uses_its_steps_patch_or_reports_a_missing_baseline() {
    let f = Fixture::new().await;
    let mut workspace = f.core();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".to_owned(),
                execution_folder: f.dir.path().to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let turn = "turn-for-report".to_owned();
    workspace
        .record_chat_observations(
            &chat,
            vec![ticketd_core::ChatObservation::TurnStarted {
                turn_id: turn.clone(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    std::fs::write(f.dir.path().join("matched.txt"), "newer\n").unwrap();
    std::fs::write(f.dir.path().join("unmatched.txt"), "existing file\n").unwrap();

    for (id, name, input) in [
        (
            "edit",
            "Edit",
            json!({"type": "fileChange", "changes": [{
                "path": "matched.txt", "kind": {"type": "update"},
                "diff": "@@ -3 +3 @@\n-old\n+new\n",
            }]}),
        ),
        (
            "files",
            ticketd_chat_host::records::FILES_RECORD_NAME,
            json!({"files": [
                {"path": "matched.txt", "kind": "modified", "confirmed": true},
                {"path": "unmatched.txt", "kind": "modified", "confirmed": true},
            ]}),
        ),
    ] {
        workspace
            .record_chat_observations(
                &chat,
                vec![ticketd_core::ChatObservation::Tool {
                    tool_id: id.to_owned(),
                    turn_id: Some(turn.clone()),
                    owner: ChatOwner::Main,
                    name: name.to_owned(),
                    input: input.to_string(),
                    state: ticketd_core::ChatToolState::Completed,
                    output: None,
                }],
            )
            .unwrap();
    }

    let absolute = f.dir.path().join("matched.txt");
    let patch = f
        .chats
        .file_diff(&chat, absolute.to_str().unwrap(), Some("files"))
        .unwrap();
    assert_eq!(patch.path, "matched.txt");
    assert_eq!(patch.hunks[0].old_start, 3);
    assert_eq!(patch.hunks[0].lines[0].text, "old");
    let unmatched = f
        .chats
        .file_diff(&chat, "unmatched.txt", Some("files"))
        .unwrap();
    assert!(unmatched.baseline_missing);
    assert!(unmatched.hunks.is_empty());
    assert!(unmatched.change.is_none());
}

#[tokio::test]
async fn a_late_acknowledgment_keeps_input_in_its_childs_history() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let mut core = f.core();
    let started = |run: &str| ticketd_core::ChatObservation::SubAgentStarted {
        native_id: "child".to_owned(),
        parent: None,
        tool_id: None,
        turn_id: None,
        native_run_id: Some(run.to_owned()),
        background: true,
        payload: "{}".to_owned(),
    };
    core.record_chat_observations(
        &id,
        vec![
            started("first"),
            ticketd_core::ChatObservation::SubAgentEnded {
                native_id: "child".to_owned(),
                native_run_id: Some("first".to_owned()),
                state: ticketd_core::ChatSubAgentState::Completed,
                stopped_by: None,
                stop_reason: None,
                detail: None,
            },
        ],
    )
    .unwrap();
    core.begin_chat_sub_agent_input(
        &id,
        "child",
        "direct",
        "Check again",
        ChatSubmissionIntent::NewTurn,
    )
    .unwrap();
    core.record_chat_observations(&id, vec![started("parent-run")])
        .unwrap();
    core.settle_chat_sub_agent_input(
        &id,
        "child",
        "direct",
        ticketd_core::ChatSubAgentInputOutcome::Accepted {
            native_run_id: "person-run".to_owned(),
        },
    )
    .unwrap();
    drop(core);

    let (opened, _) = f.open(&id).await;
    let items = serde_json::to_value(&opened.snapshot.items).unwrap();
    let input = items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["text"] == "Check again")
        .expect("the accepted input appears in the reopened Chat");
    assert_eq!(input["owner"], "child");
    assert_eq!(input["turn_id"], "child:native-run:person-run");
    assert_eq!(input["delivery"], "delivered");
    let state = serde_json::to_value(&opened.snapshot.chat).unwrap();
    assert_eq!(state["sub_agents"][0]["status"], "running");
}

#[tokio::test]
async fn a_chat_previews_its_saved_html_text_and_pdf_snapshots_in_memory() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let other = f.chat().await;
    let mut core = f.core();

    let pdf = b"leading preamble\n%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n%%EOF\n";
    let files = [
        ChatAttachmentContent::from_data_url(
            "report.html",
            "data:text/html;base64,PGgxPlJlcG9ydDwvaDE+",
            1024,
        )
        .unwrap(),
        ChatAttachmentContent::from_data_url(
            "notes.txt",
            "data:text/plain;base64,RXhhbXBsZSBoZWFkZXI6ICVQREYtMS43Cg==",
            1024,
        )
        .unwrap(),
        ChatAttachmentContent::from_data_url(
            "report.pdf",
            concat!(
                "data:application/pdf;base64,bGVhZGluZyBwcmVhbWJsZQolUERGLTEuNwoxIDAgb2JqCjw8IC9U",
                "eXBlIC9DYXRhbG9nID4+CmVuZG9iagolJUVPRgo=",
            ),
            1024,
        )
        .unwrap(),
    ];
    let saved = core
        .save_chat_input_with_attachments(None, &id, "My files", &files)
        .unwrap();
    assert_eq!(saved.attachments.len(), 3);
    for (file, expected) in saved.attachments.iter().zip([
        json!({"kind":"html", "text":"<h1>Report</h1>"}),
        json!({"kind":"text", "text":"Example header: %PDF-1.7\n"}),
        json!({"kind":"pdf"}),
    ]) {
        let preview = f.chats.attachment_preview(&id, &file.id).unwrap();
        assert_eq!(serde_json::to_value(preview).unwrap(), expected);
        assert!(f.chats.attachment_preview(&other, &file.id).is_err());
    }
    let [html, text, report] = saved.attachments.as_slice() else {
        panic!("expected three saved attachments");
    };
    assert_eq!(f.chats.attachment_pdf(&id, &report.id).unwrap(), pdf);
    assert!(f.chats.attachment_pdf(&id, &html.id).is_err());
    assert!(f.chats.attachment_pdf(&id, &text.id).is_err());
    assert!(f.chats.attachment_pdf(&other, &report.id).is_err());
}

#[tokio::test(start_paused = true)]
async fn sub_agent_ticket_link_write_is_refused_while_workspace_restore_is_replacing() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let ticket = f.core().create_ticket("Before restore").unwrap();
    let backup = f.dir.path().join("valid.ticketd-backup");
    assert!(f.core().backup(&backup).unwrap());
    let live = f.dir.path().join("workspace.sqlite3");

    let (started, replacing) = oneshot::channel();
    let (finish, finishing) = oneshot::channel();
    let restore = tokio::spawn({
        let chats = f.chats.clone();
        let backup = backup.clone();
        let live = live.clone();
        async move {
            chats
                .restore(backup, move |backup| {
                    started.send(()).unwrap();
                    finishing.blocking_recv().unwrap();
                    ticketd_core::WorkspaceSession::for_file(live).and_then(|session| {
                        session.exclusive(|path| Workspace::restore(path, backup))
                    })
                })
                .await
        }
    });
    replacing.await.unwrap();

    let err = f
        .chats
        .set_sub_agent_ticket_link(&id, "sa-1", &ticket.id, true)
        .await
        .unwrap_err();
    assert_eq!(err.message, RESTORING_WORKSPACE);

    finish.send(()).unwrap();
    restore.await.unwrap().unwrap();
    assert!(f.core().sub_agent_linked_tickets(&id).unwrap().is_empty());
}

#[tokio::test]
async fn delayed_open_after_restore_refuses_stale_snapshot_and_leaves_replacement_unseen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());

    let fake = FakeAdapter::codex();
    let holder: Arc<std::sync::OnceLock<std::sync::Weak<Chats>>> =
        Arc::new(std::sync::OnceLock::new());
    let bump_during_attach = Arc::new(AtomicBool::new(false));
    let bump_during_checkout = Arc::new(AtomicBool::new(false));
    let checkout_base = Arc::new(AtomicU64::new(0));
    let chats = Chats::new(
        Arc::new({
            let path = path.clone();
            let holder = Arc::clone(&holder);
            let bump_during_attach = Arc::clone(&bump_during_attach);
            let bump_during_checkout = Arc::clone(&bump_during_checkout);
            let checkout_base = Arc::clone(&checkout_base);
            move || {
                if let Some(chats) = holder.get().and_then(std::sync::Weak::upgrade)
                    && (bump_during_attach.swap(false, Ordering::SeqCst)
                        || (chats.workspace_uses.load(Ordering::SeqCst)
                            > checkout_base.load(Ordering::SeqCst)
                            && bump_during_checkout.swap(false, Ordering::SeqCst)))
                {
                    lock(&chats.restore_state).generation += 1;
                }
                ticketd_core::WorkspaceSession::for_file(&path)?.workspace()
            }
        }),
        vec![Arc::new(fake.clone())],
        vec![(
            "claude-code",
            "Claude Code is unavailable: the bridge is missing.".to_owned(),
        )],
        None,
    );
    holder.set(Arc::downgrade(&chats)).unwrap();

    let created = chats
        .create(NewChatInput {
            board: None,
            home: None,
            command_id: uuid::Uuid::new_v4().to_string(),
            harness_id: fake.harness().key.as_str().to_owned(),
            codex_account_id: None,
            folder: Some(dir.path().to_string_lossy().into_owned()),
            new_worktree: None,
            worktree_id: None,
            links: Vec::new(),
            message: "first".to_owned(),
            attachments: Vec::new(),
            notes: Vec::new(),
            new_design: false,
            template_draft: None,
            model: None,
            effort: None,
            permission: None,
        })
        .await
        .unwrap();
    settle().await;
    assert_eq!(created.send_error, None);
    let id = created.chat_id;

    let core = Workspace::open(&path).unwrap();
    wait_until("the first Turn starts", || {
        core.chat_latest_turn(&id)
            .unwrap()
            .is_some_and(|t| t.state == ChatTurnState::Active)
    })
    .await;
    assert!(
        fake.emit(EventKind::TurnEnded {
            turn: turn(),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await
    );
    settle().await;
    wait_until("the first Turn completes", || {
        core.chat_latest_turn(&id)
            .unwrap()
            .is_some_and(|t| t.state == ChatTurnState::Completed)
    })
    .await;
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);

    // Case 1: restore completes while `attach_with_history` is awaiting, before `self.workspace()`.
    let uses_before_attach = chats.workspace_uses.load(Ordering::SeqCst);
    bump_during_attach.store(true, Ordering::SeqCst);
    let Err(err) = chats.open(&id, None, false, Arc::new(|_| true)).await else {
        panic!("stale attach snapshot must be refused after restore");
    };
    assert_eq!(err.message, RESTORING_WORKSPACE);
    assert_eq!(
        chats.workspace_uses.load(Ordering::SeqCst),
        uses_before_attach
    );
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);
    assert!(lock(&chats.feeds).is_empty());

    // Case 2: restore completes during the post-attach `self.workspace()` checkout before `try_mark_seen`.
    let uses_before_checkout = chats.workspace_uses.load(Ordering::SeqCst);
    checkout_base.store(uses_before_checkout, Ordering::SeqCst);
    bump_during_checkout.store(true, Ordering::SeqCst);
    let Err(err) = chats.open(&id, None, false, Arc::new(|_| true)).await else {
        panic!("post-checkout open must be refused after restore");
    };
    assert_eq!(err.message, RESTORING_WORKSPACE);
    assert_eq!(
        chats.workspace_uses.load(Ordering::SeqCst),
        uses_before_checkout + 1
    );
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);
    assert!(lock(&chats.feeds).is_empty());

    // Case 3: an active restore starting right before feed registration also refuses registration.
    lock(&chats.restore_state).replacing = true;
    let Err(err) = chats.open(&id, None, false, Arc::new(|_| true)).await else {
        panic!("open during active restore must be refused before registering a feed");
    };
    assert_eq!(err.message, RESTORING_WORKSPACE);
    assert_eq!(core.chat(&id).unwrap().seen_through, 0);
    assert!(lock(&chats.feeds).is_empty());
    lock(&chats.restore_state).replacing = false;

    // Without an intervening restore, opening succeeds and marks the Chat seen.
    let opened = chats
        .open(&id, None, false, Arc::new(|_| true))
        .await
        .unwrap();
    assert!(!opened.snapshot.chat.unseen);
    assert!(core.chat(&id).unwrap().seen_through > 0);
    chats.close(opened.subscription);
}

fn seed_archived_idle_chats(workspace: &mut Workspace, folder: &str, prefix: &str, count: usize) {
    for i in 0..count {
        let chat = workspace
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: Some(format!("{prefix} {i}")),
                    harness: "codex".to_owned(),
                    execution_folder: folder.to_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        workspace.set_chat_archived(&chat.id, true).unwrap();
    }
}

async fn seed_archived_approval(f: &Fixture, request_id: &str, description: &str) -> String {
    let chat_id = f.chat().await;
    f.core().set_chat_archived(&chat_id, true).unwrap();
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new(request_id),
        turn: Some(turn()),
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: description.to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
        },
        detail: None,
    }))
    .await;
    chat_id
}

#[tokio::test(start_paused = true)]
async fn list_attention_returns_empty_lists_without_building_rows_when_workspace_has_no_chats() {
    let empty = Fixture::new().await;
    let before_empty = empty.chats.rows_built.load(Ordering::SeqCst);
    let empty_attention = empty.chats.list_attention().unwrap();
    assert_eq!(
        empty.chats.rows_built.load(Ordering::SeqCst) - before_empty,
        0
    );
    assert!(empty_attention.active.is_empty());
    assert!(empty_attention.archived.is_empty());
}

#[tokio::test(start_paused = true)]
async fn list_attention_builds_one_row_per_chat_across_mixed_active_and_archived_lists() {
    use ticketd_core::{ChatObservation, ChatOwner, NewChat};

    // Mixed 10 active / 90 archived (100 distinct Chats): includes archived Approval,
    // archived Question, archived Failed, and idle archived rows.
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let folder = f.dir.path().to_string_lossy().into_owned();
    let mut workspace = f.core();
    for i in 0..9 {
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: Some(format!("Active {i}")),
                    harness: "codex".to_owned(),
                    execution_folder: folder.clone(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let turn_id = format!("active-turn-{i}");
        workspace
            .record_chat_observations(
                &chat.id,
                vec![
                    ChatObservation::TurnStarted {
                        turn_id: turn_id.clone(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::AssistantText {
                        message_id: format!("active-msg-{i}"),
                        turn_id: Some(turn_id.clone()),
                        owner: ChatOwner::Main,
                        text: format!("Active reply {i}"),
                        complete: true,
                    },
                    ChatObservation::TurnEnded {
                        turn_id,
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
    // 10th active Chat (starts working, then loses process so live Rank::Failed stays live).
    drop(workspace);
    f.fake.fail_next_open(failure(ProblemKind::Other));
    f.chats.create(f.input("Active failed")).await.unwrap();
    settle().await;

    // Seed 87 idle archived Chats first, plus 3 live archived Chats (Approval, Question, Failed).
    {
        let mut workspace = f.core();
        seed_archived_idle_chats(&mut workspace, &folder, "Archived idle", 87);
    }

    let arch_approval = seed_archived_approval(&f, "arch-approval-req", "Run checks").await;

    let mut claude_input = f.input("Archived question");
    claude_input.harness_id = "claude-code".to_owned();
    let arch_question = f.chats.create(claude_input).await.unwrap().chat_id;
    settle().await;
    f.core().set_chat_archived(&arch_question, true).unwrap();
    assert!(
        claude
            .emit(EventKind::InteractionRequested(InteractionRequest {
                request: NativeRequestId::new("arch-question-req"),
                turn: Some(turn()),
                owner: None,
                item: None,
                kind: InteractionKind::Question {
                    questions: vec![ticketd_chat_host::Question {
                        id: "q1".to_owned(),
                        prompt: "Choose target".to_owned(),
                        options: vec![choice("A", None)],
                        multi_select: false,
                    }],
                },
                detail: None,
            }))
            .await
    );
    settle().await;

    f.fake.fail_next_open(failure(ProblemKind::Other));
    let arch_failed = f
        .chats
        .create(f.input("Archived failed"))
        .await
        .unwrap()
        .chat_id;
    settle().await;
    f.core().set_chat_archived(&arch_failed, true).unwrap();

    let before_mixed = f.chats.rows_built.load(Ordering::SeqCst);
    let mixed = f.chats.list_attention().unwrap();
    let built_mixed = f.chats.rows_built.load(Ordering::SeqCst) - before_mixed;
    assert_eq!(built_mixed, 100);
    assert_eq!(mixed.active.len(), 10);
    assert_eq!(mixed.archived.len(), 90);
    assert_eq!(mixed.active, f.chats.list(ChatListFilter::Active).unwrap());
    assert_eq!(
        mixed.archived,
        f.chats.list(ChatListFilter::Archived).unwrap()
    );
    for id in [arch_approval, arch_question, arch_failed] {
        assert!(
            mixed
                .archived
                .iter()
                .any(|row| row.id == id && !row.needs_you)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn list_attention_does_not_count_an_archived_approval_or_build_it_twice() {
    // 0 active, 30 archived including 1 archived Approval.
    let many = Fixture::new().await;
    let many_folder = many.dir.path().to_string_lossy().into_owned();
    {
        let mut many_ws = many.core();
        seed_archived_idle_chats(&mut many_ws, &many_folder, "Many archived", 29);
    }
    let _many_approval = seed_archived_approval(&many, "many-approval-req", "Deploy").await;

    let before_many = many.chats.rows_built.load(Ordering::SeqCst);
    let many_attention = many.chats.list_attention().unwrap();
    assert_eq!(
        many.chats.rows_built.load(Ordering::SeqCst) - before_many,
        30
    );
    assert!(many_attention.active.is_empty());
    assert_eq!(many_attention.archived.len(), 30);
    assert_eq!(
        many_attention.active,
        many.chats.list(ChatListFilter::Active).unwrap()
    );
    assert_eq!(
        many_attention.archived,
        many.chats.list(ChatListFilter::Archived).unwrap()
    );
}

#[tokio::test(start_paused = true)]
async fn list_attention_refreshes_linked_ticket_status_and_preserves_project_and_cut_title() {
    use ticketd_core::{Status, TicketPatch, TicketTagColor};

    let f = Fixture::new().await;
    let project_dir = f.dir.path().join("web-app");
    let other_dir = f.dir.path().join("other-work");
    std::fs::create_dir_all(&project_dir).unwrap();
    std::fs::create_dir_all(&other_dir).unwrap();

    let (project, t_first, t_second, doc, plan) = {
        let mut core = f.core();
        let project = core
            .create_project("Web App", &project_dir.to_string_lossy())
            .unwrap();
        let t_first = core.create_ticket("First linked ticket").unwrap();
        let t_first = core
            .change_ticket(
                &t_first.reference,
                TicketPatch {
                    project_id: Some(Some(project.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        let t_second = core.create_ticket("Second linked ticket").unwrap();
        let doc = core
            .create_document(Some("Architecture notes"), "Context body")
            .unwrap();
        let plan = core.create_plan("Release plan").unwrap();
        (project, t_first, t_second, doc, plan)
    };

    // Active Chat in project folder with legacy mid-word-cut stored title (`title_is_custom == false`)
    // and mixed link kinds.
    let first_line = "Investigate intermittent database lock contention during concurrent desktop reads and writes";
    let stored_cut: String = first_line.chars().take(chat_view::TITLE_LIMIT).collect();
    let active_chat = {
        let mut core = f.core();
        let chat = core
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: Some(stored_cut),
                    harness: "codex".to_owned(),
                    execution_folder: project_dir.to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: vec![
                        ChatLink {
                            id: t_first.id.clone(),
                            kind: ChatLinkKind::Ticket,
                        },
                        ChatLink {
                            id: doc.id.clone(),
                            kind: ChatLinkKind::Document,
                        },
                        ChatLink {
                            id: plan.id.clone(),
                            kind: ChatLinkKind::Plan,
                        },
                        ChatLink {
                            id: t_second.id.clone(),
                            kind: ChatLinkKind::Ticket,
                        },
                    ],
                },
            )
            .unwrap();
        core.save_chat_input(None, &chat.id, first_line).unwrap();
        chat.id
    };

    // Archived Chat in non-project folder with explicit Project, Ticket, Document, Plan links and pending Approval.
    let mut archived_input = f.input("Archived approval with links");
    archived_input.folder = Some(other_dir.to_string_lossy().into_owned());
    archived_input.links = vec![
        LinkRef {
            kind: LinkKind::Project,
            id: project.id.clone(),
        },
        LinkRef {
            kind: LinkKind::Ticket,
            id: t_first.id.clone(),
        },
        LinkRef {
            kind: LinkKind::Document,
            id: doc.id.clone(),
        },
        LinkRef {
            kind: LinkKind::Plan,
            id: plan.id.clone(),
        },
    ];
    let archived_chat = f.chats.create(archived_input).await.unwrap().chat_id;
    settle().await;
    f.core().set_chat_archived(&archived_chat, true).unwrap();
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("linked-approval"),
        turn: Some(turn()),
        owner: None,
        item: None,
        kind: InteractionKind::Approval {
            proposed_edits: None,
            description: "Run checks".to_owned(),
            reason: None,
            decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
        },
        detail: None,
    }))
    .await;

    // Prime overview cache while Ticket is still Todo.
    let (_, cached_before, _) = f.chats.overview_digest().unwrap();
    assert_eq!(
        cached_before
            .iter()
            .find(|row| row.id == active_chat)
            .unwrap()
            .tickets[0]
            .status,
        "Todo"
    );

    let before = f.chats.list_attention().unwrap();
    let active_row = before
        .active
        .iter()
        .find(|row| row.id == active_chat)
        .unwrap();
    assert_eq!(
        active_row.title,
        chat_view::cut_at_word(first_line, chat_view::TITLE_LIMIT)
    );
    assert_eq!(
        active_row.project.as_ref().map(|p| p.id.as_str()),
        Some(project.id.as_str())
    );
    assert_eq!(
        active_row
            .tickets
            .iter()
            .map(|t| (t.reference.as_str(), t.status.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (t_first.reference.as_str(), "Todo"),
            (t_second.reference.as_str(), "Todo")
        ]
    );

    let archived_row = before
        .archived
        .iter()
        .find(|row| row.id == archived_chat)
        .unwrap();
    assert_eq!(
        archived_row.project.as_ref().map(|p| p.title.as_str()),
        Some("Web App")
    );
    assert_eq!(
        archived_row
            .tickets
            .iter()
            .map(|t| (t.reference.as_str(), t.status.as_str()))
            .collect::<Vec<_>>(),
        vec![(t_first.reference.as_str(), "Todo")]
    );

    // Move the linked ticket to a named review status.
    f.core()
        .add_project_status(
            &project.id,
            "Needs human review",
            Status::InReview,
            TicketTagColor::Purple,
            None,
        )
        .unwrap();
    let updated = f
        .core()
        .change_ticket(
            &t_first.reference,
            TicketPatch {
                project_status: Some("Needs human review".to_owned()),
                ..Default::default()
            },
        )
        .unwrap();

    // Cached overview stays stale without rebuilding rows; list_attention returns fresh In review in both lists.
    let built_before_overview = f.chats.rows_built.load(Ordering::SeqCst);
    let (_, cached_after, _) = f.chats.overview_digest().unwrap();
    assert_eq!(
        f.chats.rows_built.load(Ordering::SeqCst),
        built_before_overview
    );
    assert_eq!(
        cached_after
            .iter()
            .find(|row| row.id == active_chat)
            .unwrap()
            .tickets[0]
            .status,
        "Todo"
    );

    assert_eq!(
        updated.project_status.as_ref().unwrap().name,
        "Needs human review"
    );
    let after = f.chats.list_attention().unwrap();
    for (rows, id) in [
        (&after.active, &active_chat),
        (&after.archived, &archived_chat),
    ] {
        let row = rows.iter().find(|row| &row.id == id).unwrap();
        assert_eq!(row.tickets[0].status, "In review");
        assert_eq!(row.tickets[0].project_status, updated.project_status);
    }
}

#[tokio::test(start_paused = true)]
async fn list_attention_preserves_missing_folder_note_folder_and_sub_agent_details() {
    let f = Fixture::new().await;
    let folder = f.dir.path().join("work");
    let moved = f.dir.path().join("moved");
    std::fs::create_dir(&folder).unwrap();

    let ticket = f.core().create_ticket("Sub-agent work ticket").unwrap();
    let mut input = f.input("Archived sub-agent approval");
    input.folder = Some(folder.to_string_lossy().into_owned());
    input.links = vec![LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id.clone(),
    }];
    let chat_id = f.chats.create(input).await.unwrap().chat_id;
    settle().await;
    f.start_sub_agent("sa-check", json!({ "description": "Verify rate limiter" }))
        .await;
    f.core()
        .set_sub_agent_ticket_link(&chat_id, "sa-check", &ticket.id, true)
        .unwrap();
    f.sub_agent_asks("sa-check", "sa-approval").await;
    f.core().set_chat_archived(&chat_id, true).unwrap();

    let initial = f.chats.list_attention().unwrap();
    assert!(initial.active.is_empty());
    assert_eq!(initial.archived.len(), 1);
    let row = &initial.archived[0];
    assert_eq!(row.folder_name.as_deref(), Some("work"));
    assert_eq!(row.problem, None);
    assert_eq!(row.status.rank, Rank::Idle);
    assert_eq!(row.status.detail.as_deref(), Some("Verify rate limiter"));

    let linked = f
        .chats
        .linked_to(&LinkRef {
            kind: LinkKind::Ticket,
            id: ticket.id.clone(),
        })
        .unwrap();
    assert_eq!(linked.len(), 2);
    let sub_row = linked.iter().find(|row| row.sub_agent.is_some()).unwrap();
    assert_eq!(
        sub_row.sub_agent.as_ref().map(|sub| sub.id.as_str()),
        Some("sa-check")
    );
    let agents = f.chats.ticket_agents(&ticket.id).unwrap();
    assert!(agents.iter().any(|agent| {
        agent.sub_agent.as_deref() == Some("sa-check") && agent.approval.is_some()
    }));

    // Remove the folder without calling recheck_folders first: list_attention detects FolderMissing
    // and notes it in missing_folders so recheck_folders sees no unreported change.
    std::fs::rename(&folder, &moved).unwrap();
    let digest_before = f.chats.digest();
    let missing = f.chats.list_attention().unwrap();
    assert_eq!(missing.archived[0].folder_name, None);
    assert_eq!(
        missing.archived[0].problem,
        Some(ChatProblemKind::FolderMissing)
    );
    f.chats.recheck_folders().await.unwrap();
    assert_eq!(f.chats.digest(), digest_before);

    // Restoring the folder clears FolderMissing in list_attention and note_folder clears missing_folders.
    std::fs::rename(&moved, &folder).unwrap();
    let restored = f.chats.list_attention().unwrap();
    assert_eq!(restored.archived[0].folder_name.as_deref(), Some("work"));
    assert_eq!(restored.archived[0].problem, None);
    f.chats.recheck_folders().await.unwrap();
    assert_eq!(f.chats.digest(), digest_before);
}

#[tokio::test(start_paused = true)]
async fn list_attention_preserves_dispatch_refused_queue_distinction_and_failed_turn_check() {
    let f = Fixture::new().await;
    let refused_chat = f.chat().await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&refused_chat, ChatTurnState::Completed)
        .await;

    f.fake
        .script_submit(SubmitReply::Reject("harness busy".to_owned()));
    f.chats
        .send(&refused_chat, "queued follow-up", SendMode::Auto)
        .await
        .unwrap();
    settle().await;

    let with_queue = f.chats.list_attention().unwrap();
    let refused_row = with_queue
        .active
        .iter()
        .find(|row| row.id == refused_chat)
        .unwrap();
    assert_eq!(refused_row.status.rank, Rank::Failed);
    assert_eq!(
        refused_row.status.detail.as_deref(),
        Some("The harness did not accept the message, so it is back in the queue: harness busy")
    );

    let queued_id = f.core().chat_queue(&refused_chat).unwrap()[0].id.clone();
    f.chats
        .remove_queued(&refused_chat, &queued_id)
        .await
        .unwrap();
    let empty_queue = f.chats.list_attention().unwrap();
    let emptied_row = empty_queue
        .active
        .iter()
        .find(|row| row.id == refused_chat)
        .unwrap();
    assert_eq!(emptied_row.status.rank, Rank::Failed);
    assert_eq!(
        emptied_row.status.detail.as_deref(),
        Some("The harness did not accept the message: harness busy")
    );

    // Failed turn reports past problem until check_again records checked_turn.
    let failed_turn_chat = f.chat().await;
    f.emit(failed_turn("turn-2", failure(ProblemKind::LoginRequired)))
        .await;
    f.wait_for_turn(&failed_turn_chat, ChatTurnState::Failed)
        .await;
    let before_check = f.chats.list_attention().unwrap();
    let failed_row = before_check
        .active
        .iter()
        .find(|row| row.id == failed_turn_chat)
        .unwrap();
    assert_eq!(failed_row.problem, Some(ChatProblemKind::NotSignedIn));
    assert!(failed_row.problem_past);

    f.fake.set_inspection(Inspection::Installed {
        executable: PathBuf::from("harness"),
        version: Some("1.0".to_owned()),
        login: LoginState::SignedIn,
        capabilities: Capabilities {
            steering: Capability::Unknown {
                reason: String::new(),
            },
        },
    });
    f.chats.check_again(&failed_turn_chat).await.unwrap();
    settle().await;
    let after_check = f.chats.list_attention().unwrap();
    let cleared_row = after_check
        .active
        .iter()
        .find(|row| row.id == failed_turn_chat)
        .unwrap();
    assert_eq!(cleared_row.problem, None);
}

#[tokio::test(start_paused = true)]
async fn discarding_one_of_two_uncertain_steers_keeps_the_other_offered_live_and_reopened() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    for (n, text) in ["one", "two"].into_iter().enumerate() {
        f.fake.script_submit(SubmitReply::Timeout);
        f.chats.send(&id, text, SendMode::Auto).await.unwrap();
        wait_until("Steer was written", || f.submitted().len() == n + 2).await;
        settle().await;
    }
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: vec![],
    })
    .await;
    let waiting = || {
        messages(&f.core(), &id)
            .unwrap()
            .into_iter()
            .filter(|m| m.awaits_decision())
            .map(|m| m.id)
            .collect::<Vec<_>>()
    };
    wait_until("both messages need decisions", || waiting().len() == 2).await;
    let (before, seen) = f.open(&id).await;
    let first = before
        .snapshot
        .chat
        .problem
        .as_ref()
        .unwrap()
        .message_id
        .clone()
        .unwrap();
    let other = waiting().into_iter().find(|v| v != &first).unwrap();
    f.chats
        .resolve_uncertain(&id, &first, UncertainDecision::Discard)
        .await
        .unwrap();
    wait_until("the open view gets the discard", || {
        let updates = seen.lock().unwrap();
        updates
            .iter()
            .any(|c| c["kind"] == "chat" && c["chat"]["problem"]["message_id"] != json!(first))
            || updates.iter().any(|c| c["kind"] == "resync")
    })
    .await;
    settle().await;
    let changes = seen.lock().unwrap().clone();
    let live = changes
        .iter()
        .rev()
        .find(|c| c["kind"] == "chat")
        .map(|c| c["chat"]["problem"]["message_id"].clone());
    let resync = changes.iter().any(|c| c["kind"] == "resync");
    let (after, _) = f.open(&id).await;
    let reopened = after
        .snapshot
        .chat
        .problem
        .as_ref()
        .and_then(|p| p.message_id.as_ref());
    assert_eq!(waiting(), std::slice::from_ref(&other));
    assert_eq!(f.submitted(), ["first", "one", "two"]);
    assert_eq!(reopened, Some(&other));
    assert!(
        live == Some(json!(other)) || resync,
        "the open Chat must still offer the other decision"
    );
    // Sending the remaining one again submits only that message, once, and clears the prompt.
    let other_text = messages(&f.core(), &id)
        .unwrap()
        .into_iter()
        .find(|m| m.id == other)
        .unwrap()
        .text;
    f.chats
        .resolve_uncertain(&id, &first, UncertainDecision::Resend)
        .await
        .expect_err("a settled message cannot be decided again");
    f.chats
        .resolve_uncertain(&id, &other, UncertainDecision::Resend)
        .await
        .unwrap();
    wait_until("only the chosen message is sent again", || {
        f.submitted().len() == 4
    })
    .await;
    settle().await;
    assert_eq!(f.submitted(), ["first", "one", "two", other_text.as_str()]);
    assert!(waiting().is_empty());
    let (done, _) = f.open(&id).await;
    assert!(done.snapshot.chat.problem.is_none());
}

#[tokio::test(start_paused = true)]
async fn follow_up_sent_while_a_setting_is_pending_queues_once_when_the_turn_starts() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    f.emit(EventKind::SettingsState(HarnessSettings {
        permission: f.fake.permission_before_session(None, Some("full")),
        ..HarnessSettings::default()
    }))
    .await;
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Completed,
        submissions: vec![],
    })
    .await;
    f.wait_for_turn(&id, ChatTurnState::Completed).await;
    let answer = f.fake.hold_next_setting();
    f.chats
        .change_setting(&id, SettingKey::Permission, "ask")
        .await
        .unwrap();
    wait_until("setting is in flight", || {
        f.fake
            .written()
            .iter()
            .any(|w| matches!(w, Written::Setting(_)))
    })
    .await;
    f.chats.send(&id, "second", SendMode::Auto).await.unwrap();
    settle().await;

    // What both composers see: the host reports idle and the saved message is still
    // sending, so the composer treats the Turn as starting and queues.
    let (opened, _) = f.open(&id).await;
    let state = &opened.snapshot.chat;
    assert_eq!(state.activity, "idle");
    assert!(state.problem.is_none() && state.has_composer);
    assert_eq!(user_deliveries(&opened).last(), Some(&"sending"));
    assert_eq!(f.submitted(), ["first"]);

    // The Turn starts before the composer's command reaches the host.
    answer.send(SettingOutcome::Applied).unwrap();
    f.wait_for_turn(&id, ChatTurnState::Active).await;
    let file = AttachmentInput {
        name: "notes.txt".to_owned(),
        data_url: "data:text/plain;base64,bm90ZXM=".to_owned(),
    };
    f.chats
        .send_linking_to(
            &id,
            "Follow-up",
            SendMode::Queue,
            &[],
            vec![file],
            None,
            None,
            &[],
        )
        .await
        .unwrap();
    settle().await;
    let queued = f.core().chat_queue(&id).unwrap();
    assert_eq!(
        queued.iter().filter(|m| m.text == "Follow-up").count(),
        1,
        "the follow-up waits in the queue exactly once"
    );
    let follow_up = queued.iter().find(|m| m.text == "Follow-up").unwrap();
    assert_eq!(
        follow_up.attachments.len(),
        1,
        "with exactly one copy of its file"
    );
    assert_eq!(follow_up.attachments[0].name, "notes.txt");
    let bytes = f
        .core()
        .chat_message_attachment_contents(&id, &follow_up.id)
        .unwrap();
    assert_eq!(bytes.len(), 1);
    assert_eq!(bytes[0].bytes(), b"notes");
    let steered = f.fake.written().iter().any(|w| {
        matches!(w, Written::Submit(s)
            if s.text == "Follow-up" && matches!(s.kind, ticketd_chat_host::SubmissionKind::Steer { .. }))
    });
    assert!(!steered, "nothing entered the running Turn");
    assert_eq!(f.submitted(), ["first", "second"]);
}

#[tokio::test(start_paused = true)]
async fn a_first_message_starts_the_agents_home_chat_and_sends_its_profile() {
    let f = Fixture::new().await;
    let agent = f
        .core()
        .create_agent(ticketd_core::AgentChanges {
            name: Some("Reviewer".into()),
            instructions: Some("Look for gaps.".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let start = |replaces: Option<&str>| {
        Some(AgentHomeStart {
            agent_id: agent.id.clone(),
            replaces: replaces.map(str::to_owned),
            excluded: Vec::new(),
        })
    };
    let first = NewChatInput {
        home: start(None),
        ..f.input("Check the retry design")
    };

    let created = f.chats.create(first.clone()).await.unwrap();
    // A retry of the same request finds the same Home.
    assert_eq!(
        f.chats.create(first).await.unwrap().chat_id,
        created.chat_id
    );
    settle().await;

    let home = f.core().agent_home(&agent.id).unwrap();
    assert_eq!(home.chat_id.as_deref(), Some(created.chat_id.as_str()));
    let sent = f.fake.written();
    assert!(
        format!("{sent:?}").contains("Agent instructions:\\nLook for gaps."),
        "{sent:?}"
    );

    // A second Home needs to name the one it follows.
    let stale = NewChatInput {
        home: start(None),
        ..f.input("Again")
    };
    assert!(f.chats.create(stale).await.is_err());
    let successor = NewChatInput {
        home: start(Some(&created.chat_id)),
        ..f.input("Again")
    };
    let next = f.chats.create(successor).await.unwrap().chat_id;
    let home = f.core().agent_home(&agent.id).unwrap();
    assert_eq!(home.chat_id.as_deref(), Some(next.as_str()));
    assert_eq!(home.earlier_chat_ids, [created.chat_id]);
}

#[tokio::test(start_paused = true)]
async fn a_memory_skipped_for_a_home_chats_first_message_is_not_sent() {
    let f = Fixture::new().await;
    let agent = f
        .core()
        .create_agent(ticketd_core::AgentChanges {
            name: Some("Reviewer".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let memory = f
        .core()
        .save_agent_memory(
            &agent.id,
            ticketd_core::NewAgentMemory {
                text: "Retry design needs a budget.".into(),
                scope: ticketd_core::MemoryScope::AllProjects,
                source: None,
            },
        )
        .unwrap();

    f.chats
        .create(NewChatInput {
            home: Some(AgentHomeStart {
                agent_id: agent.id,
                replaces: None,
                excluded: vec![format!("memory:{}", memory.id)],
            }),
            ..f.input("Check the retry design")
        })
        .await
        .unwrap();
    settle().await;

    let sent = format!("{:?}", f.fake.written());
    assert!(sent.contains("Check the retry design"), "{sent}");
    assert!(!sent.contains("needs a budget"), "{sent}");
}

#[tokio::test(start_paused = true)]
async fn a_question_with_one_choice_also_takes_written_words() {
    let f = Fixture::new().await;
    let id = f.chats.create(f.input("Plan")).await.unwrap().chat_id;
    settle().await;
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("one"),
        turn: Some(turn()),
        owner: None,
        item: None,
        kind: InteractionKind::Question {
            questions: vec![ticketd_chat_host::Question {
                id: "where".to_owned(),
                prompt: "Where?".to_owned(),
                options: vec![choice("Here", None), choice("There", None)],
                multi_select: false,
            }],
        },
        detail: None,
    }))
    .await;
    let (opened, _seen) = f.open(&id).await;
    let item = opened
        .snapshot
        .items
        .iter()
        .find(|item| matches!(item, Item::Request { .. }))
        .unwrap();
    let item = serde_json::to_value(item).unwrap();
    assert_eq!(item["free_text"], true);
    assert_eq!(item["options"][1]["id"], "There");
}

#[tokio::test(start_paused = true)]
async fn a_question_in_parts_is_answered_part_by_part() {
    let f = Fixture::new().await;
    let id = f.chats.create(f.input("Plan")).await.unwrap().chat_id;
    settle().await;
    let part = |name: &str, options: &[&str], multi_select| ticketd_chat_host::Question {
        id: name.to_owned(),
        prompt: format!("{name}?"),
        options: options
            .iter()
            .map(|&option| choice(option, (option == "A").then_some("The first")))
            .collect(),
        multi_select,
    };
    f.emit(EventKind::InteractionRequested(InteractionRequest {
        request: NativeRequestId::new("parts"),
        turn: Some(turn()),
        owner: None,
        item: None,
        kind: InteractionKind::Question {
            questions: vec![
                part("where", &["Here", "There"], false),
                part("show", &["A", "B"], true),
            ],
        },
        detail: None,
    }))
    .await;
    let (opened, _seen) = f.open(&id).await;
    let item = opened
        .snapshot
        .items
        .iter()
        .find(|item| matches!(item, Item::Request { .. }))
        .unwrap();
    let item = serde_json::to_value(item).unwrap();
    assert_eq!(item["free_text"], false);
    assert_eq!(item["options"], json!([]));
    assert_eq!(
        item["parts"][1],
        json!({"id": "show", "prompt": "show?", "multi_select": true,
            "options": [{"id": "A", "label": "A", "description": "The first"},
                {"id": "B", "label": "B"}]})
    );
    let request_id = item["id"].as_str().unwrap().to_owned();

    let parts = |answers: &[(&str, &[&str])]| -> Answer {
        serde_json::from_value(json!({
            "answers": answers
                .iter()
                .map(|(id, values)| json!({"question_id": id, "values": values}))
                .collect::<Vec<_>>()
        }))
        .unwrap()
    };
    let refused: [&[(&str, &[&str])]; 6] = [
        &[("where", &["Here"])],
        &[("where", &["Here"]), ("why", &["A"])],
        &[("where", &["Here"]), ("where", &["There"])],
        &[("where", &["Here", "There"]), ("show", &["A"])],
        &[("where", &["Here"]), ("show", &[])],
        &[("where", &["  "]), ("show", &["A"])],
    ];
    for answers in refused {
        let outcome = f.chats.answer(&id, &request_id, parts(answers)).await;
        assert_eq!(outcome.unwrap_err().code, "failed", "{answers:?}");
    }
    let text = Answer::Text {
        text: "Both".to_owned(),
    };
    let outcome = f.chats.answer(&id, &request_id, text).await;
    assert_eq!(outcome.unwrap_err().code, "failed");
    assert_eq!(f.fake.respond_calls(), 0);

    // A written answer may stand beside the choices of a part that allows several.
    let full = parts(&[("show", &["A", "Something else"]), ("where", &["Here"])]);
    f.chats.answer(&id, &request_id, full).await.unwrap();
    settle().await;
    let Some(Written::Respond(sent)) = f.fake.written().pop() else {
        panic!("the answer reaches the harness");
    };
    let answer = |id: &str, values: &[&str]| QuestionAnswer {
        question_id: id.to_owned(),
        values: values.iter().map(|&value| value.to_owned()).collect(),
    };
    assert_eq!(
        sent.answer,
        InteractionAnswer::Answers(vec![
            answer("where", &["Here"]),
            answer("show", &["A", "Something else"]),
        ])
    );
}

fn choice(label: &str, description: Option<&str>) -> ticketd_chat_host::QuestionOption {
    ticketd_chat_host::QuestionOption {
        label: label.to_owned(),
        description: description.map(str::to_owned),
    }
}

#[tokio::test]
async fn branch_from_message_copies_setup_links_and_attachments_without_copying_history() {
    let f = Fixture::new().await;
    let ticket = f.core().create_ticket("Retry policy").unwrap();
    let mut first_input = f.input("First message");
    first_input.links = vec![LinkRef {
        kind: LinkKind::Ticket,
        id: ticket.id.clone(),
    }];
    let source_id = f.chats.create(first_input).await.unwrap().chat_id;
    // The Chat runs its own turns to their end: the fake has one live session, so a
    // source still opening its own would take the branch's away.
    f.fake.wait_for_submissions(1).await;
    wait_for_turn(&f.core(), &source_id, ChatTurnState::Active).await;
    f.emit(EventKind::MessageCompleted {
        turn: NativeTurnId::new("turn-1"),
        item: NativeItemId::new("reply-1"),
        text: "First answer".to_owned(),
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-1"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    wait_for_turn(&f.core(), &source_id, ChatTurnState::Completed).await;
    let u1 = f
        .core()
        .chat_snapshot(&source_id, 20)
        .unwrap()
        .items
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(msg) if msg.role == ChatRole::User => Some(msg),
            _ => None,
        })
        .unwrap();
    let u1_id = u1.id.clone();
    let att_data = "data:text/plain;base64,aGVsbG8=";
    f.chats
        .send_linking_to(
            &source_id,
            "Second message",
            SendMode::Auto,
            &[],
            vec![AttachmentInput {
                name: "notes.txt".into(),
                data_url: att_data.into(),
            }],
            None,
            None,
            &[],
        )
        .await
        .unwrap();
    f.fake.wait_for_submissions(2).await;
    wait_for_turn(&f.core(), &source_id, ChatTurnState::Active).await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    wait_for_turn(&f.core(), &source_id, ChatTurnState::Completed).await;
    let u2 = f
        .core()
        .chat_snapshot(&source_id, 20)
        .unwrap()
        .items
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(msg) if msg.text == "Second message" => Some(msg),
            _ => None,
        })
        .unwrap();
    let kept_att_id = u2.attachments[0].id.clone();
    f.core()
        .record_chat_session(
            &source_id,
            "codex-source-sess",
            ticketd_core::ChatSessionOrigin::New,
        )
        .unwrap();
    f.core()
        .set_chat_effective_settings(
            &source_id,
            r#"{"model":"gpt-5","reasoningEffort":"medium","reopen_with":{"permission":"own"}}"#,
        )
        .unwrap();

    // 1. Fork failure creates NO broken Chat and leaves the source Chat untouched.
    let before_count = f.core().list_chats(ChatListFilter::Active).unwrap().len();
    let targets = f.core().chat_branch_targets(&source_id).unwrap();
    assert!(targets.contains_key(&u2.id), "targets={targets:?}");
    f.fake.fail_next_open(failure(ProblemKind::Other));
    let fail = f
        .chats
        .branch_from_message(BranchChatInput {
            command_id: uuid::Uuid::new_v4().to_string(),
            source_chat_id: source_id.clone(),
            message_id: u2.id.clone(),
            message: "Second message edited".into(),
            links: Vec::new(),
            source_attachment_ids: vec![kept_att_id.clone()],
            attachments: Vec::new(),
            notes: Vec::new(),
            model: None,
            effort: Some("high".into()),
            permission: None,
        })
        .await;
    let err = fail.unwrap_err();
    assert!(
        !err.message.contains("can't be edited"),
        "expected fork error, got: {err:?}"
    );
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        before_count
    );

    // 2. Successful branch for T_2 forks inclusively at T_1 ("turn-1").
    let branched = f
        .chats
        .branch_from_message(BranchChatInput {
            command_id: uuid::Uuid::new_v4().to_string(),
            source_chat_id: source_id.clone(),
            message_id: u2.id.clone(),
            message: "Second message edited".into(),
            links: Vec::new(),
            source_attachment_ids: vec![kept_att_id],
            attachments: Vec::new(),
            notes: Vec::new(),
            model: None,
            effort: Some("high".into()),
            permission: None,
        })
        .await
        .unwrap();
    assert_eq!(branched.send_error, None);
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_submissions(3))
        .await
        .unwrap();
    assert!(f.submitted()[2].ends_with("Second message edited"));
    wait_until("the edited message leaves the queue", || {
        f.core().chat_queue(&branched.chat_id).unwrap().is_empty()
    })
    .await;
    let branch_open = f
        .fake
        .opens()
        .into_iter()
        .find(|open| {
            matches!(
                &open.session,
                ticketd_chat_host::SessionStart::Branch { session, up_to }
                    if session.0 == "codex-source-sess" && up_to == "turn-1"
            )
        })
        .expect("branch open recorded");
    assert_eq!(branch_open.settings.model.as_deref(), Some("gpt-5"));
    assert_eq!(branch_open.settings.effort.as_deref(), Some("high"));
    assert_eq!(branch_open.settings.permission.as_deref(), Some("own"));

    let (opened, _) = f.open(&branched.chat_id).await;
    let continued = opened
        .snapshot
        .chat
        .continued_from
        .expect("continued_from populated");
    assert_eq!(continued.chat_id, source_id);
    assert_eq!(continued.message_id, u2.id);
    assert_eq!(continued.retention, "active");
    assert!(continued.available);
    // Archiving the source keeps `available: true` and reports `retention: "archived"`.
    f.core().set_chat_archived(&source_id, true).unwrap();
    let (archived_opened, _) = f.open(&branched.chat_id).await;
    let archived_continued = archived_opened
        .snapshot
        .chat
        .continued_from
        .expect("continued_from populated for archived source");
    assert!(archived_continued.available);
    assert_eq!(archived_continued.retention, "archived");
    f.core().set_chat_archived(&source_id, false).unwrap();
    // Earlier messages are NOT copied.
    assert!(
        !opened
            .snapshot
            .items
            .iter()
            .any(|item| matches!(item, Item::Response { text, .. } if text == "First answer"))
    );
    // Kept attachment & BranchedFilesChanged note are present on the new Chat's first message.
    assert!(opened.snapshot.items.iter().any(|item| matches!(
        item,
        Item::User { text, attachments, note, .. }
            if text == "Second message edited"
                && attachments.len() == 1
                && attachments[0].name == "notes.txt"
                && note.as_ref().map(|n| n.kind) == Some(ticketd_core::ChatMessageNoteKind::BranchedFilesChanged)
    )));
    // Copied linked ticket.
    assert!(
        opened
            .snapshot
            .chat
            .links
            .iter()
            .any(|link| matches!(link, LinkedRecord::Ticket { id, .. } if id == &ticket.id))
    );

    // 3. Editing T_1 uses SessionStart::New without a fork call.
    let opens_before = f.fake.opens().len();
    let t1_branch = f
        .chats
        .branch_from_message(BranchChatInput {
            command_id: uuid::Uuid::new_v4().to_string(),
            source_chat_id: source_id.clone(),
            message_id: u1_id,
            message: "First message edited".into(),
            links: Vec::new(),
            source_attachment_ids: Vec::new(),
            attachments: Vec::new(),
            notes: Vec::new(),
            model: None,
            effort: None,
            permission: None,
        })
        .await
        .unwrap();
    settle().await;
    assert_eq!(t1_branch.send_error, None);
    let t1_chat = f.core().chat(&t1_branch.chat_id).unwrap();
    assert_eq!(
        t1_chat.continued_from_chat_id.as_deref(),
        Some(source_id.as_str())
    );
    assert_eq!(t1_chat.native_session_id, None);
    assert!(
        !f.fake.opens()[opens_before..]
            .iter()
            .any(|open| matches!(open.session, ticketd_chat_host::SessionStart::Branch { .. })),
        "T_1 edit must not fork"
    );
    assert_ne!(t1_branch.chat_id, source_id);
}

#[tokio::test(start_paused = true)]
async fn an_agent_on_another_app_answers_in_one_new_chat_that_continues_this_one() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let earlier = f.chat().await;
    let written = f.fake.written().len();
    let writer = f
        .core()
        .create_agent(ticketd_core::AgentChanges {
            name: Some("Writer".into()),
            instructions: Some("Write plainly.".into()),
            runs_with: Some(ticketd_core::RunsWith {
                harness: ticketd_core::AgentHarness::ClaudeCode,
                model: None,
            }),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let board = f.core().create_board("Spring").unwrap().id;
    f.core().set_chat_board(&earlier, &board).unwrap();
    let send = ContinueChatInput {
        command_id: uuid::Uuid::new_v4().to_string(),
        chat_id: earlier.clone(),
        agent_id: writer.id,
        message: "Word it for me".into(),
        links: Vec::new(),
        attachments: Vec::new(),
        excluded: Vec::new(),
        notes: Vec::new(),
    };

    let created = f.chats.continue_with(send.clone(), None).await.unwrap();
    settle().await;
    let again = f.chats.continue_with(send, None).await.unwrap();
    settle().await;

    assert_eq!(created.send_error, None);
    assert_eq!(again.chat_id, created.chat_id);
    assert_ne!(created.chat_id, earlier);
    let core = f.core();
    let (new, old) = (
        core.chat(&created.chat_id).unwrap(),
        core.chat(&earlier).unwrap(),
    );
    assert_eq!(new.harness, "claude-code");
    assert_eq!(new.execution_folder, old.execution_folder);
    assert_eq!(
        core.chat_board(&new.id).unwrap().map(|b| b.id),
        Some(board),
        "the new Chat stays beside the board"
    );
    let sent = format!("{:?}", claude.written());
    assert_eq!(sent.matches("Word it for me").count(), 1, "{sent}");
    assert!(sent.contains("Write plainly."), "{sent}");
    assert!(sent.contains("The person:"), "{sent}");
    assert_eq!(
        f.fake.written().len(),
        written,
        "the earlier Chat is only read"
    );
}

fn assigned_ticket(f: &Fixture) -> (ticketd_core::Ticket, String) {
    let mut workspace = f.core();
    let ticket = workspace.create_ticket("Interview the artist").unwrap();
    let agent = workspace
        .create_agent(ticketd_core::AgentChanges {
            name: Some("Folio".into()),
            instructions: Some("Write plainly.".into()),
            runs_with: Some(ticketd_core::RunsWith {
                harness: ticketd_core::AgentHarness::Codex,
                model: None,
            }),
            ..Default::default()
        })
        .unwrap()
        .agent;
    (ticket, agent.id)
}

fn start_input(ticket: &ticketd_core::Ticket, agent_id: &str) -> StartTicketInput {
    StartTicketInput {
        reference: ticket.reference.clone(),
        agent_id: agent_id.to_owned(),
    }
}

#[tokio::test(start_paused = true)]
async fn one_start_on_a_ticket_is_one_chat_of_the_agents() {
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let mut workspace = f.core();
    let blocker = workspace.create_ticket("Previous draft").unwrap();
    workspace
        .add_dependency(&blocker.reference, &ticket.reference, None)
        .unwrap();
    workspace
        .set_trashed(&blocker.reference, true, None)
        .unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::InReview),
                ..Default::default()
            },
        )
        .unwrap();
    let input = start_input(&ticket, &agent);

    // A double click, then another start while it works.
    let (first, again) = tokio::join!(
        f.chats.start_on_ticket(input.clone()),
        f.chats.start_on_ticket(input.clone())
    );
    wait_until(
        "the explicit review starts despite the trashed prerequisite",
        || !f.submitted().is_empty(),
    )
    .await;
    let first = first.unwrap();
    assert_eq!(first.send_error, None);
    assert_eq!(again.unwrap().chat_id, first.chat_id);
    f.wait_for_turn(&first.chat_id, ChatTurnState::Active).await;
    let later = f
        .chats
        .start_on_ticket(start_input(&ticket, &agent))
        .await
        .unwrap();
    assert_eq!(later.chat_id, first.chat_id);
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );
    let sent = f.submitted();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(f.fake.opens().len(), 1, "the first session is the Agent's");
    assert!(
        sent[0].contains(&format!(
            "Work on {}: Interview the artist",
            ticket.reference
        )),
        "{sent:?}"
    );
    wait_until("the first Turn appears on the ticket", || {
        !f.chats.ticket_agents(&ticket.id).unwrap().is_empty()
    })
    .await;
    let working = f.chats.ticket_agents(&ticket.id).unwrap();
    assert_eq!(working[0].started_agent_id.as_deref(), Some(agent.as_str()));

    // Later words are the Agent's too, with its instructions.
    f.end_turn().await;
    f.chats
        .send(&first.chat_id, "Shorter", SendMode::Auto)
        .await
        .unwrap();
    wait_until("the follow-up reaches the agent", || {
        f.submitted().len() >= 2
    })
    .await;
    assert_eq!(f.submitted().len(), 2);
    assert_eq!(
        f.core()
            .chat_agents(&first.chat_id)
            .unwrap()
            .answering
            .unwrap()
            .name,
        "Folio"
    );
    let written = format!("{:?}", f.fake.written().last().unwrap());
    assert!(written.contains("Shorter"), "{written}");
    assert!(written.contains("Write plainly."), "{written}");
}

#[tokio::test(start_paused = true)]
async fn a_start_that_failed_is_tried_again_in_the_same_chat() {
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    f.fake.set_options(codex_options());
    f.core()
        .update_agent(
            &agent,
            ticketd_core::AgentChanges {
                runs_with: Some(ticketd_core::RunsWith {
                    harness: ticketd_core::AgentHarness::Codex,
                    model: Some("gpt-b".into()),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    f.fake.fail_next_open(failure(ProblemKind::QuotaExhausted));

    let refused = f
        .chats
        .start_on_ticket(start_input(&ticket, &agent))
        .await
        .unwrap_err();
    assert!(
        refused.message.contains("said by the harness"),
        "{refused:?}"
    );
    assert_eq!(f.submitted(), Vec::<String>::new());

    // The refusal can arrive before the failed start is put away, and the Chat counts
    // as working until then.
    let retried = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match f.chats.start_on_ticket(start_input(&ticket, &agent)).await {
                Err(busy) if busy.message.contains("the Chat is working") => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                started => break started,
            }
        }
    })
    .await
    .expect("the failed start is put away")
    .unwrap();
    settle().await;

    let chats = f.core().list_chats(ChatListFilter::Active).unwrap();
    assert_eq!(chats.len(), 1);
    assert_eq!(retried.chat_id, chats[0].id);
    assert_eq!(f.submitted().len(), 1);
    let opened = f.fake.opens().pop().unwrap();
    assert_eq!(opened.settings.model.as_deref(), Some("gpt-b"));

    // A Chat in Trash is never written to again.
    f.end_turn().await;
    f.core().set_chat_trashed(&retried.chat_id, true).unwrap();
    let fresh = f
        .chats
        .start_on_ticket(start_input(&ticket, &agent))
        .await
        .unwrap();
    assert_ne!(fresh.chat_id, retried.chat_id);
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_cannot_run_is_not_started() {
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let gone = f
        .core()
        .create_agent(ticketd_core::AgentChanges {
            name: Some("Claude only".into()),
            runs_with: Some(ticketd_core::RunsWith {
                harness: ticketd_core::AgentHarness::ClaudeCode,
                model: None,
            }),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;

    let refused = f
        .chats
        .start_on_ticket(start_input(&ticket, &gone))
        .await
        .unwrap_err();
    assert!(refused.message.contains("bridge is missing"), "{refused:?}");
    f.core().delete_automation_agent(&agent).unwrap();
    assert!(
        f.chats
            .start_on_ticket(start_input(&ticket, &agent))
            .await
            .is_err()
    );
    assert!(
        f.core()
            .list_chats(ChatListFilter::Active)
            .unwrap()
            .is_empty()
    );
}

fn today_start(
    f: &Fixture,
    target: ticketd_core::today::TodayTarget,
    note: Option<&str>,
    to: today::Recipient,
) -> TodayGiveInput {
    use ticketd_core::today::TodayAction;
    let ticketd_core::WriteResult::Today(added) = f
        .core()
        .write(
            None,
            ticketd_core::WriteRequest::Today {
                action: TodayAction::Add {
                    target,
                    note: note.map(str::to_owned),
                    day: None,
                    tomorrow: false,
                },
            },
        )
        .unwrap()
    else {
        panic!("expected a to-do")
    };
    TodayGiveInput {
        request_id: uuid::Uuid::new_v4(),
        row: Some(added.todo.id),
        earlier_chat: None,
        to,
        model: None,
        effort: None,
        permission: None,
    }
}

#[tokio::test(start_paused = true)]
async fn today_releases_a_delegation_stopped_before_the_agent_speaks() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let (_, agent) = assigned_ticket(&f);
    let input = today_start(
        &f,
        TodayTarget::Text {
            words: "Check the receipts".into(),
        },
        None,
        today::Recipient::Agent { id: agent },
    );
    let started = f.chats.give_today(input).await.unwrap();
    f.wait_for_turn(&started.chat_id, ChatTurnState::Active)
        .await;
    f.chats.stop(&started.chat_id).await.unwrap();
    f.emit(EventKind::TurnEnded {
        turn: turn(),
        outcome: TurnOutcome::Interrupted,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&started.chat_id, ChatTurnState::Interrupted)
        .await;
    let (overview, rows, trashed) = f.chats.overview_digest().unwrap();
    assert!(!rows.iter().any(|row| row.id == started.chat_id));
    assert_eq!(overview.needs_you, 0);
    f.chats.settle_today_delegations(&rows, &trashed);
    assert!(
        f.core()
            .today_todo_for_start(&started.row)
            .unwrap()
            .delegation
            .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn today_settles_a_delegated_answer_and_releases_it_when_the_chat_goes_to_trash() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let (_, agent) = assigned_ticket(&f);
    let input = today_start(
        &f,
        TodayTarget::Text {
            words: "Check the receipts".into(),
        },
        None,
        today::Recipient::Agent { id: agent },
    );
    let started = f.chats.give_today(input).await.unwrap();
    settle().await;
    f.end_turn().await;
    let (overview, rows, trashed) = f.chats.overview_digest().unwrap();
    assert!(
        rows.iter()
            .any(|chat| chat.id == started.chat_id && chat.today_answer.is_some())
    );
    assert_eq!(overview.tray_attention, Some(1));
    assert_eq!(overview.app_icon, 1);
    f.chats.settle_today_delegations(&rows, &trashed);
    f.chats.set_muted(&started.chat_id, true).await.unwrap();
    let overview = f.chats.overview().unwrap();
    assert_eq!(overview.tray_attention, Some(1));
    assert_eq!(overview.app_icon, 0);
    let row = f.core().today_todo_for_start(&started.row).unwrap();
    assert!(row.delegation.unwrap().answered);
    f.chats.settle_today_delegations(&rows, &trashed);
    assert_eq!(
        f.core()
            .today_todo_for_start(&started.row)
            .unwrap()
            .revision,
        row.revision
    );
    f.core().set_chat_trashed(&started.chat_id, true).unwrap();
    let (_, rows, trashed) = f.chats.overview_digest().unwrap();
    f.chats.settle_today_delegations(&rows, &trashed);
    assert!(
        f.core()
            .today_todo_for_start(&started.row)
            .unwrap()
            .delegation
            .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn today_preserves_the_reply_in_a_stale_closed_ticket_summary() {
    use ticketd_core::{
        Status, TicketPatch, WriteRequest,
        today::{TodayAction, TodayBucket, TodayTarget},
    };
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let input = today_start(
        &f,
        TodayTarget::ticket(&ticket.reference),
        None,
        today::Recipient::Agent { id: agent },
    );
    let started = f.chats.give_today(input).await.unwrap();
    settle().await;
    f.end_turn().await;
    let (overview, rows, trashed) = f.chats.overview_digest().unwrap();
    assert_eq!(overview.tray_attention, Some(1));
    f.chats.settle_today_delegations(&rows, &trashed);
    let change_status = |status| {
        f.core()
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(status),
                    ..Default::default()
                },
            )
            .unwrap();
    };
    let answer = |rows: &[Summary]| {
        rows.iter()
            .find(|chat| chat.id == started.chat_id)
            .unwrap()
            .today_answer
            .as_ref()
            .map(|answer| answer.turn.clone())
    };

    change_status(Status::Done);
    let closed = f.chats.overview().unwrap();
    let stale = f.chats.list_attention().unwrap().active;
    assert_eq!(closed.tray_attention, Some(0));
    let stale_answer = answer(&stale);
    assert!(stale_answer.is_some());
    change_status(Status::Todo);
    let reopened = f.chats.overview().unwrap();
    let current = f.chats.list_attention().unwrap().active;
    assert_eq!(reopened.tray_attention, Some(1));
    assert_eq!(answer(&current), stale_answer);
    let today = f.core().today_day(chrono::Local::now()).unwrap();
    let set_tick = |day, undo| {
        f.core()
            .write(
                None,
                WriteRequest::Today {
                    action: TodayAction::Done {
                        row: started.row.clone(),
                        day: Some(TodayBucket::Date(day)),
                        undo,
                    },
                },
            )
            .unwrap();
    };

    change_status(Status::Done);
    let tomorrow = f
        .core()
        .today_day(chrono::Local::now() + chrono::TimeDelta::days(1))
        .unwrap();
    change_status(Status::Todo);
    let past = f.chats.overview().unwrap();
    let summaries = f.chats.list_attention().unwrap().active;
    assert_eq!(past.tray_attention, Some(0));
    assert!(answer(&summaries).is_none());

    set_tick(today, true);
    set_tick(tomorrow, false);
    change_status(Status::Done);
    let personally_ticked = f.chats.list_attention().unwrap().active;
    assert!(answer(&personally_ticked).is_none());
    change_status(Status::Todo);
    let personally_ticked = f.chats.list_attention().unwrap().active;
    assert!(answer(&personally_ticked).is_none());
    set_tick(tomorrow, true);
    let unticked = f.chats.list_attention().unwrap().active;
    assert_eq!(answer(&unticked), stale_answer);
    f.core()
        .write(
            None,
            WriteRequest::Today {
                action: TodayAction::Remove {
                    row: started.row.clone(),
                },
            },
        )
        .unwrap();
    let removed = f.chats.overview().unwrap();
    let summaries = f.chats.list_attention().unwrap().active;
    assert_eq!(removed.tray_attention, Some(0));
    assert!(answer(&summaries).is_none());
}

#[tokio::test(start_paused = true)]
async fn today_hides_a_detached_answer_while_its_todo_ticket_is_closed() {
    use ticketd_core::{ChatLink, ChatLinkKind, Status, TicketPatch, today::TodayTarget};
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let input = today_start(
        &f,
        TodayTarget::ticket(&ticket.reference),
        None,
        today::Recipient::Agent { id: agent },
    );
    let started = f.chats.give_today(input).await.unwrap();
    settle().await;
    f.end_turn().await;
    let status = |status| {
        f.core()
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(status),
                    ..Default::default()
                },
            )
            .unwrap();
    };
    status(Status::Done);
    f.core()
        .set_chat_link(
            &started.chat_id,
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: ticket.id.clone(),
            },
            false,
        )
        .unwrap();
    let stale = f.chats.list_attention().unwrap().active.remove(0);
    assert!(stale.tickets.is_empty() && stale.first_ticket.is_none());
    assert_eq!(stale.today_todo_id.as_deref(), Some(started.row.as_str()));
    assert!(stale.today_answer.is_some());
    assert_eq!(
        f.chats
            .inbox_overview(std::slice::from_ref(&stale))
            .unwrap()
            .tray_attention,
        Some(0),
    );
    status(Status::Todo);
    assert_eq!(
        f.chats.inbox_overview(&[stale]).unwrap().tray_attention,
        Some(1),
    );
}

#[tokio::test(start_paused = true)]
async fn inbox_badges_replace_an_overlapping_review_with_each_waiting_agent() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let mut workspace = f.core();
    workspace.act_from_command_line().unwrap();
    let ticket = workspace.create_ticket("Review the proof").unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::InReview),
                editing_agent: Some("Proofreader".into()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .set_reminder(&ticket.reference, Some("2020-01-01T00:00:00Z"))
        .unwrap();
    workspace.deliver_due_reminders().unwrap();
    assert_eq!(today::inbox_badges(&workspace, &[]).unwrap(), (1, 1));

    let (_, rows, _) = f.chats.overview_digest().unwrap();
    let mut question = rows.into_iter().find(|row| row.id == id).unwrap();
    question.status.rank = Rank::Question;
    question.first_ticket = Some(ticket.reference);
    question.muted = true;
    let mut approval = question.clone();
    approval.id = "other-agent".into();
    approval.status.rank = Rank::Approval;
    approval.muted = false;
    assert_eq!(
        today::inbox_badges(&workspace, &[question, approval]).unwrap(),
        (2, 1)
    );
}

/// A planning Chat asks the person only for an approval, and for a handoff that waits
/// for them.
#[tokio::test(start_paused = true)]
async fn a_planning_chat_is_counted_when_its_handoff_waits_for_the_person() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let workspace = f.core();
    let (_, rows, _) = f.chats.overview_digest().unwrap();
    let mut row = rows.into_iter().find(|row| row.id == id).unwrap();
    row.planning = true;
    row.status.rank = Rank::Question;
    row.muted = false;
    let counted = |row: &chat_view::Summary| {
        let rows = std::slice::from_ref(row);
        (
            today::inbox_badges(&workspace, rows).unwrap(),
            overview_of(rows).needs_you,
        )
    };
    assert_eq!(counted(&row), ((0, 0), 0));
    row.handoff_waits = true;
    assert_eq!(counted(&row), ((1, 1), 1));
}

#[tokio::test(start_paused = true)]
async fn today_refuses_to_send_when_a_ticket_gets_blocked_while_the_app_opens() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let input = today_start(
        &f,
        TodayTarget::ticket(&ticket.reference),
        None,
        today::Recipient::Agent { id: agent },
    );
    let opening = f.fake.hold_next_open();
    let chats = Arc::clone(&f.chats);
    let started = tokio::spawn(async move { chats.give_today(input).await });
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_open_attempts(1))
        .await
        .expect("the app is opening");
    let blocker = f.core().create_ticket("Approve release").unwrap();
    f.core()
        .add_dependency(&blocker.reference, &ticket.reference, None)
        .unwrap();
    opening.send(()).unwrap();
    assert!(
        started
            .await
            .unwrap()
            .unwrap_err()
            .message
            .contains("blocker")
    );
    assert!(f.submitted().is_empty());
}

#[tokio::test(start_paused = true)]
async fn upcoming_delegation_moves_only_after_a_chat_reply() {
    use ticketd_core::today::{TodayAction, TodayBucket, TodayTarget};
    let f = Fixture::new().await;
    let input = today_start(
        &f,
        TodayTarget::Text {
            words: "Prepare the gallery".into(),
        },
        None,
        today::Recipient::App { id: "codex".into() },
    );
    let row = input.row.clone().unwrap();
    let day = f.core().today_day(chrono::Local::now()).unwrap();
    let tomorrow = TodayBucket::Date(day.succ_opt().unwrap());
    f.core()
        .write(
            None,
            ticketd_core::WriteRequest::Today {
                action: TodayAction::Change {
                    row: row.clone(),
                    words: None,
                    note: None,
                    day: Some(tomorrow),
                    tomorrow: false,
                    before: None,
                    after: None,
                },
            },
        )
        .unwrap();
    let started = f.chats.give_today(input).await.unwrap();
    settle().await;
    assert_eq!(
        f.core().today_todo_for_start(&row).unwrap().bucket,
        tomorrow
    );
    f.end_turn().await;
    assert!(matches!(
        f.chats.today_start_status(&started.chat_id).unwrap(),
        today::TodayStartStatus::Started
    ));
    assert_eq!(
        f.core().today_todo_for_start(&row).unwrap().bucket,
        TodayBucket::Date(day)
    );
    let rescheduled = TodayBucket::Date(day.succ_opt().unwrap().succ_opt().unwrap());
    f.core()
        .write(
            None,
            ticketd_core::WriteRequest::Today {
                action: TodayAction::Change {
                    row: row.clone(),
                    words: None,
                    note: None,
                    day: Some(rescheduled),
                    tomorrow: false,
                    before: None,
                    after: None,
                },
            },
        )
        .unwrap();
    f.core()
        .today_day(
            day.succ_opt()
                .unwrap()
                .and_hms_opt(8, 0, 0)
                .unwrap()
                .and_local_timezone(chrono::Local)
                .single()
                .unwrap(),
        )
        .unwrap();
    assert!(matches!(
        f.chats.today_start_status(&started.chat_id).unwrap(),
        today::TodayStartStatus::Started
    ));
    assert_eq!(
        f.core().today_todo_for_start(&row).unwrap().bucket,
        rescheduled
    );
}

#[tokio::test(start_paused = true)]
async fn today_does_not_retry_a_saved_start_with_an_outdated_note() {
    use ticketd_core::today::{TodayAction, TodayTarget};
    let f = Fixture::new().await;
    let input = today_start(
        &f,
        TodayTarget::Text {
            words: "Check the receipts".into(),
        },
        Some("Old details"),
        today::Recipient::App { id: "codex".into() },
    );
    f.fake.fail_next_open(failure(ProblemKind::QuotaExhausted));
    assert!(f.chats.give_today(input.clone()).await.is_err());
    f.core()
        .write(
            None,
            ticketd_core::WriteRequest::Today {
                action: TodayAction::Change {
                    row: input.row.clone().unwrap(),
                    words: None,
                    note: Some("New details".into()),
                    day: None,
                    tomorrow: false,
                    before: None,
                    after: None,
                },
            },
        )
        .unwrap();
    let refused = f.chats.give_today(input).await.unwrap_err();
    assert!(refused.message.contains("changed"), "{refused:?}");
    assert!(f.submitted().is_empty());
}

#[tokio::test(start_paused = true)]
async fn today_pending_suggestion_cannot_be_replayed_after_skip() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let source = f.chat().await;
    let before = f.submitted().len();
    let input = today_start(
        &f,
        TodayTarget::Text {
            words: "Check the stock".into(),
        },
        None,
        today::Recipient::App { id: "codex".into() },
    );
    f.core()
        .request_planning_give(
            &source,
            None,
            input.request_id,
            input.row.as_deref().unwrap(),
            "codex",
        )
        .unwrap();
    f.fake.fail_next_open(failure(ProblemKind::QuotaExhausted));
    assert!(f.chats.give_today(input.clone()).await.is_err());
    assert!(
        f.core()
            .today_chat_start(input.request_id)
            .unwrap()
            .is_some()
    );
    f.core()
        .decide_day_suggestion(&input.request_id.to_string(), false)
        .unwrap();
    let refused = f.chats.give_today(input).await.unwrap_err();
    assert!(refused.message.contains("suggestion"));
    assert_eq!(f.submitted().len(), before);
}

#[tokio::test(start_paused = true)]
async fn today_suggestion_retry_cannot_send_after_its_source_is_deleted() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let source_chat = || {
        f.core()
            .create_chat(
                None,
                ticketd_core::NewChat {
                    harness: "codex".into(),
                    execution_folder: f.dir.path().to_string_lossy().into_owned(),
                    title: None,
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id
    };
    let source = source_chat();
    let input = today_start(
        &f,
        TodayTarget::Text {
            words: "Check the receipts".into(),
        },
        None,
        today::Recipient::App { id: "codex".into() },
    );
    f.fake.fail_next_open(failure(ProblemKind::QuotaExhausted));
    assert!(f.chats.give_today(input.clone()).await.is_err());

    let approval = TodayGiveInput {
        request_id: uuid::Uuid::new_v4(),
        ..input.clone()
    };
    f.core()
        .request_planning_give(
            &source,
            None,
            approval.request_id,
            approval.row.as_deref().unwrap(),
            "codex",
        )
        .unwrap();
    let opening = f.fake.hold_next_open();
    let chats = Arc::clone(&f.chats);
    let request = approval.clone();
    let started = tokio::spawn(async move { chats.give_today(request).await });
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_open_attempts(2))
        .await
        .expect("the retry reopens the app");
    let saved = f
        .core()
        .today_chat_start(approval.request_id)
        .unwrap()
        .unwrap();
    assert_eq!(saved.reuses_request, Some(input.request_id.to_string()));

    let connection = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    connection
        .execute_batch("PRAGMA foreign_keys = ON")
        .unwrap();
    // As in retention, remove Chat change entries before deleting the source.
    connection
        .execute("DELETE FROM chat_changes WHERE chat_id = ?1", [&source])
        .unwrap();
    connection
        .execute("DELETE FROM chats WHERE id = ?1", [&source])
        .unwrap();
    assert!(
        !f.core()
            .today_start_needs_approval(approval.request_id)
            .unwrap()
    );
    opening.send(()).unwrap();

    let refused = started.await.unwrap().unwrap_err();
    assert!(
        refused.message.contains("no longer authorized"),
        "{refused:?}"
    );
    assert!(f.submitted().is_empty());
    let retry_chat = f
        .core()
        .today_chat_start(input.request_id)
        .unwrap()
        .unwrap()
        .chat_id
        .unwrap();
    assert!(f.core().chat_queue(&retry_chat).unwrap().is_empty());

    let valid = TodayGiveInput {
        request_id: uuid::Uuid::new_v4(),
        ..approval
    };
    f.core()
        .request_planning_give(
            &source_chat(),
            None,
            valid.request_id,
            valid.row.as_deref().unwrap(),
            "codex",
        )
        .unwrap();
    let retried = f.chats.give_today(valid.clone()).await.unwrap();
    assert_eq!(retried.chat_id, retry_chat);
    f.wait_for_turn(&retry_chat, ChatTurnState::Active).await;
    let replayed = f.chats.give_today(valid).await.unwrap();
    assert_eq!(replayed.chat_id, retry_chat);
    assert_eq!(f.submitted().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn today_hands_off_after_a_reply_followed_by_failure_or_usage_limit() {
    use ticketd_core::today::TodayTarget;

    for ticket_backed in [false, true] {
        for problem in [ProblemKind::Other, ProblemKind::QuotaExhausted] {
            let f = Fixture::new().await;
            let (ticket, agent) = assigned_ticket(&f);
            let target = if ticket_backed {
                TodayTarget::ticket(&ticket.reference)
            } else {
                TodayTarget::Text {
                    words: "Check the receipts".into(),
                }
            };
            let started = f
                .chats
                .give_today(today_start(
                    &f,
                    target,
                    None,
                    today::Recipient::Agent { id: agent.clone() },
                ))
                .await
                .unwrap();
            f.wait_for_turn(&started.chat_id, ChatTurnState::Active)
                .await;
            f.emit(EventKind::TextDelta {
                turn: turn(),
                item: NativeItemId::new("first-words"),
                text: "I have the receipts.".into(),
            })
            .await;
            f.emit(failed_turn("turn-1", failure(problem))).await;
            f.wait_for_turn(&started.chat_id, ChatTurnState::Failed)
                .await;
            assert!(f.core().today_chat_rows().unwrap()[&started.chat_id].1);

            let next = TodayGiveInput {
                request_id: uuid::Uuid::new_v4(),
                row: None,
                earlier_chat: Some(started.chat_id.clone()),
                to: today::Recipient::App { id: "codex".into() },
                model: None,
                effort: None,
                permission: None,
            };
            let replacement = f.chats.give_today(next.clone()).await.unwrap();
            assert_eq!(replacement.row, started.row);
            assert_ne!(replacement.chat_id, started.chat_id);
            f.wait_for_turn(&replacement.chat_id, ChatTurnState::Active)
                .await;

            let conflict = TodayGiveInput {
                request_id: uuid::Uuid::new_v4(),
                to: today::Recipient::Agent { id: agent },
                ..next
            };
            assert!(f.chats.give_today(conflict).await.is_err());
            assert_eq!(f.submitted().len(), 2);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn today_saved_agent_assignment_and_retry_start_exactly_one_chat() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let input = today_start(
        &f,
        TodayTarget::ticket(&ticket.reference),
        None,
        today::Recipient::Agent { id: agent.clone() },
    );
    let before = f.core().workspace_event_head().unwrap();
    f.fake.fail_next_open(failure(ProblemKind::QuotaExhausted));
    let refused = f.chats.give_today(input.clone()).await.unwrap_err();
    assert!(
        refused.message.contains("said by the harness"),
        "{refused:?}"
    );
    assert!(f.chats.list(ChatListFilter::Active).unwrap().is_empty());
    assert!(f.submitted().is_empty());
    let hidden = f
        .core()
        .list_chats(ChatListFilter::Active)
        .unwrap()
        .pop()
        .unwrap();

    let retry = today::TodayGiveInput {
        request_id: uuid::Uuid::new_v4(),
        ..input.clone()
    };
    let started = f.chats.give_today(retry.clone()).await.unwrap();
    wait_until("the reused Chat submits its first message", || {
        !f.submitted().is_empty()
    })
    .await;
    let again = f.chats.give_today(input).await.unwrap();
    assert_eq!(hidden.id, started.chat_id);
    assert_eq!(again.chat_id, started.chat_id);
    assert_eq!(
        f.core().list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );
    let sent = f.submitted();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&format!(
        "Work on {}: Interview the artist",
        ticket.reference
    )));
    assert_eq!(
        f.core()
            .show_ticket(&ticket.reference)
            .unwrap()
            .assigned_agent
            .unwrap()
            .id,
        agent
    );
    assert!(
        f.core()
            .workspace_events_after(before, 10)
            .unwrap()
            .is_empty()
    );
    assert!(f.chats.list(ChatListFilter::Active).unwrap().is_empty());
    f.emit(EventKind::TextDelta {
        turn: turn(),
        item: NativeItemId::new("first-words"),
        text: "I have the interview notes.".into(),
    })
    .await;
    // Streamed text reaches list summaries when the host checkpoints it.
    wait_until("the first words make the Today Chat visible", || {
        f.chats
            .list(ChatListFilter::Active)
            .unwrap()
            .iter()
            .any(|chat| chat.id == started.chat_id)
    })
    .await;
    let visible = f.chats.list(ChatListFilter::Active).unwrap();
    let [chat] = visible.as_slice() else {
        panic!("expected only the retried Chat, got {visible:?}");
    };
    assert_eq!(chat.id, started.chat_id);
    assert_eq!(chat.today_todo_id.as_deref(), Some(started.row.as_str()));
    let replayed = f.chats.give_today(retry).await.unwrap();
    assert_eq!(replayed.chat_id, started.chat_id);
    assert_eq!(f.submitted().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn today_bare_app_preserves_assignment_and_sends_text_without_making_a_ticket() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    f.core()
        .assign_agent_to_start(&ticket.reference, &agent, None)
        .unwrap();
    let codex = today::Recipient::App { id: "codex".into() };
    let linked = today_start(
        &f,
        TodayTarget::ticket(&ticket.reference),
        None,
        codex.clone(),
    );
    f.chats.give_today(linked).await.unwrap();
    settle().await;
    f.end_turn().await;
    let text = today_start(
        &f,
        TodayTarget::Text {
            words: "Call the printer".into(),
        },
        Some("Ask for Ava"),
        codex,
    );
    let before_text = f.core().workspace_event_head().unwrap();
    let personal = f.chats.give_today(text).await.unwrap();
    wait_until("the personal Chat submits its words and note", || {
        f.submitted()
            .iter()
            .any(|sent| sent.contains("Call the printer\n\nAsk for Ava"))
    })
    .await;
    assert!(f.core().chat(&personal.chat_id).unwrap().links.is_empty());
    assert_eq!(
        f.core()
            .show_ticket(&ticket.reference)
            .unwrap()
            .assigned_agent
            .unwrap()
            .id,
        agent
    );
    assert!(
        f.core()
            .workspace_events_after(before_text, 10)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn today_chat_uses_a_scratch_folder_when_the_project_folder_is_missing() {
    use ticketd_core::today::TodayTarget;
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let folder = f.dir.path().join("missing");
    std::fs::create_dir(&folder).unwrap();
    let project = f
        .core()
        .create_project("Paper", &folder.to_string_lossy())
        .unwrap();
    f.core()
        .change_ticket(
            &ticket.reference,
            ticketd_core::TicketPatch {
                project_id: Some(Some(project.id)),
                ..Default::default()
            },
        )
        .unwrap();
    std::fs::remove_dir(folder).unwrap();
    let input = today_start(
        &f,
        TodayTarget::ticket(&ticket.reference),
        None,
        today::Recipient::Agent { id: agent },
    );
    let started = f.chats.give_today(input).await.unwrap();
    assert!(started.notice.unwrap().contains("scratch folder"));
    assert!(f.core().chat(&started.chat_id).unwrap().folder_managed);
}

#[tokio::test(start_paused = true)]
async fn today_second_agent_gets_its_own_git_worktree_or_a_warning_in_a_shared_folder() {
    use ticketd_core::today::TodayTarget;
    for git in [true, false] {
        let f = Fixture::new().await;
        let folder = f.dir.path().join("paper");
        if git {
            init_worktree_project(&folder);
        } else {
            std::fs::create_dir(&folder).unwrap();
        }
        let project = f
            .core()
            .create_project("Paper", &folder.to_string_lossy())
            .unwrap();
        let codex = today::Recipient::App { id: "codex".into() };
        let input = |title| {
            let ticket = f.core().create_ticket(title).unwrap();
            f.core()
                .change_ticket(
                    &ticket.reference,
                    ticketd_core::TicketPatch {
                        project_id: Some(Some(project.id.clone())),
                        ..Default::default()
                    },
                )
                .unwrap();
            today_start(
                &f,
                TodayTarget::ticket(ticket.reference),
                None,
                codex.clone(),
            )
        };
        let first = f.chats.give_today(input("First ticket")).await.unwrap();
        settle().await;
        assert_eq!(f.chats.live(&first.chat_id).activity, Activity::Working);
        let second = f.chats.give_today(input("Second ticket")).await.unwrap();
        settle().await;
        let original = f.core().chat(&first.chat_id).unwrap();
        let later = f.core().chat(&second.chat_id).unwrap();
        if git {
            assert_ne!(original.execution_folder, later.execution_folder);
            assert!(
                f.core()
                    .chat_worktree_id(&second.chat_id)
                    .unwrap()
                    .is_some()
            );
            assert_eq!(second.notice, Some("Starting in its own worktree"));
        } else {
            assert_eq!(original.execution_folder, later.execution_folder);
            assert!(second.notice.unwrap().contains("sharing this folder"));
        }
    }
}

#[tokio::test]
async fn ticket_commit_changes_are_bound_to_the_evidence_owner() {
    use std::{fs, process::Command};
    use ticketd_core::{EvidenceInput, EvidenceKind, TicketPatch};

    let fixture = Fixture::new().await;
    let folder = fixture.dir.path().join("commit-checkout");
    fs::create_dir(&folder).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&folder)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init"]);
    fs::write(folder.join("receipt.txt"), "committed version\n").unwrap();
    git(&["add", "receipt.txt"]);
    git(&["commit", "-m", "Evidence"]);
    let sha = git(&["rev-parse", "HEAD"]);
    fs::write(folder.join("receipt.txt"), "working copy\n").unwrap();

    let mut workspace = fixture.core();
    let project = workspace
        .create_project("Commit Project", &folder.to_string_lossy())
        .unwrap();
    let ticket = workspace.create_ticket("Open its commit").unwrap();
    let other = workspace.create_ticket("Unrelated ticket").unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                project_id: Some(Some(project.id)),
                ..Default::default()
            },
        )
        .unwrap();
    let evidence = workspace
        .add_evidence(
            &ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::Commit,
                name: "Receipt".into(),
                value: sha.trim().into(),
                editing_agent: None,
            },
        )
        .unwrap();
    let result = fixture
        .chats
        .ticket_commit_changes(&ticket.id, &evidence.id)
        .unwrap();
    let changes = serde_json::to_value(result).unwrap();
    let from_reference = fixture
        .chats
        .ticket_commit_changes(&ticket.reference, &evidence.id)
        .unwrap();
    assert_eq!(changes, serde_json::to_value(from_reference).unwrap());
    assert_eq!(
        changes["files"][0]["diffs"][0]["hunks"][0]["lines"],
        json!([
            {"kind":"add", "text":"committed version"},
        ])
    );
    assert!(
        fixture
            .chats
            .ticket_commit_changes(&other.id, &evidence.id)
            .is_err()
    );
}

#[tokio::test]
async fn turn_changes_comparison_keeps_large_text_and_reports_moves_and_pictures() {
    let fixture = Fixture::new().await;
    let folder = fixture.dir.path().join("changes-repo");
    std::fs::create_dir(&folder).unwrap();
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(&folder)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let bitmap = |color| {
        let mut bytes = [0_u8; 58];
        bytes[..2].copy_from_slice(b"BM");
        for (offset, value) in [
            (2, 58),
            (10, 54),
            (14, 40),
            (18, 1),
            (22, 1),
            (26, 1),
            (28, 24),
            (54, color),
        ] {
            bytes[offset] = value;
        }
        bytes
    };
    let write = |path: &str, bytes: &[u8]| std::fs::write(folder.join(path), bytes).unwrap();
    git(&["init"]);
    write("before.txt", b"Move this file intact.\n");
    write("deleted.txt", b"Remove this file.\n");
    write("logo.bmp", &bitmap(20));
    write("package-lock.json", b"{}\n");
    git(&["add", "."]);
    git(&["commit", "-m", "Baseline"]);
    std::fs::rename(folder.join("before.txt"), folder.join("after.txt")).unwrap();
    std::fs::remove_file(folder.join("deleted.txt")).unwrap();
    write("logo.bmp", &bitmap(70));
    write("package-lock.json", b"{\"lockfileVersion\": 3}\n");
    write("font.woff2", b"wOF2\0");
    std::fs::create_dir(folder.join("dist")).unwrap();
    write("dist/bundle.js", b"export {};\n");
    let large = (1..=10_000)
        .map(|line| format!("Row {line}\n"))
        .collect::<String>();
    write("large.txt", large.as_bytes());
    for number in 1..=41 {
        write(&format!("small-{number:02}.txt"), b"A small change.\n");
    }

    let mut input = fixture.input("Compare the files");
    input.folder = Some(folder.to_string_lossy().into_owned());
    let chat = fixture.chats.create(input).await.unwrap().chat_id;
    let result = fixture
        .chats
        .turn_changes(&chat, None, Some("uncommitted"))
        .unwrap();
    let json = serde_json::to_value(result).unwrap();
    let files = json["files"].as_array().unwrap();
    assert_eq!(files.len(), 48);
    assert_eq!(json["incomplete"], false);
    let file = |path: &str| files.iter().find(|record| record["path"] == path).unwrap();
    let moved = file("after.txt");
    assert_eq!(moved["from"], "before.txt");
    assert!(
        moved["paths"]
            .as_array()
            .unwrap()
            .contains(&json!("before.txt"))
    );
    assert_eq!(file("deleted.txt")["change"], "deleted");
    let pictures = &file("logo.bmp")["pictures"];
    let before = pictures["before"].as_str().unwrap();
    let after = pictures["after"].as_str().unwrap();
    assert!(before.starts_with("data:image/bmp;base64,"));
    assert!(after.starts_with("data:image/bmp;base64,"));
    assert_ne!(before, after);
    let lines = file("large.txt")["diffs"][0]["hunks"][0]["lines"]
        .as_array()
        .unwrap();
    assert_eq!(lines.len(), 10_000);
    assert_eq!(lines[9999]["text"], "Row 10000");
    assert_eq!(files[45]["fold_reason"], "generated");
    assert_eq!(files[46]["fold_reason"], "font");
    assert_eq!(files[47]["fold_reason"], "lock_file");
}

#[tokio::test]
async fn turn_changes_uses_recorded_edits_without_opening_paths() {
    use ticketd_core::{ChatObservation, ChatToolState};
    let fixture = Fixture::new().await;
    let chat = fixture.chat().await;
    fixture.wait_for_turn(&chat, ChatTurnState::Active).await;
    let other_chat = fixture.chat().await;
    let mut workspace = fixture.core();
    let turn = workspace.chat_latest_turn(&chat).unwrap().unwrap();
    let tool = |id: &str, input: serde_json::Value, state| ChatObservation::Tool {
        tool_id: id.to_owned(),
        turn_id: Some(turn.id.clone()),
        owner: ChatOwner::Main,
        name: "Step".to_owned(),
        input: input.to_string(),
        state,
        output: None,
    };
    let patch = |id, path, diff, state| {
        tool(
            id,
            json!({
                "type": "fileChange", "changes": [{"path": path, "kind": {"type": "update"}, "diff": diff}]
            }),
            state,
        )
    };
    std::fs::write(fixture.dir.path().join("file.txt"), "later work\n").unwrap();
    workspace
        .record_chat_observations(
            &chat,
            vec![
                patch(
                    "first",
                    "file.txt",
                    "@@ -1 +1 @@\n-before\n+one\n",
                    ChatToolState::Running,
                ),
                patch(
                    "first",
                    "file.txt",
                    "@@ -1 +1 @@\n-before\n+one\n",
                    ChatToolState::Completed,
                ),
                patch(
                    "second",
                    "file.txt",
                    "@@ -1 +1 @@\n-one\n+two\n",
                    ChatToolState::Completed,
                ),
                patch(
                    "third",
                    "file.txt",
                    "@@ -1 +1 @@\n-two\n+after\n",
                    ChatToolState::Completed,
                ),
                patch(
                    "failed",
                    "file.txt",
                    "@@ -1 +1 @@\n-after\n+refused\n",
                    ChatToolState::Failed,
                ),
                patch(
                    "outside",
                    "../missing-outside.txt",
                    "@@ -3 +3 @@\n-outside before\n+outside after\n",
                    ChatToolState::Completed,
                ),
                tool(
                    "check",
                    json!({"type": "commandExecution", "command": "npm test"}),
                    ChatToolState::Completed,
                ),
            ],
        )
        .unwrap();

    let result = fixture
        .chats
        .turn_changes(&chat, Some("third"), None)
        .unwrap();
    let changes = serde_json::to_value(result).unwrap();
    assert_eq!(changes["files"].as_array().unwrap().len(), 2);
    assert_eq!(
        changes["files"][0]["diffs"][0]["hunks"][0]["lines"],
        json!([
            {"kind": "remove", "text": "before"},
            {"kind": "add", "text": "after"},
        ])
    );
    assert_eq!(changes["files"][0]["incomplete"], false);
    assert_eq!(changes["files"][1]["path"], "../missing-outside.txt");
    assert_eq!(
        changes["files"][1]["diffs"][0]["hunks"][0]["lines"][1]["text"],
        "outside after"
    );
    assert_eq!(changes["commands"], json!(["npm test"]));
    assert_eq!(
        changes["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| choice["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["This Turn", "Whole Chat"]
    );
    let whole = fixture
        .chats
        .turn_changes(&chat, Some("third"), Some("chat"))
        .unwrap();
    assert_eq!(
        serde_json::to_value(whole).unwrap()["files"],
        changes["files"]
    );
    assert!(
        fixture
            .chats
            .turn_changes(&other_chat, Some("third"), None)
            .is_err()
    );

    workspace.record_chat_observations(&chat, vec![
        ChatObservation::TurnEnded {
            turn_id: turn.id.clone(), state: ChatTurnState::Completed, detail: None,
            problem: None, problem_resets_at: None, ending: None,
        },
        ChatObservation::TurnStarted {
            turn_id: "later-turn".into(), native_turn_id: None, origin: None,
            harness: None, native_session_id: None,
        },
        ChatObservation::Tool {
            tool_id: "later-edit".into(), turn_id: Some("later-turn".into()), owner: ChatOwner::Main,
            name: "Step".into(), input: json!({
                "type": "fileChange",
                "changes": [{"path": "./file.txt", "kind": {"type": "update"}, "diff": "@@ -1 +1 @@\n-after\n+newest\n"}]
            }).to_string(),
            state: ChatToolState::Completed, output: None,
        },
    ]).unwrap();
    let earlier = fixture
        .chats
        .turn_changes(&chat, Some("third"), None)
        .unwrap();
    let earlier = serde_json::to_value(earlier).unwrap();
    assert_eq!(earlier["files"][0]["changed_again"], true);
    assert_eq!(
        earlier["files"][1]["changed_again"],
        serde_json::Value::Null
    );
    let whole = fixture
        .chats
        .turn_changes(&chat, None, Some("chat"))
        .unwrap();
    assert_eq!(
        serde_json::to_value(whole).unwrap()["files"][0]["diffs"][0]["hunks"][0]["lines"],
        json!([
            {"kind": "remove", "text": "before"},
            {"kind": "add", "text": "newest"},
        ])
    );
}

/// Editing a message goes back to where it was answered: that Harness and account, without
/// the settings or picks of the Harness the Chat moved to.
#[tokio::test]
async fn editing_a_message_from_before_the_chat_moved_branches_on_that_turns_harness_and_account() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let source_id = f
        .chats
        .create(f.input("First message"))
        .await
        .unwrap()
        .chat_id;
    let sql = |statement: &str| {
        rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3"))
            .unwrap()
            .execute(statement, [&source_id])
            .unwrap();
    };
    f.fake.wait_for_submissions(1).await;
    f.wait_for_turn(&source_id, ChatTurnState::Active).await;
    sql(
        r#"UPDATE chats SET codex_account = '{"id":"0b0f5c2e-9d0a-4a47-9a43-2a6f0f3c7d11","name":"Work"}' WHERE id = ?1"#,
    );
    f.emit(EventKind::SessionIdentified {
        native_session: ticketd_chat_host::NativeSessionId::new("thread-work"),
    })
    .await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-1"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&source_id, ChatTurnState::Completed).await;
    f.chats
        .send_linking_to(
            &source_id,
            "Second message",
            SendMode::Auto,
            &[],
            Vec::new(),
            None,
            None,
            &[],
        )
        .await
        .unwrap();
    f.fake.wait_for_submissions(2).await;
    f.wait_for_turn(&source_id, ChatTurnState::Active).await;
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    f.wait_for_turn(&source_id, ChatTurnState::Completed).await;
    let second = f
        .core()
        .chat_snapshot(&source_id, 20)
        .unwrap()
        .items
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.text == "Second message" => Some(message),
            _ => None,
        })
        .unwrap();

    // The Chat moves to Claude Code and works there.
    sql("UPDATE chats SET harness = 'claude-code', codex_account = NULL WHERE id = ?1");
    f.core()
        .set_chat_effective_settings(
            &source_id,
            r#"{"model":"opus","reasoningEffort":"high","reopen_with":{"permission":"bypassPermissions"}}"#,
        )
        .unwrap();
    f.core()
        .record_chat_observations(
            &source_id,
            vec![ticketd_core::ChatObservation::TurnStarted {
                turn_id: "claude-turn".into(),
                native_turn_id: None,
                origin: None,
                harness: Some("claude-code".into()),
                native_session_id: Some("claude-session".into()),
            }],
        )
        .unwrap();

    let edit = || BranchChatInput {
        command_id: uuid::Uuid::new_v4().to_string(),
        source_chat_id: source_id.clone(),
        message_id: second.id.clone(),
        message: "Second message edited".into(),
        links: Vec::new(),
        source_attachment_ids: Vec::new(),
        attachments: Vec::new(),
        notes: Vec::new(),
        // The composer still shows what was picked for Claude Code.
        model: Some("opus".into()),
        effort: Some("high".into()),
        permission: Some("bypassPermissions".into()),
    };
    let branched = f.chats.branch_from_message(edit()).await.unwrap();

    let fork = f
        .fake
        .opens()
        .into_iter()
        .find(|open| matches!(open.session, ticketd_chat_host::SessionStart::Branch { .. }))
        .expect("Codex forked its own session");
    assert!(matches!(
        &fork.session,
        ticketd_chat_host::SessionStart::Branch { session, up_to }
            if session.0 == "thread-work" && up_to == "turn-1"
    ));
    assert_eq!(
        fork.codex_account.map(|account| account.name),
        Some("Work".to_owned())
    );
    assert_eq!(fork.settings.model, None);
    assert_eq!(fork.settings.effort, None);
    assert_eq!(fork.settings.permission.as_deref(), Some("own"));
    assert_eq!(fork.recorded_settings, None);
    assert!(claude.opens().is_empty());
    let chat = f.core().chat(&branched.chat_id).unwrap();
    assert_eq!(chat.harness, "codex");
    assert_eq!(
        chat.codex_account.map(|account| account.name),
        Some("Work".to_owned())
    );

    // The valid edit opens a fork and then opens the new Chat to submit its message.
    // Wait for that submission before counting opens for the stale edit.
    tokio::time::timeout(Duration::from_secs(10), f.fake.wait_for_submissions(3))
        .await
        .unwrap();
    assert!(f.submitted()[2].ends_with("Second message edited"));

    // A window with the earlier edit target can still send it after Codex returns
    // under the system login and reports the same native ID.
    let stale_edit = edit();
    sql("UPDATE chats SET harness = 'codex', codex_account = NULL WHERE id = ?1");
    f.core()
        .record_chat_session(
            &source_id,
            "thread-work",
            ticketd_core::ChatSessionOrigin::New,
        )
        .unwrap();
    let opened_before = f.fake.opens().len();
    let refusal = f.chats.branch_from_message(stale_edit).await.unwrap_err();
    assert_eq!(
        refusal.message,
        "This message can't be edited in a new Chat. Send a new message instead."
    );
    assert_eq!(f.fake.opens().len(), opened_before);
}

#[path = "chats_held_tests.rs"]
mod held;

#[path = "chats_harness_tests.rs"]
mod harness;

#[path = "chats_handover_history_tests.rs"]
mod handover_history;

#[path = "chats_replies_tests.rs"]
mod replies;

#[tokio::test(start_paused = true)]
async fn assign_and_start_explains_the_workflow_visit_even_with_open_blockers() {
    use ticketd_core::{Status, TicketPatch, TicketTagColor};
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let mut workspace = f.core();
    let step = workspace
        .add_workspace_status(
            "Agent check",
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Agent check")
        .and_then(|status| status.id)
        .unwrap();
    let done = workspace
        .add_workspace_status("Checked", Status::Done, TicketTagColor::Green, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Checked")
        .and_then(|status| status.id)
        .unwrap();
    let setup = serde_json::from_value(serde_json::json!({
        "changes": [{
            "kind": "save_step", "workflow": "00000000-0000-4000-8000-000000000001", "id": step,
            "entries": {
                "who": {"kind":"holder"},
                "says": "Compare the receipt with the report.",
                "outcomes": [{
                    "id": "398a7d4b-648d-482c-bdb0-3350e9cc5d38",
                    "name": "Passed", "to": {"kind":"step", "id":done}
                }]
            }
        }]
    }))
    .unwrap();
    workspace
        .change_setup("workflow-start-settings", &setup)
        .unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                project_status: Some(step),
                ..Default::default()
            },
        )
        .unwrap();
    let blocker = workspace.create_ticket("Earlier check").unwrap();
    workspace
        .add_dependency(&blocker.reference, &ticket.reference, None)
        .unwrap();
    drop(workspace);

    let input = start_input(&ticket, &agent);
    let started = f.chats.start_on_ticket(input.clone()).await.unwrap();
    f.wait_for_turn(&started.chat_id, ChatTurnState::Active)
        .await;
    let repeated = f.chats.start_on_ticket(input).await.unwrap();
    assert_eq!(repeated.chat_id, started.chat_id);
    let sent = f.submitted();
    assert_eq!(sent.len(), 1);
    for expected in [
        "Agent check",
        "Compare the receipt with the report.",
        "\"Passed\" goes to \"Checked\"",
        "work finish",
    ] {
        assert!(sent[0].contains(expected), "{expected}: {sent:?}");
    }
    assert_eq!(
        f.core()
            .ticket_start_agent(&started.chat_id, &ticket.id)
            .unwrap(),
        Some(agent)
    );
}

/// The Chat of a step the person drives gets what an Agent working alone gets.
#[tokio::test(start_paused = true)]
async fn a_driven_step_chat_gets_the_steps_words_and_folder() {
    use ticketd_core::{Status, TicketPatch, TicketTagColor};
    let f = Fixture::new().await;
    let (ticket, agent) = assigned_ticket(&f);
    let mut workspace = f.core();
    let step = workspace
        .add_workspace_status(
            "Agent check",
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Agent check")
        .and_then(|status| status.id)
        .unwrap();
    let setup = serde_json::from_value(serde_json::json!({
        "changes": [{
            "kind": "save_step", "workflow": "00000000-0000-4000-8000-000000000001", "id": step,
            "entries": {
                "who": {"kind": "agent", "agent": agent, "starts": "by_hand", "access": "read"}
            }
        }]
    }))
    .unwrap();
    workspace.change_setup("driven-step", &setup).unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                project_status: Some(step),
                ..Default::default()
            },
        )
        .unwrap();
    drop(workspace);

    let started = f
        .chats
        .start_driven_step(start_input(&ticket, &agent))
        .await
        .unwrap();
    f.wait_for_turn(&started.chat_id, ChatTurnState::Active)
        .await;

    let sent = f.submitted();
    for expected in [
        "You work at \"Agent check\"",
        "You may read files. You may not change files.",
        "Don't push, and leave other branches alone.",
    ] {
        assert!(sent[0].contains(expected), "{expected}: {sent:?}");
    }
    let folder = f.core().chat(&started.chat_id).unwrap().execution_folder;
    assert!(folder.contains(".steps"), "{folder}");
}

#[tokio::test(start_paused = true)]
async fn a_chat_started_from_a_design_is_named_after_it() {
    let f = Fixture::new().await;
    let file = f.dir.path().join("canvas.html");
    std::fs::write(&file, "<h1>Bag</h1>").unwrap();
    let artifact = f
        .core()
        .save_artifact(
            "save",
            ticketd_core::NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ticketd_core::ArtifactType::Design,
                members: vec![ticketd_core::NewArtifactMember {
                    name: Some("canvas.html".into()),
                    role: "page".into(),
                    source: ticketd_core::ArtifactSource::Path(file),
                }],
                primary: Some("canvas.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let send = super::participation::DesignSendInput {
        request_id: uuid::Uuid::new_v4().to_string(),
        artifact_id: artifact.id,
        version_id: artifact.current_version_id,
        discussion_ids: Vec::new(),
        chat_id: None,
        agent_id: None,
        harness_id: Some("codex".into()),
        continues: None,
        words: Some("Make this change to Checkout:".into()),
        looking: None,
        answers: None,
        again: None,
        attachments: Vec::new(),
        model: None,
        effort: None,
        permission: None,
    };

    let created = f.chats.send_design_changes(send).await.unwrap();

    let chat = f.core().chat(&created.chat_id).unwrap();
    assert_eq!(chat.title.as_deref(), Some("Checkout"));
}

#[tokio::test]
async fn a_chat_started_for_new_design_keeps_its_first_message_as_the_request() {
    let f = Fixture::new().await;
    let created = f
        .chats
        .create(NewChatInput {
            new_design: true,
            template_draft: None,
            ..f.input("A gift card")
        })
        .await
        .unwrap();
    settle().await;
    let found = f.chats.workspace().unwrap().design_new(&created.chat_id);
    let found = found.unwrap().expect("the Chat started a New Design");
    assert_eq!(found.attempt_id, None);
    assert_eq!(found.artifact_id, None);
}

/// A Design that words can be sent from.
fn sketched_design(f: &Fixture) -> ticketd_core::Artifact {
    let page = f.dir.path().join("index.html");
    std::fs::write(&page, "<p>bag</p>").unwrap();
    f.core()
        .save_artifact(
            &uuid::Uuid::new_v4().to_string(),
            ticketd_core::NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ticketd_core::ArtifactType::Design,
                members: vec![ticketd_core::NewArtifactMember {
                    name: Some("index.html".into()),
                    role: "page".into(),
                    source: ticketd_core::ArtifactSource::Path(page),
                }],
                primary: Some("index.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

/// Words typed on the canvas with a sketch, to `chat_id` or to a new Chat.
fn with_a_sketch(
    design: &ticketd_core::Artifact,
    chat_id: Option<&str>,
) -> participation::DesignSendInput {
    serde_json::from_value(json!({
        "request_id": uuid::Uuid::new_v4().to_string(),
        "artifact_id": design.id,
        "version_id": design.version.id,
        "discussion_ids": [],
        "chat_id": chat_id,
        "agent_id": null,
        "harness_id": "codex",
        "words": "Make it like this",
        "attachments": [{ "name": "sketch.txt", "dataUrl": "data:text/plain;base64,bm90ZXM=" }],
    }))
    .unwrap()
}

/// The sketch stands on the Send's message, once.
fn assert_sketch_went(f: &Fixture, chat_id: &str) {
    let workspace = f.core();
    let sent: Vec<_> = messages(&workspace, chat_id)
        .unwrap()
        .into_iter()
        .filter(|message| message.text == "Make it like this")
        .collect();
    assert_eq!(sent.len(), 1);
    let files = workspace
        .chat_message_attachment_contents(chat_id, &sent[0].id)
        .unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].bytes(), b"notes");
}

#[tokio::test(start_paused = true)]
async fn a_send_from_a_design_takes_its_picture_into_the_chat_that_exists() {
    let f = Fixture::new().await;
    let chat = f.chat().await;
    let input = with_a_sketch(&sketched_design(&f), Some(&chat));

    for _ in 0..2 {
        f.chats.send_design_changes(input.clone()).await.unwrap();
        settle().await;
    }

    assert_sketch_went(&f, &chat);
}

#[tokio::test(start_paused = true)]
async fn a_send_from_a_design_takes_its_picture_into_a_new_chat() {
    let f = Fixture::new().await;
    let input = with_a_sketch(&sketched_design(&f), None);
    let artifact_id = input.artifact_id.clone();

    let first = f.chats.send_design_changes(input.clone()).await.unwrap();
    settle().await;
    assert_eq!(first.send_error, None);
    let again = f.chats.send_design_changes(input).await.unwrap();
    settle().await;

    assert_eq!(again, first);
    assert_sketch_went(&f, &first.chat_id);
    // The Design's conversation names what went along.
    let talk = f
        .core()
        .design_conversation(&ticketd_core::DesignTalkQuery {
            artifact_id,
            ..Default::default()
        })
        .unwrap();
    let named: Vec<_> = talk
        .entries
        .into_iter()
        .filter_map(|entry| match entry.body {
            ticketd_core::DesignTalkBody::Message { message } => Some(message.attachments),
            _ => None,
        })
        .collect();
    assert_eq!(named, [["sketch.txt"]]);
}

#[tokio::test(start_paused = true)]
async fn a_design_continuation_restores_its_removed_managed_worktree() {
    let f = Fixture::new().await;
    let mut workspace = f.core();
    let source = f.dir.path().join("source");
    init_worktree_project(&source);
    workspace
        .create_project("Project", source.to_str().unwrap())
        .unwrap();
    let worktree = workspace
        .create_managed_worktree(
            uuid::Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "design-checkout".into(),
            },
        )
        .unwrap();
    let earlier = workspace
        .create_chat_for_first_message_in_worktree(
            &uuid::Uuid::new_v4().to_string(),
            NewChat {
                title: None,
                harness: f.fake.harness().key.as_str().to_owned(),
                execution_folder: worktree.path.to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
            ChatStartPicks::default(),
            "Work on this Design",
            &[],
            worktree.id,
        )
        .unwrap();
    let design = sketched_design(&f);
    let mut input = with_a_sketch(&design, None);
    input.continues = Some(earlier.id);

    std::fs::remove_dir_all(&worktree.path).unwrap();
    std::fs::create_dir(&worktree.path).unwrap();
    let occupant = worktree.path.join("keep.txt");
    std::fs::write(&occupant, "this file belongs to the person").unwrap();
    let blocked = f
        .chats
        .send_design_changes(input.clone())
        .await
        .unwrap_err();
    assert!(blocked.message.contains("is taken"), "{blocked:?}");
    assert_eq!(
        std::fs::read_to_string(occupant).unwrap(),
        "this file belongs to the person"
    );
    assert!(
        workspace
            .design_requests(&design.id)
            .unwrap()
            .requests
            .is_empty()
    );

    std::fs::remove_dir_all(&worktree.path).unwrap();
    let created = f.chats.send_design_changes(input).await.unwrap();
    settle().await;
    assert_eq!(created.send_error, None);
    assert_eq!(
        workspace.chat_worktree_id(&created.chat_id).unwrap(),
        Some(worktree.id)
    );
    assert_eq!(
        workspace.chat(&created.chat_id).unwrap().execution_folder,
        worktree.path.to_string_lossy()
    );
    assert_sketch_went(&f, &created.chat_id);
}

#[tokio::test(start_paused = true)]
async fn a_harness_that_takes_no_pictures_refuses_a_send_from_a_design() {
    let f = Fixture::new().await;
    let chat = f.chat().await;
    let design = sketched_design(&f);
    f.fake
        .set_attachment_refusal(ticketd_chat_host::Refusal::Unsupported);

    for to in [Some(chat.as_str()), None] {
        let refused = f
            .chats
            .send_design_changes(with_a_sketch(&design, to))
            .await
            .unwrap_err();
        assert!(refused.message.contains("attachments"), "{refused:?}");
    }

    assert_eq!(messages(&f.core(), &chat).unwrap().len(), 1);
    assert!(
        f.core()
            .design_requests(&design.id)
            .unwrap()
            .requests
            .is_empty()
    );
}
