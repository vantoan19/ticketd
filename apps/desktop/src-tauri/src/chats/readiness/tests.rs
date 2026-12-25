use std::future::Future;
use std::pin::Pin;

use ticketd_chat_host::{OpenRequest, OpenedRuntime, Problem};
use ticketd_core::harnesses::{CLAUDE_CODE, CODEX};
use ticketd_core::{Workspace, WorkspaceSession};
use tokio::sync::mpsc;

use super::*;

type Inspect = (&'static str, oneshot::Sender<Inspection>);

#[test]
fn running_profiles_retry_a_failed_chat_read_and_ignore_deleted_chats() {
    let current = Uuid::new_v4();
    let new = Uuid::new_v4();
    let mut live = LiveProfiles {
        chats: HashSet::from(["current".to_owned()]),
        profiles: HashSet::from([current]),
    };
    let running = HashSet::from(["current".to_owned(), "new".to_owned(), "deleted".to_owned()]);
    let refreshed = live.refresh(running.clone(), |id| match id {
        "current" => Ok(Some(current)),
        "new" => Err(ticketd_core::Error::NoDataDirectory),
        _ => Err(ticketd_core::Error::ChatNotFound(id.to_owned())),
    });
    assert!(!refreshed);
    assert_eq!(live.chats, HashSet::from(["current".to_owned()]));
    assert_eq!(live.profiles, HashSet::from([current]));

    let refreshed = live.refresh(running.clone(), |id| match id {
        "current" => Ok(Some(current)),
        "new" => Ok(Some(new)),
        _ => Err(ticketd_core::Error::ChatNotFound(id.to_owned())),
    });
    assert!(refreshed);
    assert_eq!(live.chats, running);
    assert_eq!(live.profiles, HashSet::from([current, new]));
}

struct ControlledAdapter {
    descriptor: Harness,
    probes: mpsc::UnboundedSender<Inspect>,
}

impl HarnessAdapter for ControlledAdapter {
    fn harness(&self) -> Harness {
        self.descriptor
    }

    fn inspect<'a, 'async_trait>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Inspection> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let (done, result) = oneshot::channel();
            self.probes
                .send((self.descriptor.key.as_str(), done))
                .unwrap();
            result.await.unwrap()
        })
    }

    fn open<'a, 'async_trait>(
        &'a self,
        _request: OpenRequest,
    ) -> Pin<Box<dyn Future<Output = Result<OpenedRuntime, Problem>> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        panic!("a readiness test does not open a Chat")
    }
}

fn fixture() -> (
    tempfile::TempDir,
    Arc<Chats>,
    mpsc::UnboundedReceiver<Inspect>,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let (tx, rx) = mpsc::unbounded_channel();
    let adapters = [&CODEX, &CLAUDE_CODE].map(|descriptor| {
        Arc::new(ControlledAdapter {
            descriptor,
            probes: tx.clone(),
        }) as Arc<dyn HarnessAdapter>
    });
    let chats = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        adapters.into(),
        Vec::new(),
        None,
    );
    (dir, chats, rx)
}

fn check(chats: &Arc<Chats>, force: bool) -> tokio::task::JoinHandle<Vec<HarnessStatus>> {
    let chats = chats.clone();
    tokio::spawn(async move { chats.harnesses_with(force).await.unwrap() })
}

async fn two_probes(
    probes: &mut mpsc::UnboundedReceiver<Inspect>,
) -> (oneshot::Sender<Inspection>, oneshot::Sender<Inspection>) {
    let (first, result) = probes.recv().await.unwrap();
    let (second, other) = probes.recv().await.unwrap();
    if first == "codex" {
        assert_eq!(second, "claude-code");
        (result, other)
    } else {
        assert_eq!((first, second), ("claude-code", "codex"));
        (other, result)
    }
}

#[tokio::test]
async fn publishes_independent_results_and_shares_one_post_click_follow_up() {
    let (_dir, chats, mut probes) = fixture();
    let mut updates = chats.subscribe_readiness();
    let first = check(&chats, false);
    let second = check(&chats, false);
    let (codex, claude) = two_probes(&mut probes).await;

    claude.send(Inspection::NotInstalled).unwrap();
    loop {
        let update = updates.recv().await.unwrap();
        if update.harness_id == "claude-code" {
            assert_eq!(update.status.unwrap().status, HarnessState::NotInstalled);
            break;
        }
    }
    assert!(!first.is_finished());

    let forced = check(&chats, true);
    let repeated = check(&chats, true);
    let (id, forced_claude) = probes.recv().await.unwrap();
    assert_eq!(id, "claude-code");
    forced_claude.send(Inspection::NotInstalled).unwrap();
    assert!(probes.try_recv().is_err());

    codex.send(Inspection::NotInstalled).unwrap();
    let (id, forced_codex) = probes.recv().await.unwrap();
    assert_eq!(id, "codex");
    assert!(!forced.is_finished());
    forced_codex.send(Inspection::NotInstalled).unwrap();
    for checked in [first, second, forced, repeated] {
        assert_eq!(checked.await.unwrap().len(), 3);
    }
    assert!(probes.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn settings_refocus_forces_signed_out_system_harnesses_only() {
    let (_dir, chats, mut probes) = fixture();
    let first = check(&chats, false);
    let (codex, claude) = two_probes(&mut probes).await;
    let installed = |login| Inspection::Installed {
        executable: PathBuf::from("fixture"),
        version: Some("1.0.0".to_owned()),
        login,
        capabilities: ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unsupported {
                reason: "test".to_owned(),
            },
        },
    };
    codex.send(installed(LoginState::SignedOut)).unwrap();
    claude.send(installed(LoginState::SignedIn)).unwrap();
    first.await.unwrap();

    let refocus = tokio::spawn(async move { chats.recheck_signed_out_harnesses().await.unwrap() });
    let (id, probe) = probes.recv().await.unwrap();
    assert_eq!(id, "codex");
    probe.send(installed(LoginState::SignedIn)).unwrap();
    let statuses = tokio::time::timeout(Duration::from_secs(1), refocus)
        .await
        .unwrap()
        .unwrap();
    assert!(probes.try_recv().is_err());
    assert!(
        statuses
            .iter()
            .any(|status| { status.id == "codex" && status.status == HarnessState::Ready })
    );
    assert!(
        statuses
            .iter()
            .any(|status| { status.id == "claude-code" && status.status == HarnessState::Ready })
    );
}

#[tokio::test]
async fn invalidation_discards_an_obsolete_probe_before_it_can_publish() {
    let (_dir, chats, mut probes) = fixture();
    let mut updates = chats.subscribe_readiness();
    let pending = check(&chats, false);
    let (old, claude) = two_probes(&mut probes).await;
    claude.send(Inspection::NotInstalled).unwrap();

    chats.invalidate_harness_readiness("codex");
    loop {
        let update = updates.recv().await.unwrap();
        if update.harness_id == "codex" {
            assert!(update.status.is_none());
            break;
        }
    }

    let (id, newest) = probes.recv().await.unwrap();
    assert_eq!(id, "codex");
    old.send(Inspection::NotInstalled).unwrap();
    newest
        .send(Inspection::ProbeFailed {
            reason: "Controlled check failure".to_owned(),
        })
        .unwrap();
    let observed = pending.await.unwrap();
    assert_eq!(
        observed
            .iter()
            .find(|row| row.id == "codex")
            .unwrap()
            .status,
        HarnessState::Unknown
    );
    loop {
        let update = updates.recv().await.unwrap();
        if update.harness_id == "codex" {
            assert_eq!(update.status.unwrap().status, HarnessState::Unknown);
            break;
        }
    }
    assert!(updates.try_recv().is_err());
}

type ProfileProbe = (Option<Uuid>, oneshot::Sender<ticketd_chat_host::LoginState>);
type UsageProbe = (
    Option<Uuid>,
    oneshot::Sender<ticketd_chat_host::HarnessUsage>,
);

struct ProfileAdapter {
    profiles: Mutex<Option<(Vec<Uuid>, Option<Uuid>)>>,
    installs: AtomicU64,
    fingerprint: AtomicU64,
    logins: mpsc::UnboundedSender<ProfileProbe>,
    usage: mpsc::UnboundedSender<UsageProbe>,
    runtimes: HashMap<Uuid, ticketd_test_support::chat::FakeAdapter>,
}

impl HarnessAdapter for ProfileAdapter {
    fn harness(&self) -> Harness {
        &CODEX
    }

    fn supports_profiles(&self) -> bool {
        true
    }

    fn usage_profiles(&self) -> std::io::Result<(Vec<Uuid>, Option<Uuid>)> {
        lock(&self.profiles)
            .clone()
            .ok_or(std::io::ErrorKind::PermissionDenied.into())
    }

    fn installation_fingerprint(&self) -> Option<u64> {
        Some(self.fingerprint.load(Ordering::Relaxed))
    }

    fn inspect<'a, 'async_trait>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Inspection> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        panic!("Codex login checks share installation facts")
    }

    fn inspect_installation<'a, 'async_trait>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Option<ticketd_chat_host::Installations>> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.installs.fetch_add(1, Ordering::Relaxed);
            let system = Inspection::Installed {
                executable: PathBuf::from("fixture-codex"),
                version: Some("codex 0.172.0".to_owned()),
                login: ticketd_chat_host::LoginState::Unknown,
                capabilities: ticketd_chat_host::Capabilities {
                    steering: ticketd_chat_host::Capability::Unknown {
                        reason: String::new(),
                    },
                },
            };
            Some(ticketd_chat_host::Installations {
                named: system.clone(),
                system,
            })
        })
    }

    fn inspect_login<'a, 'b, 'async_trait>(
        &'a self,
        _path: &'b std::path::Path,
        id: Option<Uuid>,
    ) -> Pin<Box<dyn Future<Output = ticketd_chat_host::LoginState> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        'b: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let (done, result) = oneshot::channel();
            self.logins.send((id, done)).unwrap();
            result.await.unwrap()
        })
    }

    fn read_profile_usage<'a, 'async_trait>(
        &'a self,
        id: Uuid,
    ) -> Pin<Box<dyn Future<Output = ticketd_chat_host::HarnessUsage> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.read(Some(id)))
    }

    fn read_usage<'a, 'async_trait>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = ticketd_chat_host::HarnessUsage> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.read(None))
    }

    fn read_usage_at<'a, 'b, 'async_trait>(
        &'a self,
        path: &'b std::path::Path,
        id: Option<Uuid>,
    ) -> Pin<Box<dyn Future<Output = ticketd_chat_host::HarnessUsage> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        'b: 'async_trait,
        Self: 'async_trait,
    {
        assert_eq!(path, std::path::Path::new("fixture-codex"));
        Box::pin(self.read(id))
    }

    fn open<'a, 'async_trait>(
        &'a self,
        request: OpenRequest,
    ) -> Pin<Box<dyn Future<Output = Result<OpenedRuntime, Problem>> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        self.runtimes[&request.codex_account.as_ref().unwrap().id].open(request)
    }
}

impl ProfileAdapter {
    async fn read(&self, id: Option<Uuid>) -> ticketd_chat_host::HarnessUsage {
        let (done, result) = oneshot::channel();
        self.usage.send((id, done)).unwrap();
        result.await.unwrap()
    }
}

fn usage(used: f64) -> ticketd_chat_host::HarnessUsage {
    use ticketd_chat_host::{HarnessUsage, UsageScope, UsageState, UsageWindow};
    let mut reading = HarnessUsage::empty(UsageState::Reported);
    reading.identity = Some("fixture".to_owned());
    reading.read_at = Some(1);
    reading.windows.push(UsageWindow {
        label: "Weekly".to_owned(),
        used_percent: used,
        resets_at: None,
        scope: Some(UsageScope::Account),
    });
    reading
}

#[tokio::test(start_paused = true)]
async fn named_profiles_refresh_independently_and_force_checks_the_idle_account() {
    use crate::chats::tests::wait_for_turn;
    use ticketd_chat_host::LoginState::SignedIn;

    let work = Uuid::from_u128(1);
    let personal = Uuid::from_u128(2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let (login_tx, mut login_rx) = mpsc::unbounded_channel();
    let (usage_tx, mut usage_rx) = mpsc::unbounded_channel();
    let adapter = Arc::new(ProfileAdapter {
        profiles: Mutex::new(Some((vec![work, personal], Some(work)))),
        installs: AtomicU64::new(0),
        fingerprint: AtomicU64::new(0),
        logins: login_tx,
        usage: usage_tx,
        runtimes: [work, personal]
            .into_iter()
            .map(|id| (id, ticketd_test_support::chat::FakeAdapter::codex()))
            .collect(),
    });
    let workspace_readable = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let readable = workspace_readable.clone();
    let chats = Chats::new(
        Arc::new(move || {
            if !readable.load(Ordering::Relaxed) {
                return Err(ticketd_core::Error::NoDataDirectory);
            }
            WorkspaceSession::for_file(&path)?.workspace()
        }),
        vec![adapter.clone()],
        Vec::new(),
        None,
    );
    let mut updated = chats.subscribe_readiness();
    let tracked = chats.track_codex_accounts(HashSet::from([work])).unwrap();
    assert_eq!(tracked[0].account_id, Some(work));
    assert!(tracked[0].status.is_none());
    chats.refresh_due_readiness();
    let (id, done) = login_rx.recv().await.unwrap();
    assert_eq!(id, Some(work));
    assert!(login_rx.try_recv().is_err());
    done.send(SignedIn).unwrap();
    assert_eq!(updated.recv().await.unwrap().account_id, Some(work));
    let host = chats.started_usage_host().unwrap();
    assert_eq!(chats.ready_usage_targets(&host), [UsageTarget::codex(work)]);
    host.trigger_target_usage(UsageTarget::codex(work));
    let (_, old_work) = usage_rx.recv().await.unwrap();
    // Settings can keep its local installation facts while restore blocks the shared check.
    lock(&chats.restore_state).replacing = true;
    assert!(chats.host().is_err());
    assert!(chats.codex_installation_info().await.is_none());
    lock(&chats.restore_state).replacing = false;

    // Reopening admission lets Settings reuse the shared named and system version checks.
    assert!(chats.codex_installation_info().await.is_some());
    assert_eq!(adapter.installs.load(Ordering::Relaxed), 1);

    let forcing = {
        let chats = chats.clone();
        tokio::spawn(async move { chats.force_refresh_harnesses().await.unwrap() })
    };
    let mut logins = HashMap::new();
    for _ in 0..3 {
        let (id, done) = login_rx.recv().await.unwrap();
        logins.insert(id, done);
    }
    assert_eq!(adapter.installs.load(Ordering::Relaxed), 2);
    logins
        .remove(&Some(personal))
        .unwrap()
        .send(SignedIn)
        .unwrap();
    let (id, done) = usage_rx.recv().await.unwrap();
    assert_eq!(id, Some(personal));
    let mut usage_updates = host.subscribe_usage();
    assert!(done.send(usage(25.0)).is_ok());
    let personal_update = usage_updates.recv().await.unwrap();
    assert_eq!(personal_update.account_id, Some(personal));
    assert_eq!(personal_update.usage.windows[0].used_percent, 25.0);
    assert!(!forcing.is_finished());

    // A login change starts a new generation while an older usage response is delayed.
    chats.invalidate_codex_login(Some(work), true, false);
    assert!(old_work.send(usage(99.0)).is_ok());
    logins.remove(&Some(work)).unwrap().send(SignedIn).unwrap();
    logins.remove(&None).unwrap().send(SignedIn).unwrap();
    let (id, done) = usage_rx.recv().await.unwrap();
    assert_eq!(id, None);
    assert!(done.send(usage(50.0)).is_ok());
    assert_eq!(forcing.await.unwrap().len(), 3);
    assert!(
        host.cached_usages()
            .iter()
            .all(|update| update.account_id != Some(work))
    );

    chats.invalidate_codex_login(Some(work), false, false);
    *lock(&adapter.profiles) = Some((vec![work, personal], Some(personal)));
    chats.track_codex_accounts(HashSet::new()).unwrap();
    tokio::time::advance(Duration::from_secs(3 * 60)).await;
    assert_eq!(
        host.due_usage_targets(&chats.ready_usage_targets(&host), Instant::now())
            .len(),
        2
    );
    assert!(chats.refresh_due_readiness().unwrap() > Instant::now());
    assert!(login_rx.try_recv().is_err());

    // The 15-minute login clock is independent of the 3-minute usage clock.
    tokio::time::advance(Duration::from_secs(12 * 60)).await;
    chats.refresh_due_readiness();
    let mut due = HashSet::new();
    for _ in 0..2 {
        let (id, reply) = login_rx.recv().await.unwrap();
        due.insert(id);
        reply.send(SignedIn).unwrap();
    }
    assert_eq!(due, HashSet::from([Some(personal), None]));
    assert!(login_rx.try_recv().is_err());

    let mut chats_by_account = HashMap::new();
    for (id, name) in [(work, "Work"), (personal, "Personal")] {
        let account = ticketd_core::CodexAccount {
            recovery: None,
            id,
            name: name.to_owned(),
        };
        let saved = chats
            .workspace()
            .unwrap()
            .create_chat_for_first_message(
                &Uuid::new_v4().to_string(),
                ticketd_core::NewChat {
                    title: Some(name.to_owned()),
                    harness: "codex".to_owned(),
                    execution_folder: dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: vec![],
                },
                ticketd_core::ChatStartPicks {
                    codex_account: Some(&account),
                    ..Default::default()
                },
                "Start checking",
                &[],
            )
            .unwrap();
        host.send(&saved.id, None, "Start checking", SendMode::Auto)
            .await
            .unwrap();
        chats_by_account.insert(id, saved.id);
    }
    // A running process can still be opening its session when we interrupt Workspace reads.
    for chat in chats_by_account.values() {
        wait_for_turn(&chats.workspace().unwrap(), chat, ChatTurnState::Active).await;
    }
    workspace_readable.store(false, Ordering::Relaxed);
    assert_eq!(
        chats.refresh_due_readiness(),
        Some(Instant::now() + RETRY_DELAY)
    );
    assert!(login_rx.try_recv().is_err());
    workspace_readable.store(true, Ordering::Relaxed);
    tokio::time::advance(RETRY_DELAY).await;
    chats.refresh_due_readiness();
    let (id, reply) = login_rx.recv().await.unwrap();
    assert_eq!(
        id,
        Some(work),
        "a background Chat keeps its own account eligible after changing the default"
    );
    reply.send(SignedIn).unwrap();

    let work_chat = &chats_by_account[&work];
    let final_turn = ticketd_chat_host::EventKind::TurnEnded {
        turn: ticketd_chat_host::NativeTurnId::new("turn-1"),
        outcome: ticketd_chat_host::TurnOutcome::Failed(Problem {
            kind: ProblemKind::QuotaExhausted,
            message: "Fixture reached the Work limit".to_owned(),
            detail: None,
            resets_at: None,
        }),
        submissions: Vec::new(),
    };
    assert!(adapter.runtimes[&work].emit(final_turn).await);
    wait_for_turn(
        &chats.workspace().unwrap(),
        work_chat,
        ChatTurnState::Failed,
    )
    .await;

    let recheck = || {
        let chats = chats.clone();
        let work_chat = work_chat.clone();
        tokio::spawn(async move { chats.check_again(&work_chat).await })
    };
    let inconclusive = recheck();
    let (id, reply) = login_rx.recv().await.unwrap();
    assert_eq!(id, Some(work));
    reply.send(ticketd_chat_host::LoginState::Unknown).unwrap();
    let error = inconclusive.await.unwrap().unwrap_err();
    assert!(error.message.contains("cannot check"), "{error:?}");
    assert!(usage_rx.try_recv().is_err());

    let check_again = recheck();
    let (rechecked_id, reply) = login_rx.recv().await.unwrap();
    assert_eq!(rechecked_id, Some(work));
    reply.send(SignedIn).unwrap();
    let (reread_id, done) = usage_rx.recv().await.unwrap();
    assert_eq!(reread_id, Some(work));
    assert!(done.send(usage(9.0)).is_ok());
    check_again.await.unwrap().unwrap();

    let replacement = Uuid::from_u128(3);
    *lock(&adapter.profiles) = Some((vec![personal, replacement], Some(personal)));
    chats.invalidate_codex_login(Some(work), false, true);
    let accounts = chats
        .track_codex_accounts(HashSet::from([work, replacement]))
        .unwrap();
    assert!(
        accounts
            .iter()
            .any(|account| account.account_id == Some(work) && account.removed)
    );
    assert!(
        accounts
            .iter()
            .any(|account| account.account_id == Some(replacement) && account.status.is_none())
    );
    assert!(
        !host
            .cached_usages()
            .iter()
            .any(|update| update.account_id == Some(work))
    );
    assert_eq!(
        chats
            .workspace()
            .unwrap()
            .chat(work_chat)
            .unwrap()
            .codex_account
            .unwrap()
            .id,
        work
    );

    chats.quit().await;
    drop(host);
    drop(chats);
    let path = dir.path().join("workspace.sqlite3");
    let restarted = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter],
        Vec::new(),
        None,
    );
    assert!(restarted.cached_usages().is_empty());
    assert!(
        restarted
            .track_codex_accounts(HashSet::from([replacement]))
            .unwrap()[0]
            .status
            .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn catalog_errors_and_installation_changes_never_publish_obsolete_readiness() {
    use ticketd_chat_host::LoginState::SignedIn;
    let work = Uuid::from_u128(1);
    let personal = Uuid::from_u128(2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let (logins, mut login_rx) = mpsc::unbounded_channel();
    let (usage_tx, mut usage_rx) = mpsc::unbounded_channel();
    let adapter = Arc::new(ProfileAdapter {
        profiles: Mutex::new(Some((vec![work, personal], Some(work)))),
        installs: AtomicU64::new(0),
        fingerprint: AtomicU64::new(0),
        logins,
        usage: usage_tx,
        runtimes: HashMap::new(),
    });
    let chats = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter.clone()],
        Vec::new(),
        None,
    );
    let mut updates = chats.subscribe_readiness();
    chats.track_codex_accounts(HashSet::from([work])).unwrap();
    let host = chats.started_usage_host().unwrap();
    chats.refresh_due_readiness();
    let (id, ready) = login_rx.recv().await.unwrap();
    assert_eq!(id, Some(work));
    ready.send(ticketd_chat_host::LoginState::Unknown).unwrap();
    let unknown = updates.recv().await.unwrap().status.unwrap();
    assert_eq!(unknown.status, HarnessState::SignInUnknown);
    assert!(!unknown.usable);
    let tracked = HashSet::from([work]);
    *lock(&adapter.profiles) = None;
    let during_failure = chats.track_codex_accounts(tracked.clone()).unwrap();
    assert!(!during_failure[0].removed);
    assert!(during_failure[0].status.is_none());
    *lock(&adapter.profiles) = Some((vec![work, personal], Some(work)));
    chats.refresh_due_readiness();
    let (id, ready) = login_rx.recv().await.unwrap();
    assert_eq!(id, Some(work));
    ready.send(SignedIn).unwrap();
    assert!(updates.recv().await.unwrap().status.is_none());
    assert!(updates.recv().await.unwrap().status.unwrap().usable);
    assert!(
        chats
            .ready_usage_targets(&host)
            .contains(&UsageTarget::codex(work))
    );

    let checking = tokio::spawn({
        let host = host.clone();
        async move {
            host.read_target_usage(UsageTarget::codex(work), true)
                .await
                .unwrap()
        }
    });
    let (id, old_reading) = usage_rx.recv().await.unwrap();
    assert_eq!(id, Some(work));
    adapter.fingerprint.fetch_add(1, Ordering::Relaxed);
    assert!(chats.ready_usage_targets(&host).is_empty());
    assert!(old_reading.send(usage(99.0)).is_ok());
    assert!(checking.await.unwrap().windows.is_empty());
    assert!(host.cached_usages().is_empty());

    assert_eq!(adapter.installs.load(Ordering::Relaxed), 1);
    chats.quit().await;
}

#[tokio::test(start_paused = true)]
async fn cancel_quit_rebinds_ready_codex_slots_and_named_identity_unknown_stays_unusable() {
    use ticketd_chat_host::LoginState::SignedIn;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let work = Uuid::new_v4();
    let (login_tx, mut login_rx) = mpsc::unbounded_channel();
    let (usage_tx, mut usage_rx) = mpsc::unbounded_channel();
    let adapter = Arc::new(ProfileAdapter {
        profiles: Mutex::new(Some((vec![work], Some(work)))),
        installs: AtomicU64::new(0),
        fingerprint: AtomicU64::new(0),
        logins: login_tx,
        usage: usage_tx,
        runtimes: HashMap::new(),
    });
    let chats = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter],
        Vec::new(),
        None,
    );
    let mut updates = chats.subscribe_readiness();
    chats.track_codex_accounts(HashSet::from([work])).unwrap();
    let host = chats.started_usage_host().unwrap();
    chats.refresh_due_readiness();
    let (id, ready) = login_rx.recv().await.unwrap();
    assert_eq!(id, Some(work));
    ready.send(SignedIn).unwrap();
    assert!(updates.recv().await.unwrap().status.unwrap().usable);

    // SP1/ST2: invalidate_all() marks bound Codex slots Invalidated, and cancel_quit() rebinds
    // them while advancing status.usage_generation and publishing a readiness observation.
    let target = UsageTarget::codex(work);
    let before_gen = host.target_usage_generation(target);
    assert_eq!(host.due_usage_targets(&[target], Instant::now()), [target]);
    host.invalidate_all_usage();
    assert!(
        host.due_usage_targets(&[target], Instant::now()).is_empty(),
        "Invalidated slot must be skipped while stranded"
    );
    chats.cancel_quit();
    let after_gen = host.target_usage_generation(target);
    assert!(after_gen > before_gen);
    assert_eq!(
        host.due_usage_targets(&[target], Instant::now()),
        [target],
        "cancel_quit must rebind ready Codex slots so usage polling resumes"
    );
    let refreshed = updates.try_recv().unwrap().status.unwrap();
    assert_eq!(refreshed.usage_generation, after_gen);

    // SP2/ST1: named Codex account receiving IdentityUnknown stays unusable with problem/command.
    let read = tokio::spawn({
        let host = host.clone();
        async move {
            let _ = host.read_target_usage(target, true).await;
        }
    });
    let (usage_id, usage_reply) = usage_rx.recv().await.unwrap();
    assert_eq!(usage_id, Some(work));
    assert!(
        usage_reply
            .send(ticketd_chat_host::HarnessUsage::empty(
                ticketd_chat_host::UsageState::IdentityUnknown,
            ))
            .is_ok()
    );
    read.await.unwrap();
    let latest = host
        .cached_usages()
        .into_iter()
        .find(|u| u.account_id == Some(work))
        .expect("expected cached IdentityUnknown update for named account");
    assert!(chats.accept_usage_update(&host, &latest));
    let mut got = None;
    while let Ok(ev) = updates.try_recv() {
        if ev.account_id == Some(work) && ev.status.is_some() {
            got = ev.status;
        }
    }
    let status = got.expect("expected SignInUnknown status update for named account");
    assert_eq!(status.status, HarnessState::SignInUnknown);
    assert!(
        !status.usable,
        "named Codex account must stay unusable on SignInUnknown"
    );
    assert!(status.problem.is_some());
    assert!(status.command.is_some());
    chats.quit().await;
}

#[tokio::test]
async fn event_driven_path_refresh_runs_on_force_and_focus_only_while_not_installed() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());

    let installed = |login| Inspection::Installed {
        executable: PathBuf::from("fixture"),
        version: Some("1.0.0".to_owned()),
        login,
        capabilities: ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unsupported {
                reason: "test".to_owned(),
            },
        },
    };
    let (inspect_tx, mut inspect_rx) = mpsc::unbounded_channel();
    let path_calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&path_calls);
    let locator = Arc::new(ticketd_chat_host::cli::Locator::with_path_refresher(
        Arc::new(move || {
            let n = count.fetch_add(1, Ordering::SeqCst) + 1;
            Some(format!("/fake/bin-{n}"))
        }),
    ));
    let chats = Chats::with_locator(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![Arc::new(ControlledAdapter {
            descriptor: &CODEX,
            probes: inspect_tx,
        })],
        Vec::new(),
        None,
        locator,
    );

    // Initial check observes Codex as NotInstalled; no PATH refresh ran yet.
    let initial = tokio::spawn({
        let chats = chats.clone();
        async move { chats.harnesses().await.unwrap() }
    });
    let (_, reply) = inspect_rx.recv().await.unwrap();
    reply.send(Inspection::NotInstalled).unwrap();
    let statuses = initial.await.unwrap();
    assert!(
        statuses
            .iter()
            .any(|s| s.id == "codex" && s.status == HarnessState::NotInstalled)
    );
    assert_eq!(path_calls.load(Ordering::SeqCst), 0);

    // Window focus while Codex is NotInstalled refreshes PATH in the background and invalidates Codex.
    let mut updates = chats.subscribe_readiness();
    chats.set_focused(true).await;
    let invalidation = tokio::time::timeout(Duration::from_secs(2), updates.recv())
        .await
        .expect("focus PATH refresh should invalidate NotInstalled Codex")
        .unwrap();
    assert_eq!(path_calls.load(Ordering::SeqCst), 1);
    assert_eq!(invalidation.harness_id, "codex");
    assert!(invalidation.status.is_none());

    // Re-probing now finds Codex Ready.
    let recovered = tokio::spawn({
        let chats = chats.clone();
        async move { chats.harnesses().await.unwrap() }
    });
    let (_, reply) = inspect_rx.recv().await.unwrap();
    reply.send(installed(LoginState::SignedIn)).unwrap();
    let statuses = recovered.await.unwrap();
    assert!(
        statuses
            .iter()
            .any(|s| s.id == "codex" && s.status == HarnessState::Ready)
    );

    // Once all Harnesses are installed, window focus must NOT refresh PATH.
    chats.set_focused(true).await;
    tokio::task::yield_now().await;
    assert_eq!(path_calls.load(Ordering::SeqCst), 1);

    // Force Refresh always refreshes PATH even when everything is Ready.
    let forced = tokio::spawn({
        let chats = chats.clone();
        async move { chats.force_refresh_harnesses().await.unwrap() }
    });
    let (_, reply) = inspect_rx.recv().await.unwrap();
    reply.send(installed(LoginState::SignedIn)).unwrap();
    forced.await.unwrap();
    assert_eq!(path_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn focus_path_refresh_does_not_invalidate_a_harness_that_became_ready_mid_await() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());

    let (inspect_tx, mut inspect_rx) = mpsc::unbounded_channel();
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let entered = Arc::new(Mutex::new(Some(entered_tx)));
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release = Arc::new(Mutex::new(release_rx));
    let path_calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&path_calls);
    let locator = Arc::new(ticketd_chat_host::cli::Locator::with_path_refresher(
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            if let Some(tx) = entered.lock().unwrap().take() {
                let _ = tx.send(());
            }
            let _ = release.lock().unwrap().recv();
            Some("/new/bin".to_owned())
        }),
    ));
    let chats = Chats::with_locator(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![Arc::new(ControlledAdapter {
            descriptor: &CODEX,
            probes: inspect_tx,
        })],
        Vec::new(),
        None,
        locator,
    );

    let initial = tokio::spawn({
        let chats = chats.clone();
        async move { chats.harnesses().await.unwrap() }
    });
    let (_, reply) = inspect_rx.recv().await.unwrap();
    reply.send(Inspection::NotInstalled).unwrap();
    initial.await.unwrap();

    let mut updates = chats.subscribe_readiness();
    chats.set_focused(true).await;
    entered_rx.await.unwrap();

    // While focus PATH refresh is blocked, a concurrent probe confirms Codex Ready.
    let became_ready = tokio::spawn({
        let chats = chats.clone();
        async move {
            chats
                .read_harness_readiness(&CODEX, UsageTarget::system("codex"), true)
                .await
                .unwrap()
        }
    });
    let (_, reply) = inspect_rx.recv().await.unwrap();
    reply
        .send(Inspection::Installed {
            executable: PathBuf::from("fixture"),
            version: Some("1.0.0".to_owned()),
            login: LoginState::SignedIn,
            capabilities: ticketd_chat_host::Capabilities {
                steering: ticketd_chat_host::Capability::Unsupported {
                    reason: "test".to_owned(),
                },
            },
        })
        .unwrap();
    became_ready.await.unwrap();
    assert_eq!(
        updates.recv().await.unwrap().status.unwrap().status,
        HarnessState::Ready
    );

    release_tx.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(path_calls.load(Ordering::SeqCst), 1);
    assert!(
        updates.try_recv().is_err(),
        "stale focus PATH refresh must not invalidate a Harness that became Ready"
    );
}

#[tokio::test(start_paused = true)]
async fn observe_installation_does_not_bump_generation_on_triggering_probe() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let (login_tx, mut login_rx) = mpsc::unbounded_channel();
    let (usage_tx, _usage_rx) = mpsc::unbounded_channel();
    let adapter = Arc::new(ProfileAdapter {
        profiles: Mutex::new(Some((Vec::new(), None))),
        installs: AtomicU64::new(0),
        fingerprint: AtomicU64::new(1),
        logins: login_tx,
        usage: usage_tx,
        runtimes: HashMap::new(),
    });
    let chats = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter.clone()],
        Vec::new(),
        None,
    );
    let first = check(&chats, false);
    let (id, reply) = login_rx.recv().await.unwrap();
    assert_eq!(id, None);
    reply.send(LoginState::SignedIn).unwrap();
    first.await.unwrap();

    // Change fingerprint so `observe_installation` detects a new installation during force probe.
    adapter.fingerprint.fetch_add(1, Ordering::Relaxed);
    let second = check(&chats, true);
    let (id2, reply2) = login_rx.recv().await.unwrap();
    assert_eq!(id2, None);
    reply2.send(LoginState::SignedIn).unwrap();
    let statuses = tokio::time::timeout(Duration::from_secs(1), second)
        .await
        .expect("triggering probe must complete without generation bump")
        .unwrap();
    assert!(login_rx.try_recv().is_err());
    assert!(
        statuses
            .iter()
            .any(|s| s.id == "codex" && s.status == HarnessState::Ready)
    );
}

#[tokio::test(start_paused = true)]
async fn removed_codex_account_reports_distinct_error_while_paused_reports_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let removed_id = Uuid::new_v4();
    let paused_id = Uuid::new_v4();
    let (login_tx, _login_rx) = mpsc::unbounded_channel();
    let (usage_tx, _usage_rx) = mpsc::unbounded_channel();
    let adapter = Arc::new(ProfileAdapter {
        profiles: Mutex::new(Some((Vec::new(), None))),
        installs: AtomicU64::new(0),
        fingerprint: AtomicU64::new(1),
        logins: login_tx,
        usage: usage_tx,
        runtimes: HashMap::new(),
    });
    let chats = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter],
        Vec::new(),
        None,
    );

    chats.invalidate_codex_login(Some(removed_id), false, true);
    let removed_status = chats
        .read_harness_readiness(&CODEX, UsageTarget::codex(removed_id), true)
        .await
        .unwrap();
    assert_eq!(
        removed_status.message.as_deref(),
        Some(ticketd_chat_host::REMOVED_ACCOUNT_REASON)
    );
    assert_ne!(
        removed_status.message.as_deref(),
        Some(ticketd_chat_host::PAUSED_ACCOUNT_REASON)
    );

    chats.invalidate_codex_login(Some(paused_id), true, true);
    let paused_status = chats
        .read_harness_readiness(&CODEX, UsageTarget::codex(paused_id), true)
        .await
        .unwrap();
    assert_eq!(
        paused_status.message.as_deref(),
        Some(ticketd_chat_host::PAUSED_ACCOUNT_REASON)
    );
}

#[tokio::test(start_paused = true)]
async fn focus_recheck_probes_signed_out_named_codex_accounts_and_skips_ready_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let ready_acct = Uuid::new_v4();
    let signed_out_acct = Uuid::new_v4();
    let (login_tx, mut login_rx) = mpsc::unbounded_channel();
    let (usage_tx, _usage_rx) = mpsc::unbounded_channel();
    let adapter = Arc::new(ProfileAdapter {
        profiles: Mutex::new(Some((vec![ready_acct, signed_out_acct], Some(ready_acct)))),
        installs: AtomicU64::new(0),
        fingerprint: AtomicU64::new(1),
        logins: login_tx,
        usage: usage_tx,
        runtimes: HashMap::new(),
    });
    let chats = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter],
        Vec::new(),
        None,
    );

    // Seed system=Ready, ready_acct=Ready, signed_out_acct=SignedOut.
    let s1 = chats.clone();
    let h1 = tokio::spawn(async move {
        s1.read_harness_readiness(&CODEX, UsageTarget::system("codex"), false)
            .await
            .unwrap()
    });
    let s2 = chats.clone();
    let h2 = tokio::spawn(async move {
        s2.read_harness_readiness(&CODEX, UsageTarget::codex(ready_acct), false)
            .await
            .unwrap()
    });
    let s3 = chats.clone();
    let h3 = tokio::spawn(async move {
        s3.read_harness_readiness(&CODEX, UsageTarget::codex(signed_out_acct), false)
            .await
            .unwrap()
    });
    for _ in 0..3 {
        let (id, reply) = login_rx.recv().await.unwrap();
        let state = if id == Some(signed_out_acct) {
            LoginState::SignedOut
        } else {
            LoginState::SignedIn
        };
        reply.send(state).unwrap();
    }
    let _ = (h1.await.unwrap(), h2.await.unwrap(), h3.await.unwrap());

    // Focus recheck probes ONLY signed_out_acct and skips Ready system + Ready named account.
    let refocus = tokio::spawn({
        let chats = chats.clone();
        async move { chats.recheck_signed_out_harnesses().await.unwrap() }
    });
    let (id, reply) = login_rx.recv().await.unwrap();
    assert_eq!(id, Some(signed_out_acct));
    assert!(login_rx.try_recv().is_err());
    reply.send(LoginState::SignedIn).unwrap();
    refocus.await.unwrap();
    let updated = chats
        .read_harness_readiness(&CODEX, UsageTarget::codex(signed_out_acct), false)
        .await
        .unwrap();
    assert_eq!(updated.status, HarnessState::Ready);
}

#[tokio::test(start_paused = true)]
async fn notify_codex_account_added_registers_profile_in_monitor_and_wakes_usage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let added_acct = Uuid::new_v4();
    let (login_tx, _login_rx) = mpsc::unbounded_channel();
    let (usage_tx, _usage_rx) = mpsc::unbounded_channel();
    let adapter = Arc::new(ProfileAdapter {
        profiles: Mutex::new(Some((Vec::new(), None))),
        installs: AtomicU64::new(0),
        fingerprint: AtomicU64::new(1),
        logins: login_tx,
        usage: usage_tx,
        runtimes: HashMap::new(),
    });
    let chats = Chats::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter.clone()],
        Vec::new(),
        None,
    );
    let host = chats.host().unwrap();
    let mut wake = chats.usage_wake();
    wake.borrow_and_update();

    *lock(&adapter.profiles) = Some((vec![added_acct], None));
    chats.notify_codex_account_added();

    assert!(wake.has_changed().unwrap());
    assert!(
        host.monitor()
            .snapshot(ticketd_chat_host::HarnessTarget::profile(
                "codex", added_acct
            ))
            .is_some(),
        "notify_codex_account_added must register the new profile in HarnessMonitor"
    );
}
