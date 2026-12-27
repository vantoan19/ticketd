use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Duration, Instant, advance};
use uuid::Uuid;

use super::{
    HarnessMonitor, PAUSED_ACCOUNT_REASON, READINESS_RETRY_DELAY, READINESS_TTL,
    REMOVED_ACCOUNT_REASON, TargetState, USAGE_CACHE_TTL, USAGE_DISPLAY_TTL,
};
use crate::cli::Locator;
use crate::{
    AppliesFrom, Capabilities, Capability, ChatHost, EventKind, Harness, HarnessAdapter,
    HarnessOptions, HarnessSkill, HarnessTarget, HarnessUsage, Inspection, Installations,
    LiveRateLimitUpdate, LiveUsageWindow, LoginState, ModelChoice, OpenRequest, OpenedRuntime,
    Problem, RateLimitStatus, SendMode, Setting, SettingOption, TargetProbe, UsageScope,
    UsageState, UsageWindow,
};
use ticketd_core::harnesses::{CLAUDE_CODE, CODEX};
use ticketd_core::{NewChat, Workspace, WorkspaceSession};

fn cap() -> Capabilities {
    Capabilities {
        steering: Capability::Unsupported {
            reason: "test".to_owned(),
        },
    }
}

fn installed(version: &str, login: LoginState) -> Inspection {
    Inspection::Installed {
        executable: PathBuf::from("/fake/bin"),
        version: Some(version.to_owned()),
        login,
        capabilities: cap(),
    }
}

fn sample_options(model_id: &str) -> HarnessOptions {
    HarnessOptions {
        models: vec![ModelChoice {
            model: SettingOption {
                id: model_id.to_owned(),
                label: model_id.to_owned(),
                description: None,
                is_default: true,
                resolved: None,
                permission: None,
                allowed: true,
            },
            efforts: vec![SettingOption {
                id: "medium".to_owned(),
                label: "Medium".to_owned(),
                description: None,
                is_default: true,
                resolved: None,
                permission: None,
                allowed: true,
            }],
            runs_as: None,
        }],
        model_list_error: None,
        permission: Some(Setting {
            current: None,
            options: vec![],
            unchangeable: None,
            applies_from: AppliesFrom::NextTurn,
            answered_by: None,
        }),
    }
}

fn reported_usage(
    identity: &str,
    label: &str,
    pct: f64,
    read_at: u64,
    resets_at: Option<u64>,
) -> HarnessUsage {
    HarnessUsage {
        state: UsageState::Reported,
        identity: Some(identity.to_owned()),
        account: Some("acct".to_owned()),
        plan: Some("plan".to_owned()),
        read_at: Some(read_at),
        windows: vec![UsageWindow {
            label: label.to_owned(),
            used_percent: pct,
            resets_at,
            scope: Some(UsageScope::Account),
        }],
    }
}

type ProbeSender = mpsc::UnboundedSender<(HarnessTarget, oneshot::Sender<TargetProbe>)>;
type OptionsSender = mpsc::UnboundedSender<(
    HarnessTarget,
    oneshot::Sender<Result<HarnessOptions, String>>,
)>;
type SkillsSender = mpsc::UnboundedSender<(
    HarnessTarget,
    PathBuf,
    oneshot::Sender<Result<Vec<HarnessSkill>, String>>,
)>;
type UsageSender = mpsc::UnboundedSender<(HarnessTarget, oneshot::Sender<HarnessUsage>)>;
type LoginSender = mpsc::UnboundedSender<(Option<Uuid>, oneshot::Sender<LoginState>)>;

struct ScriptedMonitorAdapter {
    descriptor: Harness,
    supports_profiles: bool,
    combines: bool,
    fingerprint: Arc<AtomicU64>,
    profiles: Arc<Mutex<Vec<Uuid>>>,
    probe_tx: Mutex<Option<ProbeSender>>,
    inspect_calls: AtomicUsize,
    usage_calls: AtomicUsize,
    options_calls: AtomicUsize,
    skills_calls: AtomicUsize,
    usage_tx: Mutex<Option<UsageSender>>,
    options_tx: Mutex<Option<OptionsSender>>,
    skills_tx: Mutex<Option<SkillsSender>>,
    next_probe: Mutex<Option<TargetProbe>>,
    next_usage: Mutex<Option<HarnessUsage>>,
    next_options: Mutex<Option<Result<HarnessOptions, String>>>,
    install_tx: Mutex<Option<mpsc::UnboundedSender<oneshot::Sender<Option<Installations>>>>>,
    login_tx: Mutex<Option<LoginSender>>,
}

impl ScriptedMonitorAdapter {
    fn new(descriptor: Harness) -> Self {
        Self {
            descriptor,
            supports_profiles: false,
            combines: true,
            fingerprint: Arc::new(AtomicU64::new(1)),
            profiles: Arc::new(Mutex::new(Vec::new())),
            probe_tx: Mutex::new(None),
            inspect_calls: AtomicUsize::new(0),
            usage_calls: AtomicUsize::new(0),
            options_calls: AtomicUsize::new(0),
            skills_calls: AtomicUsize::new(0),
            usage_tx: Mutex::new(None),
            options_tx: Mutex::new(None),
            skills_tx: Mutex::new(None),
            next_probe: Mutex::new(None),
            next_usage: Mutex::new(None),
            next_options: Mutex::new(None),
            install_tx: Mutex::new(None),
            login_tx: Mutex::new(None),
        }
    }
}

#[async_trait]
impl HarnessAdapter for ScriptedMonitorAdapter {
    fn harness(&self) -> Harness {
        self.descriptor
    }

    fn supports_profiles(&self) -> bool {
        self.supports_profiles
    }

    fn combines_readiness_and_usage(&self) -> bool {
        self.combines
    }

    fn validate_target(&self, target: HarnessTarget) -> Result<(), String> {
        if target.harness_id != self.descriptor.key.as_str() {
            return Err("wrong harness".to_owned());
        }
        if target.profile_id.is_some() && !self.supports_profiles {
            return Err("no profiles".to_owned());
        }
        Ok(())
    }

    fn usage_profiles(&self) -> std::io::Result<(Vec<Uuid>, Option<Uuid>)> {
        let profiles = self.profiles.lock().unwrap().clone();
        let default = profiles.first().copied();
        Ok((profiles, default))
    }

    fn installation_fingerprint(&self) -> Option<u64> {
        Some(self.fingerprint.load(Ordering::SeqCst))
    }

    async fn probe_target(&self, target: HarnessTarget) -> TargetProbe {
        self.inspect_calls.fetch_add(1, Ordering::SeqCst);
        let tx = self.probe_tx.lock().unwrap().clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            tx.send((target, reply_tx)).unwrap();
            return reply_rx.await.unwrap();
        }
        self.next_probe
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(TargetProbe {
                inspection: installed("1.0.0", LoginState::SignedIn),
                usage: None,
                options: None,
            })
    }

    async fn inspect(&self) -> Inspection {
        self.inspect_calls.fetch_add(1, Ordering::SeqCst);
        self.next_probe.lock().unwrap().as_ref().map_or_else(
            || installed("1.0.0", LoginState::SignedIn),
            |p| p.inspection.clone(),
        )
    }

    async fn inspect_installation(&self) -> Option<Installations> {
        let tx = self.install_tx.lock().unwrap().clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            tx.send(reply_tx).unwrap();
            return reply_rx.await.unwrap();
        }
        None
    }

    async fn inspect_login(&self, _path: &Path, id: Option<Uuid>) -> LoginState {
        let tx = self.login_tx.lock().unwrap().clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            tx.send((id, reply_tx)).unwrap();
            return reply_rx.await.unwrap();
        }
        LoginState::SignedIn
    }

    async fn read_usage(&self) -> HarnessUsage {
        self.read_usage_target(HarnessTarget::system(self.descriptor.key.as_str()))
            .await
    }

    async fn read_usage_at(&self, _path: &Path, account_id: Option<Uuid>) -> HarnessUsage {
        self.read_usage_target(HarnessTarget {
            harness_id: self.descriptor.key.as_str(),
            profile_id: account_id,
        })
        .await
    }

    async fn read_usage_target(&self, target: HarnessTarget) -> HarnessUsage {
        self.usage_calls.fetch_add(1, Ordering::SeqCst);
        let tx = self.usage_tx.lock().unwrap().clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            tx.send((target, reply_tx)).unwrap();
            return reply_rx.await.unwrap();
        }
        self.next_usage
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| HarnessUsage::empty(UsageState::Unavailable))
    }

    async fn options_target(&self, target: HarnessTarget) -> Result<HarnessOptions, String> {
        self.options_calls.fetch_add(1, Ordering::SeqCst);
        let tx = self.options_tx.lock().unwrap().clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            tx.send((target, reply_tx)).unwrap();
            return reply_rx.await.unwrap();
        }
        self.next_options
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| Ok(sample_options("default-model")))
    }

    async fn skills_target(
        &self,
        target: HarnessTarget,
        folder: &Path,
    ) -> Result<Vec<HarnessSkill>, String> {
        self.skills_calls.fetch_add(1, Ordering::SeqCst);
        let tx = self.skills_tx.lock().unwrap().clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            tx.send((target, folder.to_path_buf(), reply_tx)).unwrap();
            return reply_rx.await.unwrap();
        }
        Ok(vec![HarnessSkill {
            name: "skill-a".to_owned(),
            description: "desc".to_owned(),
        }])
    }

    async fn open(&self, _request: OpenRequest) -> Result<OpenedRuntime, Problem> {
        unreachable!("not used in monitor unit tests")
    }
}

#[tokio::test(start_paused = true)]
async fn cold_paint_hydrates_stale_metadata_without_spawning_and_clears_on_uninstall() {
    let dir = tempfile::tempdir().unwrap();
    let locator = Arc::new(Locator::with_cache_dir(Some(dir.path().to_path_buf())));
    locator
        .save_picker_metadata_async(
            "codex",
            Some("0.177.4".to_owned()),
            sample_options("m-disk"),
        )
        .await;
    drop(locator);

    // Reload from disk in a fresh Locator so `stale: true`.
    let reloaded = Arc::new(Locator::with_cache_dir(Some(dir.path().to_path_buf())));
    let adapter = Arc::new(ScriptedMonitorAdapter::new(&CODEX));
    *adapter.next_options.lock().unwrap() = Ok(sample_options("m-live")).into();
    let monitor = Arc::new(HarnessMonitor::new(vec![adapter.clone()], reloaded.clone()));

    let (initial, mut sub) = monitor.snapshot_and_subscribe();
    let sys = HarnessTarget::system("codex");
    let snap = initial.iter().find(|s| s.target == sys).unwrap();
    assert!(snap.catalog.stale);
    assert_eq!(
        snap.catalog.options.as_ref().unwrap().models[0].model.id,
        "m-disk"
    );
    assert!(snap.usage.is_none(), "no usage may be hydrated from disk");
    assert_eq!(adapter.options_calls.load(Ordering::SeqCst), 0);

    // Live options() confirms and marks stale: false.
    let live = monitor.options(sys, false).await.unwrap();
    assert_eq!(live.models[0].model.id, "m-live");
    let confirmed = sub.recv().await.unwrap();
    assert!(confirmed.seq > snap.seq);
    assert!(confirmed.target_seq > snap.target_seq);
    assert!(!confirmed.catalog.stale);
    assert_eq!(
        confirmed.catalog.options.as_ref().unwrap().models[0]
            .model
            .id,
        "m-live"
    );

    // Verify no usage/credentials leaked to disk cache JSON.
    let cache_text = std::fs::read_to_string(dir.path().join("harness-locator-v1.json")).unwrap();
    assert!(!cache_text.contains("used_percent"));
    assert!(!cache_text.contains("identity"));
    assert!(!cache_text.contains("account"));

    // NotInstalled clears catalog metadata.
    *adapter.next_probe.lock().unwrap() = Some(TargetProbe {
        inspection: Inspection::NotInstalled,
        usage: None,
        options: None,
    });
    let after_uninstall = monitor.probe_target(sys, true, false).await;
    assert_eq!(
        after_uninstall.readiness,
        TargetState::Inspected(Inspection::NotInstalled)
    );
    assert!(after_uninstall.catalog.options.is_none());
    assert!(!after_uninstall.catalog.stale);
}

#[tokio::test(start_paused = true)]
async fn single_flight_coalesces_target_keyed_options_and_skills_and_skips_caching_failures() {
    let profile_a = Uuid::new_v4();
    let profile_b = Uuid::new_v4();
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.supports_profiles = true;
    let (opt_tx, mut opt_rx) = mpsc::unbounded_channel();
    *raw.options_tx.lock().unwrap() = Some(opt_tx);
    let (skill_tx, mut skill_rx) = mpsc::unbounded_channel();
    *raw.skills_tx.lock().unwrap() = Some(skill_tx);
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));

    let ta = HarnessTarget::profile("codex", profile_a);
    let tb = HarnessTarget::profile("codex", profile_b);

    // Two concurrent requests for profile A coalesce into one adapter call; profile B is separate.
    let m1 = monitor.clone();
    let f1 = tokio::spawn(async move { m1.options(ta, false).await });
    let m2 = monitor.clone();
    let f2 = tokio::spawn(async move { m2.options(ta, false).await });
    let m3 = monitor.clone();
    let f3 = tokio::spawn(async move { m3.options(tb, false).await });

    let (t1, r1) = opt_rx.recv().await.unwrap();
    let (t2, r2) = opt_rx.recv().await.unwrap();
    assert!(
        opt_rx.try_recv().is_err(),
        "concurrent calls for same target must coalesce"
    );
    let mut seen = HashSet::from([t1, t2]);
    assert_eq!(seen, HashSet::from([ta, tb]));
    r1.send(Ok(sample_options(if t1 == ta { "opt-a" } else { "opt-b" })))
        .unwrap();
    r2.send(Ok(sample_options(if t2 == ta { "opt-a" } else { "opt-b" })))
        .unwrap();
    assert_eq!(f1.await.unwrap().unwrap().models[0].model.id, "opt-a");
    assert_eq!(f2.await.unwrap().unwrap().models[0].model.id, "opt-a");
    assert_eq!(f3.await.unwrap().unwrap().models[0].model.id, "opt-b");

    // Force retry on failure is not cached.
    let sys = HarnessTarget::system("codex");
    let m4 = monitor.clone();
    let f4 = tokio::spawn(async move { m4.options(sys, false).await });
    let (ts, rs) = opt_rx.recv().await.unwrap();
    assert_eq!(ts, sys);
    rs.send(Err("boom".to_owned())).unwrap();
    assert!(f4.await.unwrap().is_err());

    let m5 = monitor.clone();
    let f5 = tokio::spawn(async move { m5.options(sys, false).await });
    let (ts2, rs2) = opt_rx.recv().await.unwrap();
    assert_eq!(ts2, sys);
    rs2.send(Ok(sample_options("recovered"))).unwrap();
    assert_eq!(f5.await.unwrap().unwrap().models[0].model.id, "recovered");

    // Skills coalesce per (target, folder).
    let folder = PathBuf::from("/proj-a");
    let s1 = tokio::spawn({
        let m = monitor.clone();
        let f = folder.clone();
        async move { m.skills(ta, &f, false).await }
    });
    let s2 = tokio::spawn({
        let m = monitor.clone();
        let f = folder.clone();
        async move { m.skills(ta, &f, false).await }
    });
    let (st, sf, sr) = skill_rx.recv().await.unwrap();
    assert_eq!((st, sf), (ta, folder.clone()));
    assert!(skill_rx.try_recv().is_err());
    sr.send(Ok(vec![HarnessSkill {
        name: "lint".to_owned(),
        description: "run lint".to_owned(),
    }]))
    .unwrap();
    assert_eq!(s1.await.unwrap().unwrap()[0].name, "lint");
    assert_eq!(s2.await.unwrap().unwrap()[0].name, "lint");

    // Advance past OPTIONS_TTL: both options and skills expire and re-query the adapter.
    advance(crate::OPTIONS_TTL + Duration::from_secs(1)).await;
    let m_exp = monitor.clone();
    let f_exp = tokio::spawn(async move { m_exp.options(sys, false).await });
    let (te, re) = opt_rx.recv().await.unwrap();
    assert_eq!(te, sys);
    re.send(Ok(sample_options("after-ttl"))).unwrap();
    assert_eq!(
        f_exp.await.unwrap().unwrap().models[0].model.id,
        "after-ttl"
    );

    let s_exp = tokio::spawn({
        let m = monitor.clone();
        let f = folder.clone();
        async move { m.skills(ta, &f, false).await }
    });
    let (ste, sfe, sre) = skill_rx.recv().await.unwrap();
    assert_eq!((ste, sfe), (ta, folder.clone()));
    sre.send(Ok(vec![HarnessSkill {
        name: "lint-v2".to_owned(),
        description: "updated".to_owned(),
    }]))
    .unwrap();
    assert_eq!(s_exp.await.unwrap().unwrap()[0].name, "lint-v2");

    // Explicit target invalidation clears options and skills immediately before TTL expires.
    monitor.invalidate_target(ta);
    let s_inv = tokio::spawn({
        let m = monitor.clone();
        let f = folder.clone();
        async move { m.skills(ta, &f, false).await }
    });
    let (sti, sfi, sri) = skill_rx.recv().await.unwrap();
    assert_eq!((sti, sfi), (ta, folder));
    sri.send(Ok(vec![HarnessSkill {
        name: "lint-v3".to_owned(),
        description: "post-invalidation".to_owned(),
    }]))
    .unwrap();
    assert_eq!(s_inv.await.unwrap().unwrap()[0].name, "lint-v3");
    let _ = seen.drain();
}

#[tokio::test(start_paused = true)]
async fn usage_retention_worker_drop_wakeup_and_zero_spin_on_invalidated() {
    let adapter = Arc::new(ScriptedMonitorAdapter::new(&CODEX));
    *adapter.next_usage.lock().unwrap() =
        Some(reported_usage("id-1", "Session", 40.0, 1_000, None));
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));
    let sys = HarnessTarget::system("codex");
    let mut updates = monitor.subscribe_usage();
    let activity = monitor.subscribe_usage_activity();

    let first = monitor.read_usage(sys, false).await;
    assert_eq!(first.state, UsageState::Reported);
    let _ = updates.recv().await.unwrap();

    // Invalidation preserves retained_previous across transient Unavailable failures within 15m.
    monitor.invalidate_target_usage(sys);
    monitor.bind_usage_executable(sys, PathBuf::from("/fake/bin"), 1);
    *adapter.next_usage.lock().unwrap() = Some(HarnessUsage {
        identity: Some("id-1".to_owned()),
        plan: Some("plan".to_owned()),
        ..HarnessUsage::empty(UsageState::Unavailable)
    });
    advance(Duration::from_secs(10)).await;
    assert!(Duration::from_secs(10) < USAGE_DISPLAY_TTL);

    let second = monitor.read_usage(sys, true).await;
    assert_eq!(second.state, UsageState::Unavailable);
    let update = updates.recv().await.unwrap();
    assert_eq!(
        update.previous.as_ref().unwrap().windows[0].used_percent,
        40.0
    );

    // invalidate_all_usage marks bound slots Invalidated -> zero spin.
    monitor.invalidate_all_usage();
    let now = Instant::now();
    assert!(monitor.due_usage_targets(&[sys], now).is_empty());
    assert_eq!(monitor.next_usage_refresh_at(&[sys], now), None);

    // Dropped probe (fingerprint mismatch) notifies probe_activity.
    monitor.bind_usage_executable(sys, PathBuf::from("/fake/bin"), 99);
    let dropped = monitor.read_usage(sys, true).await;
    assert_eq!(dropped.state, UsageState::Unavailable);
    assert!(activity.has_changed().unwrap());

    // Ready target invalidated by invalidate_all_usage resumes scheduling on resume_usage_after_invalidation.
    *adapter.next_usage.lock().unwrap() =
        Some(reported_usage("id-1", "Session", 12.0, 2_000, None));
    let mut snaps = monitor.subscribe();
    let ready_snap = monitor.probe_target(sys, true, false).await;
    assert!(matches!(
        ready_snap.readiness,
        TargetState::Inspected(Inspection::Installed {
            login: LoginState::SignedIn,
            ..
        })
    ));
    let _ = snaps.recv().await.unwrap();
    monitor.invalidate_all_usage();
    assert!(monitor.due_usage_targets(&[sys], Instant::now()).is_empty());
    let _ = snaps.recv().await.unwrap();
    monitor.resume_usage_after_invalidation();
    assert_eq!(monitor.due_usage_targets(&[sys], Instant::now()), vec![sys]);
    let _ = snaps.recv().await.unwrap();

    // Standalone read_usage returning SignedOut downgrades readiness on BOTH Codex and Claude.
    *adapter.next_usage.lock().unwrap() = Some(HarnessUsage::empty(UsageState::SignedOut));
    let signed_out = monitor.read_usage(sys, true).await;
    assert_eq!(signed_out.state, UsageState::SignedOut);
    let downgraded = snaps.recv().await.unwrap();
    assert!(matches!(
        downgraded.readiness,
        TargetState::Inspected(Inspection::Installed {
            login: LoginState::SignedOut,
            ..
        })
    ));

    let claude_adapter = Arc::new(ScriptedMonitorAdapter::new(&CLAUDE_CODE));
    let claude_monitor = Arc::new(HarnessMonitor::new(
        vec![claude_adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));
    let claude = HarnessTarget::system("claude-code");
    let mut claude_snaps = claude_monitor.subscribe();
    let _ = claude_monitor.probe_target(claude, true, false).await;
    let _ = claude_snaps.recv().await.unwrap();
    *claude_adapter.next_usage.lock().unwrap() = Some(HarnessUsage::empty(UsageState::SignedOut));
    let claude_out = claude_monitor.read_usage(claude, true).await;
    assert_eq!(claude_out.state, UsageState::SignedOut);
    let claude_downgraded = claude_snaps.recv().await.unwrap();
    assert!(matches!(
        claude_downgraded.readiness,
        TargetState::Inspected(Inspection::Installed {
            login: LoginState::SignedOut,
            ..
        })
    ));
}

#[tokio::test(start_paused = true)]
async fn live_rate_limit_ingestion_merges_claude_replaces_codex_and_resets_cold_poll_timer() {
    let codex_adapter = Arc::new(ScriptedMonitorAdapter::new(&CODEX));
    let claude_adapter = Arc::new(ScriptedMonitorAdapter::new(&CLAUDE_CODE));
    *claude_adapter.next_usage.lock().unwrap() = Some(HarnessUsage {
        state: UsageState::Reported,
        identity: Some("claude-id".to_owned()),
        account: Some("a".to_owned()),
        plan: Some("pro".to_owned()),
        read_at: Some(1_000),
        windows: vec![
            UsageWindow {
                label: "Session".to_owned(),
                used_percent: 10.0,
                resets_at: Some(1_100),
                scope: Some(UsageScope::Account),
            },
            UsageWindow {
                label: "Weekly".to_owned(),
                used_percent: 25.0,
                resets_at: None,
                scope: Some(UsageScope::Account),
            },
        ],
    });
    let monitor = Arc::new(HarnessMonitor::new(
        vec![codex_adapter, claude_adapter],
        Arc::new(Locator::in_memory()),
    ));
    let claude = HarnessTarget::system("claude-code");
    let codex = HarnessTarget::system("codex");
    let (_, mut snaps) = monitor.snapshot_and_subscribe();

    monitor.read_usage(claude, false).await;
    let _ = snaps.recv().await.unwrap();

    // Advance close to reset/poll expiry, then ingest live Claude single-window update.
    advance(Duration::from_secs(90)).await;
    let before = monitor
        .next_usage_refresh_at(&[claude], Instant::now())
        .unwrap();
    let live_at = Instant::now();
    monitor.ingest_live_rate_limits(
        claude,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: false,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: Some(4250),
                resets_at: Some(1_500),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 1_090,
        },
    );
    let snap = snaps.recv().await.unwrap();
    let usage = snap.usage.unwrap().usage;
    assert_eq!(usage.identity.as_deref(), Some("claude-id"));
    assert_eq!(usage.windows.len(), 2);
    assert_eq!(usage.windows[0].used_percent, 42.5);
    assert_eq!(usage.windows[1].used_percent, 25.0);
    let after = monitor.next_usage_refresh_at(&[claude], live_at).unwrap();
    assert!(after > before);
    assert_eq!(after, live_at + USAGE_CACHE_TTL);

    // Rejected Claude event without percent maps to 100.0%.
    monitor.ingest_live_rate_limits(
        claude,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Rejected),
            replaces_all: false,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: None,
                resets_at: Some(1_800),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 1_100,
        },
    );
    let rejected = snaps.recv().await.unwrap();
    assert_eq!(rejected.usage.unwrap().usage.windows[0].used_percent, 100.0);

    // Codex replaces_all replaces the whole window set.
    monitor.probe_target(codex, true, false).await;
    let _ = snaps.recv().await.unwrap();
    monitor.ingest_live_rate_limits(
        codex,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Warning),
            replaces_all: true,
            windows: vec![LiveUsageWindow {
                label: "Primary".to_owned(),
                used_percent_x100: Some(8100),
                resets_at: Some(2_000),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 1_200,
        },
    );
    let codex_snap = snaps.recv().await.unwrap();
    let codex_windows = codex_snap.usage.unwrap().usage.windows;
    assert_eq!(codex_windows.len(), 1);
    assert_eq!(codex_windows[0].label, "Primary");
    assert_eq!(codex_windows[0].used_percent, 81.0);

    // Cold named Codex profile target not previously in slots accepts live rate limits.
    let mut cold_raw = ScriptedMonitorAdapter::new(&CODEX);
    cold_raw.supports_profiles = true;
    let cold_monitor = Arc::new(HarnessMonitor::new(
        vec![Arc::new(cold_raw)],
        Arc::new(Locator::in_memory()),
    ));
    let cold_profile = HarnessTarget::profile("codex", Uuid::new_v4());
    let (_, mut cold_snaps) = cold_monitor.snapshot_and_subscribe();
    cold_monitor.ingest_live_rate_limits(
        cold_profile,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: true,
            windows: vec![LiveUsageWindow {
                label: "Primary".to_owned(),
                used_percent_x100: Some(2500),
                resets_at: Some(2_400),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 1_500,
        },
    );
    let cold_snap = cold_snaps.recv().await.unwrap();
    assert_eq!(cold_snap.target, cold_profile);
    assert_eq!(cold_snap.usage.unwrap().usage.windows[0].used_percent, 25.0);
}

#[tokio::test(start_paused = true)]
async fn observe_installation_does_not_bump_generation_on_triggering_probe() {
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.combines = false;
    raw.supports_profiles = true;
    let (install_tx, mut install_rx) = mpsc::unbounded_channel();
    *raw.install_tx.lock().unwrap() = Some(install_tx);
    let (login_tx, mut login_rx) = mpsc::unbounded_channel();
    *raw.login_tx.lock().unwrap() = Some(login_tx);
    let work = Uuid::new_v4();
    *raw.profiles.lock().unwrap() = vec![work];
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));

    let sys = HarnessTarget::system("codex");
    // Prime last_installations with v1.
    let first = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(sys, false, false).await }
    });
    let r = install_rx.recv().await.unwrap();
    let v1 = installed("0.176.0", LoginState::Unknown);
    assert!(
        r.send(Some(Installations {
            system: v1.clone(),
            named: v1,
        }))
        .is_ok()
    );
    let (id, lr) = login_rx.recv().await.unwrap();
    assert_eq!(id, None);
    lr.send(LoginState::SignedIn).unwrap();
    let first_snap = first.await.unwrap();
    assert!(matches!(
        first_snap.readiness,
        TargetState::Inspected(Inspection::Installed { ref version, .. }) if version.as_deref() == Some("0.176.0")
    ));

    // Seed an idle sibling named profile on v1; upgrading v1 -> v2 must reset it to Pending.
    let named = HarnessTarget::profile("codex", work);
    let sibling = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(named, false, false).await }
    });
    let (sid, slr) = login_rx.recv().await.unwrap();
    assert_eq!(sid, Some(work));
    slr.send(LoginState::SignedIn).unwrap();
    let sibling_snap = sibling.await.unwrap();
    assert!(matches!(
        sibling_snap.readiness,
        TargetState::Inspected(Inspection::Installed { ref version, .. }) if version.as_deref() == Some("0.176.0")
    ));

    // Trigger a forced upgrade check from v1 -> v2; triggering probe must NOT be restarted,
    // while the idle sibling profile IS invalidated back to Pending.
    let second = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(sys, true, false).await }
    });
    let r2 = install_rx.recv().await.unwrap();
    let v2 = installed("0.177.4", LoginState::Unknown);
    assert!(
        r2.send(Some(Installations {
            system: v2.clone(),
            named: v2,
        }))
        .is_ok()
    );
    let (id2, lr2) = login_rx.recv().await.unwrap();
    assert_eq!(id2, None);
    lr2.send(LoginState::SignedIn).unwrap();
    assert!(
        login_rx.try_recv().is_err(),
        "observe_installation must not restart the triggering probe"
    );
    let second_snap = second.await.unwrap();
    assert!(second_snap.seq > first_snap.seq);
    assert!(matches!(
        second_snap.readiness,
        TargetState::Inspected(Inspection::Installed { ref version, .. }) if version.as_deref() == Some("0.177.4")
    ));
    assert_eq!(
        monitor.snapshot(named).unwrap().readiness,
        TargetState::Pending,
        "idle sibling profile must be reset when installation changes"
    );
}

#[tokio::test(start_paused = true)]
async fn removed_account_is_distinct_from_paused_and_named_accounts_join_focus_recheck() {
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.supports_profiles = true;
    let ready_acct = Uuid::new_v4();
    let signed_out_acct = Uuid::new_v4();
    let removed_acct = Uuid::new_v4();
    *raw.profiles.lock().unwrap() = vec![ready_acct, signed_out_acct];
    let (probe_tx, mut probe_rx) = mpsc::unbounded_channel();
    *raw.probe_tx.lock().unwrap() = Some(probe_tx);
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));

    // Distinct paused vs removed states.
    let t_removed = HarnessTarget::profile("codex", removed_acct);
    monitor.set_target_login_state(t_removed, false, true);
    let rem_snap = monitor.probe_target(t_removed, true, false).await;
    assert_eq!(rem_snap.readiness, TargetState::Removed);
    assert!(rem_snap.removed);
    assert_eq!(
        monitor.options(t_removed, false).await.unwrap_err(),
        REMOVED_ACCOUNT_REASON
    );

    let t_paused = HarnessTarget::profile("codex", Uuid::new_v4());
    monitor.set_target_login_state(t_paused, true, true);
    let paused_snap = monitor.probe_target(t_paused, true, false).await;
    assert_eq!(paused_snap.readiness, TargetState::Paused);
    assert_eq!(
        monitor.options(t_paused, false).await.unwrap_err(),
        PAUSED_ACCOUNT_REASON
    );

    // Seed system=Ready, ready_acct=Ready, signed_out_acct=SignedOut.
    let sys = HarnessTarget::system("codex");
    let t_ready = HarnessTarget::profile("codex", ready_acct);
    let t_out = HarnessTarget::profile("codex", signed_out_acct);
    let seed = |target| {
        let m = monitor.clone();
        tokio::spawn(async move { m.probe_target(target, false, false).await })
    };
    let h1 = seed(sys);
    let h2 = seed(t_ready);
    let h3 = seed(t_out);
    for _ in 0..3 {
        let (t, r) = probe_rx.recv().await.unwrap();
        let login = if t == t_out {
            LoginState::SignedOut
        } else {
            LoginState::SignedIn
        };
        assert!(
            r.send(TargetProbe {
                inspection: installed("0.177.4", login),
                usage: None,
                options: None,
            })
            .is_ok()
        );
    }
    let _ = (h1.await.unwrap(), h2.await.unwrap(), h3.await.unwrap());

    // Focus recheck probes signed_out_acct and skips Ready system + Ready named account.
    let focus = tokio::spawn({
        let m = monitor.clone();
        async move { m.recheck_on_focus().await }
    });
    let (target, reply) = probe_rx.recv().await.unwrap();
    assert_eq!(target, t_out);
    assert!(probe_rx.try_recv().is_err());
    assert!(
        reply
            .send(TargetProbe {
                inspection: installed("0.177.4", LoginState::SignedIn),
                usage: None,
                options: None,
            })
            .is_ok()
    );
    let results = focus.await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].target, t_out);

    // Add-account notification registers newly discovered profile and wakes subscribers.
    let wake = monitor.subscribe_wake();
    let added_acct = Uuid::new_v4();
    adapter.profiles.lock().unwrap().push(added_acct);
    let added = monitor.notify_profiles_changed("codex");
    assert_eq!(added, vec![HarnessTarget::profile("codex", added_acct)]);
    assert!(wake.has_changed().unwrap());

    // Advance past READINESS_TTL so deadline check stays exercised.
    advance(READINESS_TTL + READINESS_RETRY_DELAY).await;
}

#[tokio::test]
async fn supervisor_forwards_live_rate_limits_into_host_monitor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let chat = Workspace::open(&path)
        .unwrap()
        .create_chat(
            None,
            NewChat {
                title: Some("live-rate".to_owned()),
                harness: "codex".to_owned(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let fake = crate::testing::FakeAdapter::codex();
    let host = ChatHost::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![Arc::new(fake.clone())],
    )
    .unwrap();
    let target = HarnessTarget::system("codex");
    let (_, mut snaps) = host.monitor().snapshot_and_subscribe();
    let mut changed = host.changed();

    host.send(&chat.id, None, "hello", SendMode::Auto)
        .await
        .unwrap();
    tokio::time::timeout(
        Duration::from_secs(5),
        changed.wait_for(|_| host.running_chat_ids().contains(&chat.id)),
    )
    .await
    .expect("fake runtime should open")
    .unwrap();
    let observed_at = 2_000_u64;
    let before_emit = Instant::now();
    let emitted = fake
        .emit(EventKind::RateLimitsUpdated(LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: true,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: Some(3300),
                resets_at: Some(observed_at + 3600),
                scope: Some(UsageScope::Account),
            }],
            observed_at,
        }))
        .await;
    assert!(
        emitted,
        "expected active fake runtime to receive live rate limit"
    );
    let snap = tokio::time::timeout(Duration::from_secs(2), snaps.recv())
        .await
        .expect("supervisor should forward RateLimitsUpdated to HarnessMonitor")
        .unwrap();
    let after_emit = Instant::now();
    assert_eq!(snap.target, target);
    assert_eq!(snap.usage.unwrap().usage.windows[0].used_percent, 33.0);
    let next_at = host
        .monitor()
        .next_usage_refresh_at(&[target], after_emit)
        .unwrap();
    assert!(next_at >= before_emit + USAGE_CACHE_TTL);
    assert!(next_at <= after_emit + USAGE_CACHE_TTL);
    host.quit().await;
}

#[tokio::test(start_paused = true)]
async fn usage_retention_expires_after_15m_and_failure_backoff_caps_at_max() {
    let adapter = Arc::new(ScriptedMonitorAdapter::new(&CODEX));
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));
    let sys = HarnessTarget::system("codex");

    // Seed Reported usage with reset sooner than 3m to verify next_success_delay.
    *adapter.next_usage.lock().unwrap() =
        Some(reported_usage("id-1", "Session", 30.0, 1_000, Some(1_045)));
    let _ = monitor.read_usage(sys, false).await;
    assert_eq!(
        monitor.next_usage_refresh_at(&[sys], Instant::now()),
        Some(Instant::now() + Duration::from_secs(45))
    );

    // Advance past USAGE_DISPLAY_TTL (15m): retained_previous expires on Unavailable.
    *adapter.next_usage.lock().unwrap() = Some(HarnessUsage {
        identity: Some("id-1".to_owned()),
        plan: Some("plan".to_owned()),
        ..HarnessUsage::empty(UsageState::Unavailable)
    });
    advance(USAGE_DISPLAY_TTL + Duration::from_secs(1)).await;
    let mut updates = monitor.subscribe_usage();
    let failed = monitor.read_usage(sys, true).await;
    assert_eq!(failed.state, UsageState::Unavailable);
    let update = updates.recv().await.unwrap();
    assert!(
        update.previous.is_none(),
        "retained previous must expire after 15m"
    );

    // Backoff progresses 60s -> 120s -> 240s -> ... -> capped at USAGE_FAILURE_BACKOFF_MAX (15m).
    let expected_secs = [60u64, 120, 240, 480, 900, 900];
    for secs in expected_secs {
        let now = Instant::now();
        let next = monitor.next_usage_refresh_at(&[sys], now).unwrap();
        assert_eq!(next - now, Duration::from_secs(secs));
        let _ = monitor.read_usage(sys, true).await;
    }
}

#[tokio::test(start_paused = true)]
async fn stale_usage_worker_cannot_overwrite_newer_combined_probe_or_live_update() {
    let raw = ScriptedMonitorAdapter::new(&CODEX);
    let (usage_tx, mut usage_rx) = mpsc::unbounded_channel();
    *raw.usage_tx.lock().unwrap() = Some(usage_tx);
    let (probe_tx, mut probe_rx) = mpsc::unbounded_channel();
    *raw.probe_tx.lock().unwrap() = Some(probe_tx);
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter],
        Arc::new(Locator::in_memory()),
    ));
    let sys = HarnessTarget::system("codex");

    // 1. Start a cold usage read, then settle a non-SignedIn combined probe.
    let stale_task = tokio::spawn({
        let m = monitor.clone();
        async move { m.read_usage(sys, true).await }
    });
    let (_, stale_reply) = usage_rx.recv().await.unwrap();
    let probe_task = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(sys, true, true).await }
    });
    let (_, probe_reply) = probe_rx.recv().await.unwrap();
    assert!(
        probe_reply
            .send(TargetProbe {
                inspection: installed("0.177.4", LoginState::SignedOut),
                usage: Some(HarnessUsage::empty(UsageState::SignedOut)),
                options: None,
            })
            .is_ok()
    );
    let _ = probe_task.await.unwrap();
    let _ = stale_reply.send(reported_usage("id-1", "Session", 5.0, 1_000, None));
    let _ = stale_task.await.unwrap();
    assert_eq!(
        monitor.cached_usage(sys).unwrap().state,
        UsageState::SignedOut,
        "stale usage worker must not overwrite SignedOut combined probe"
    );

    // Live rate-limit update is rejected while SignedOut.
    let (_, mut snaps) = monitor.snapshot_and_subscribe();
    monitor.ingest_live_rate_limits(
        sys,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: true,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: Some(2000),
                resets_at: Some(2_000),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 1_500,
        },
    );
    assert!(snaps.try_recv().is_err());

    // 2. Start a cold usage read returning Unavailable, then settle a SignedIn Reported combined probe.
    let stale_unavail = tokio::spawn({
        let m = monitor.clone();
        async move { m.read_usage(sys, true).await }
    });
    let (_, stale_unavail_reply) = usage_rx.recv().await.unwrap();
    let probe_ok = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(sys, true, true).await }
    });
    let (_, probe_ok_reply) = probe_rx.recv().await.unwrap();
    assert!(
        probe_ok_reply
            .send(TargetProbe {
                inspection: installed("0.177.4", LoginState::SignedIn),
                usage: Some(reported_usage("id-1", "Session", 22.0, 2_000, None)),
                options: None,
            })
            .is_ok()
    );
    let _ = probe_ok.await.unwrap();
    let _ = stale_unavail_reply.send(HarnessUsage::empty(UsageState::Unavailable));
    let _ = stale_unavail.await.unwrap();
    assert_eq!(
        monitor.cached_usage(sys).unwrap().state,
        UsageState::Reported
    );
    assert_eq!(
        monitor.cached_usage(sys).unwrap().windows[0].used_percent,
        22.0
    );

    // 3. Stale live rate-limit (observed_at < read_at) is ignored.
    let (_, mut live_snaps) = monitor.snapshot_and_subscribe();
    monitor.ingest_live_rate_limits(
        sys,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: true,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: Some(9900),
                resets_at: Some(3_000),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 1_999,
        },
    );
    assert!(live_snaps.try_recv().is_err());

    // 4. Cold usage read started before live update cannot overwrite newer live reading.
    let pre_live = tokio::spawn({
        let m = monitor.clone();
        async move { m.read_usage(sys, true).await }
    });
    let (_, pre_live_reply) = usage_rx.recv().await.unwrap();
    monitor.ingest_live_rate_limits(
        sys,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: true,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: Some(5500),
                resets_at: Some(4_000),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 2_500,
        },
    );
    let _ = pre_live_reply.send(reported_usage("id-1", "Session", 10.0, 2_100, None));
    let _ = pre_live.await.unwrap();
    assert_eq!(
        monitor.cached_usage(sys).unwrap().windows[0].used_percent,
        55.0
    );

    // 5. After a transient Unavailable read leaves newer retained_previous, an older live update
    // (observed_at < retained_previous.read_at) must still be ignored.
    let unavail = tokio::spawn({
        let m = monitor.clone();
        async move { m.read_usage(sys, true).await }
    });
    let (_, unavail_reply) = usage_rx.recv().await.unwrap();
    let _ = unavail_reply.send(HarnessUsage {
        identity: Some("id-1".to_owned()),
        plan: Some("plan".to_owned()),
        ..HarnessUsage::empty(UsageState::Unavailable)
    });
    let _ = unavail.await.unwrap();
    assert_eq!(
        monitor.cached_usage(sys).unwrap().state,
        UsageState::Unavailable
    );
    let (_, mut retained_snaps) = monitor.snapshot_and_subscribe();
    monitor.ingest_live_rate_limits(
        sys,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: true,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: Some(9000),
                resets_at: Some(4_000),
                scope: Some(UsageScope::Account),
            }],
            observed_at: 2_499,
        },
    );
    assert!(retained_snaps.try_recv().is_err());
    assert_eq!(
        monitor.cached_usage(sys).unwrap().state,
        UsageState::Unavailable
    );
}

#[tokio::test(start_paused = true)]
async fn noop_live_rate_limit_update_does_not_refresh_timer_or_emit_snapshot() {
    let adapter = Arc::new(ScriptedMonitorAdapter::new(&CLAUDE_CODE));
    *adapter.next_usage.lock().unwrap() = Some(reported_usage(
        "claude-id",
        "Session",
        10.0,
        1_000,
        Some(1_100),
    ));
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter],
        Arc::new(Locator::in_memory()),
    ));
    let claude = HarnessTarget::system("claude-code");
    let _ = monitor.read_usage(claude, false).await;
    let before_next = monitor
        .next_usage_refresh_at(&[claude], Instant::now())
        .unwrap();
    let (_, mut snaps) = monitor.snapshot_and_subscribe();

    monitor.ingest_live_rate_limits(
        claude,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: false,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: None,
                resets_at: None,
                scope: None,
            }],
            observed_at: 1_050,
        },
    );
    monitor.ingest_live_rate_limits(
        claude,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: false,
            windows: vec![LiveUsageWindow {
                label: "Session".to_owned(),
                used_percent_x100: None,
                resets_at: None,
                scope: Some(UsageScope::Account),
            }],
            observed_at: 1_055,
        },
    );
    monitor.ingest_live_rate_limits(
        claude,
        LiveRateLimitUpdate {
            status: Some(RateLimitStatus::Allowed),
            replaces_all: true,
            windows: Vec::new(),
            observed_at: 1_060,
        },
    );
    assert!(snaps.try_recv().is_err());
    assert_eq!(
        monitor.next_usage_refresh_at(&[claude], Instant::now()),
        Some(before_next)
    );
    assert_eq!(monitor.cached_usage(claude).unwrap().read_at, Some(1_000));
}

#[tokio::test(start_paused = true)]
async fn invalidation_marks_catalog_stale_and_non_signed_in_target_honors_readiness_ttl() {
    let adapter = Arc::new(ScriptedMonitorAdapter::new(&CODEX));
    *adapter.next_options.lock().unwrap() = Some(Ok(sample_options("m-1")));
    *adapter.next_probe.lock().unwrap() = Some(TargetProbe {
        inspection: installed("0.177.4", LoginState::SignedOut),
        usage: None,
        options: None,
    });
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));
    let sys = HarnessTarget::system("codex");

    // Seed options, then verify invalidate_target marks catalog.stale = true.
    let _ = monitor.options(sys, false).await.unwrap();
    assert!(!monitor.snapshot(sys).unwrap().catalog.stale);
    monitor.invalidate_target(sys);
    assert!(monitor.snapshot(sys).unwrap().catalog.stale);

    // Removed target clears catalog options and version.
    monitor.set_target_login_state(sys, false, true);
    let removed = monitor.snapshot(sys).unwrap();
    assert!(removed.catalog.options.is_none());
    assert!(removed.catalog.version.is_none());
    assert!(!removed.catalog.stale);

    // Non-SignedIn target with usage=None honors READINESS_TTL on probe_target(false, true).
    monitor.set_target_login_state(sys, false, false);
    let calls_before = adapter.inspect_calls.load(Ordering::SeqCst);
    let _ = monitor.probe_target(sys, false, true).await;
    let _ = monitor.probe_target(sys, false, true).await;
    assert_eq!(
        adapter.inspect_calls.load(Ordering::SeqCst),
        calls_before + 1,
        "non-SignedIn target must reuse cached readiness within TTL"
    );
}

#[tokio::test(start_paused = true)]
async fn combined_adapter_distinct_system_and_named_executables_and_force_refresh_all() {
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.supports_profiles = true;
    raw.combines = true;
    let named_id = Uuid::new_v4();
    let paused_id = Uuid::new_v4();
    *raw.profiles.lock().unwrap() = vec![named_id, paused_id];
    let (probe_tx, mut probe_rx) = mpsc::unbounded_channel();
    *raw.probe_tx.lock().unwrap() = Some(probe_tx);
    let path_calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&path_calls);
    let locator = Arc::new(Locator::with_path_refresher(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Some("/refreshed/bin".to_owned())
    })));
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(vec![adapter.clone()], locator));

    let sys = HarnessTarget::system("codex");
    let named = HarnessTarget::profile("codex", named_id);
    let paused = HarnessTarget::profile("codex", paused_id);
    monitor.set_target_login_state(paused, true, false);

    // Seed a failed options error on sys and confirm force_refresh_all leaves catalog.error intact.
    *adapter.next_options.lock().unwrap() = Some(Err("catalog down".to_owned()));
    assert!(monitor.options(sys, false).await.is_err());
    assert_eq!(
        monitor.snapshot(sys).unwrap().catalog.error.as_deref(),
        Some("catalog down")
    );

    // Two overlapping force_refresh_all calls coalesce into one batch, refresh PATH once,
    // skip the paused profile, and let system (0.168.0) and named (0.177.4) coexist without resets.
    let f1 = tokio::spawn({
        let m = monitor.clone();
        async move { m.force_refresh_all().await }
    });
    let f2 = tokio::spawn({
        let m = monitor.clone();
        async move { m.force_refresh_all().await }
    });
    let mut seen = HashSet::new();
    for _ in 0..2 {
        let (target, reply) = probe_rx.recv().await.unwrap();
        seen.insert(target);
        let version = if target == sys { "0.168.0" } else { "0.177.4" };
        let path = if target == sys {
            "/system/codex"
        } else {
            "/managed/codex"
        };
        assert!(
            reply
                .send(TargetProbe {
                    inspection: Inspection::Installed {
                        executable: PathBuf::from(path),
                        version: Some(version.to_owned()),
                        login: LoginState::SignedIn,
                        capabilities: cap(),
                    },
                    usage: Some(reported_usage("id-1", "Session", 10.0, 1_000, None)),
                    options: None,
                })
                .is_ok()
        );
    }
    assert!(
        probe_rx.try_recv().is_err(),
        "paused profile must be skipped"
    );
    assert_eq!(seen, HashSet::from([sys, named]));
    let _ = (f1.await.unwrap(), f2.await.unwrap());
    assert_eq!(path_calls.load(Ordering::SeqCst), 1);
    assert!(matches!(
        monitor.snapshot(sys).unwrap().readiness,
        TargetState::Inspected(Inspection::Installed { ref version, .. }) if version.as_deref() == Some("0.168.0")
    ));
    assert!(matches!(
        monitor.snapshot(named).unwrap().readiness,
        TargetState::Inspected(Inspection::Installed { ref version, .. }) if version.as_deref() == Some("0.177.4")
    ));
    assert_eq!(
        monitor.snapshot(sys).unwrap().catalog.error.as_deref(),
        Some("catalog down"),
        "force_refresh_all must not wipe catalog.error when probe returns no options"
    );

    // Transient named ProbeFailed must NOT reset the system target.
    let fail_named = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(named, true, false).await }
    });
    let (ft, fr) = probe_rx.recv().await.unwrap();
    assert_eq!(ft, named);
    assert!(
        fr.send(TargetProbe {
            inspection: Inspection::ProbeFailed {
                reason: "busy signing in".to_owned(),
            },
            usage: None,
            options: None,
        })
        .is_ok()
    );
    let _ = fail_named.await.unwrap();
    assert!(matches!(
        monitor.snapshot(sys).unwrap().readiness,
        TargetState::Inspected(Inspection::Installed { ref version, .. }) if version.as_deref() == Some("0.168.0")
    ));
}

#[tokio::test(start_paused = true)]
async fn reset_preserving_active_probe_without_fingerprint_does_not_strand_usage_executable() {
    struct NoFingerprintAdapter {
        inner: ScriptedMonitorAdapter,
    }
    #[async_trait]
    impl HarnessAdapter for NoFingerprintAdapter {
        fn harness(&self) -> Harness {
            self.inner.harness()
        }
        fn combines_readiness_and_usage(&self) -> bool {
            true
        }
        fn installation_fingerprint(&self) -> Option<u64> {
            None
        }
        async fn probe_target(&self, target: HarnessTarget) -> TargetProbe {
            self.inner.probe_target(target).await
        }
        async fn inspect(&self) -> Inspection {
            self.inner.inspect().await
        }
        async fn open(&self, request: OpenRequest) -> Result<OpenedRuntime, Problem> {
            self.inner.open(request).await
        }
    }

    let inner = ScriptedMonitorAdapter::new(&CODEX);
    *inner.next_probe.lock().unwrap() = Some(TargetProbe {
        inspection: Inspection::Installed {
            executable: PathBuf::from("/fake/v1"),
            version: Some("0.176.0".to_owned()),
            login: LoginState::SignedIn,
            capabilities: cap(),
        },
        usage: None,
        options: None,
    });
    let adapter = Arc::new(NoFingerprintAdapter { inner });
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));
    let sys = HarnessTarget::system("codex");
    let _ = monitor.probe_target(sys, true, false).await;
    // Simulate a previously bound executable that `reset_preserving_active_probe` invalidates.
    monitor.bind_usage_executable(sys, PathBuf::from("/fake/v1"), 1);
    *adapter.inner.next_probe.lock().unwrap() = Some(TargetProbe {
        inspection: Inspection::Installed {
            executable: PathBuf::from("/fake/v2"),
            version: Some("0.177.4".to_owned()),
            login: LoginState::SignedIn,
            capabilities: cap(),
        },
        usage: None,
        options: None,
    });
    let _ = monitor.probe_target(sys, true, false).await;
    assert_eq!(
        monitor.due_usage_targets(&[sys], Instant::now()),
        vec![sys],
        "usage_executable must not remain stranded at Invalidated when fingerprint is None"
    );
}

#[tokio::test(start_paused = true)]
async fn recheck_on_focus_rediscovers_not_installed_system_and_named_profiles_and_skips_paused_removed()
 {
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.supports_profiles = true;
    let named_missing = Uuid::new_v4();
    let named_paused = Uuid::new_v4();
    let named_removed = Uuid::new_v4();
    *raw.profiles.lock().unwrap() = vec![named_missing, named_paused, named_removed];
    *raw.next_probe.lock().unwrap() = Some(TargetProbe {
        inspection: Inspection::NotInstalled,
        usage: None,
        options: None,
    });
    let path_calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&path_calls);
    let locator = Arc::new(Locator::with_path_refresher(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Some("/newly-installed/bin".to_owned())
    })));
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(vec![adapter.clone()], locator));

    let sys = HarnessTarget::system("codex");
    let t_missing = HarnessTarget::profile("codex", named_missing);
    let t_paused = HarnessTarget::profile("codex", named_paused);
    let t_removed = HarnessTarget::profile("codex", named_removed);
    let _ = monitor.probe_target(sys, true, false).await;
    let _ = monitor.probe_target(t_missing, true, false).await;
    monitor.set_target_login_state(t_paused, true, false);
    monitor.set_target_login_state(t_removed, false, true);

    *adapter.next_probe.lock().unwrap() = Some(TargetProbe {
        inspection: installed("0.177.4", LoginState::SignedIn),
        usage: None,
        options: None,
    });
    let results = monitor.recheck_on_focus().await;
    assert_eq!(path_calls.load(Ordering::SeqCst), 1);
    let probed: HashSet<HarnessTarget> = results.into_iter().map(|s| s.target).collect();
    assert_eq!(probed, HashSet::from([sys, t_missing]));
    assert!(matches!(
        monitor.snapshot(t_missing).unwrap().readiness,
        TargetState::Inspected(Inspection::Installed {
            login: LoginState::SignedIn,
            ..
        })
    ));
}

#[tokio::test(start_paused = true)]
async fn tick_due_skips_cold_paint_system_targets_and_retries_catalog_errors() {
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.supports_profiles = true;
    raw.combines = false;
    let work = Uuid::new_v4();
    let catalog_ok = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (login_tx, mut login_rx) = mpsc::unbounded_channel();
    *raw.login_tx.lock().unwrap() = Some(login_tx);
    *raw.profiles.lock().unwrap() = vec![work];
    struct CatalogSwitchAdapter {
        inner: ScriptedMonitorAdapter,
        catalog_ok: Arc<std::sync::atomic::AtomicBool>,
    }
    #[async_trait]
    impl HarnessAdapter for CatalogSwitchAdapter {
        fn harness(&self) -> Harness {
            self.inner.harness()
        }
        fn supports_profiles(&self) -> bool {
            true
        }
        fn combines_readiness_and_usage(&self) -> bool {
            false
        }
        fn usage_profiles(&self) -> std::io::Result<(Vec<Uuid>, Option<Uuid>)> {
            if self.catalog_ok.load(Ordering::SeqCst) {
                self.inner.usage_profiles()
            } else {
                Err(std::io::ErrorKind::PermissionDenied.into())
            }
        }
        async fn inspect_installation(&self) -> Option<Installations> {
            let insp = installed("0.177.4", LoginState::Unknown);
            Some(Installations {
                system: insp.clone(),
                named: insp,
            })
        }
        async fn inspect_login(&self, path: &Path, id: Option<Uuid>) -> LoginState {
            self.inner.inspect_login(path, id).await
        }
        async fn inspect(&self) -> Inspection {
            self.inner.inspect().await
        }
        async fn open(&self, request: OpenRequest) -> Result<OpenedRuntime, Problem> {
            self.inner.open(request).await
        }
    }

    let locator = Arc::new(Locator::in_memory());
    let adapter = Arc::new(CatalogSwitchAdapter {
        inner: raw,
        catalog_ok: catalog_ok.clone(),
    });
    let monitor = Arc::new(HarnessMonitor::new(vec![adapter], locator));
    let sys = HarnessTarget::system("codex");
    let named = HarnessTarget::profile("codex", work);

    // Without ever probing `sys`, tick_due must NOT auto-probe `sys` (only default `work`).
    assert!(monitor.tick_due(Instant::now(), false).await.is_none());
    let (id, reply) = login_rx.recv().await.unwrap();
    assert_eq!(id, Some(work));
    assert!(login_rx.try_recv().is_err());
    reply.send(LoginState::SignedIn).unwrap();
    tokio::task::yield_now().await;

    // A catalog read error resets checked non-removed profiles to Pending and schedules retry.
    catalog_ok.store(false, Ordering::SeqCst);
    let retry_at = monitor.tick_due(Instant::now(), false).await;
    assert_eq!(retry_at, Some(Instant::now() + READINESS_RETRY_DELAY));
    assert_eq!(
        monitor.snapshot(named).unwrap().readiness,
        TargetState::Pending
    );
    assert_eq!(
        monitor.snapshot(sys).unwrap().readiness,
        TargetState::Pending
    );
    assert!(login_rx.try_recv().is_err());

    // Tracking a previously unseen profile ID that is absent from the live catalog marks it Removed.
    catalog_ok.store(true, Ordering::SeqCst);
    let unknown_removed_id = Uuid::new_v4();
    let tracked = monitor.track_profiles("codex", HashSet::from([unknown_removed_id]));
    assert_eq!(tracked.len(), 1);
    assert!(tracked[0].removed);
    assert_eq!(tracked[0].readiness, TargetState::Removed);
}

#[tokio::test(start_paused = true)]
async fn probe_system_harnesses_coalesces_forced_calls_and_refreshes_path_once() {
    let raw = ScriptedMonitorAdapter::new(&CODEX);
    let (probe_tx, mut probe_rx) = mpsc::unbounded_channel();
    *raw.probe_tx.lock().unwrap() = Some(probe_tx);
    let path_calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&path_calls);
    let locator = Arc::new(Locator::with_path_refresher(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Some("/fresh/bin".to_owned())
    })));
    let monitor = Arc::new(HarnessMonitor::new(vec![Arc::new(raw)], locator));

    let f1 = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_system_harnesses(true).await }
    });
    let f2 = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_system_harnesses(true).await }
    });
    let (_target, reply) = probe_rx.recv().await.unwrap();
    assert!(
        reply
            .send(TargetProbe {
                inspection: installed("0.177.4", LoginState::SignedIn),
                usage: None,
                options: None,
            })
            .is_ok()
    );
    assert!(probe_rx.try_recv().is_err());
    let (r1, r2) = (f1.await.unwrap(), f2.await.unwrap());
    assert_eq!(r1.len(), 1);
    assert_eq!(r2.len(), 1);
    assert_eq!(path_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn force_refresh_all_non_combined_queues_usage_behind_in_flight_auto_probe() {
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.combines = false;
    let (usage_tx, mut usage_rx) = mpsc::unbounded_channel();
    *raw.usage_tx.lock().unwrap() = Some(usage_tx);
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));
    let sys = HarnessTarget::system("codex");
    let _ = monitor.probe_target(sys, true, false).await;

    let auto = tokio::spawn({
        let m = monitor.clone();
        async move { m.read_usage(sys, false).await }
    });
    let (_t1, auto_reply) = usage_rx.recv().await.unwrap();

    let forced = tokio::spawn({
        let m = monitor.clone();
        async move { m.force_refresh_all().await }
    });
    tokio::task::yield_now().await;
    assert!(usage_rx.try_recv().is_err());

    assert!(
        auto_reply
            .send(reported_usage("id", "Session", 10.0, 10, None))
            .is_ok()
    );
    assert_eq!(auto.await.unwrap().read_at, Some(10));

    let (_t2, forced_reply) = usage_rx.recv().await.unwrap();
    assert!(
        forced_reply
            .send(reported_usage("id", "Session", 20.0, 20, None))
            .is_ok()
    );
    let snaps = forced.await.unwrap();
    assert_eq!(snaps[0].usage.as_ref().unwrap().usage.read_at, Some(20));
    assert_eq!(adapter.usage_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn check_installations_invalidates_replaced_fingerprint_and_focus_refresh_keeps_ready() {
    let raw = ScriptedMonitorAdapter::new(&CODEX);
    let fp = Arc::clone(&raw.fingerprint);
    let (probe_tx, mut probe_rx) = mpsc::unbounded_channel();
    *raw.probe_tx.lock().unwrap() = Some(probe_tx);
    let (entered_tx, entered_rx) = oneshot::channel();
    let entered = Arc::new(Mutex::new(Some(entered_tx)));
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release = Arc::new(Mutex::new(release_rx));
    let locator = Arc::new(Locator::with_path_refresher(Arc::new(move || {
        if let Some(tx) = entered.lock().unwrap().take() {
            let _ = tx.send(());
        }
        let _ = release.lock().unwrap().recv();
        Some("/new/bin".to_owned())
    })));
    let monitor = Arc::new(HarnessMonitor::new(vec![Arc::new(raw)], locator));
    let sys = HarnessTarget::system("codex");

    // Seed NotInstalled, start focus refresh, turn Ready mid-await -> must stay Ready.
    let seed = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(sys, true, false).await }
    });
    let (_, r1) = probe_rx.recv().await.unwrap();
    assert!(
        r1.send(TargetProbe {
            inspection: Inspection::NotInstalled,
            usage: None,
            options: None,
        })
        .is_ok()
    );
    let _ = seed.await.unwrap();

    let focus = tokio::spawn({
        let m = monitor.clone();
        async move { m.refresh_not_installed_on_focus().await }
    });
    entered_rx.await.unwrap();

    let ready = tokio::spawn({
        let m = monitor.clone();
        async move { m.probe_target(sys, true, false).await }
    });
    let (_, r2) = probe_rx.recv().await.unwrap();
    assert!(
        r2.send(TargetProbe {
            inspection: installed("0.177.4", LoginState::SignedIn),
            usage: None,
            options: None,
        })
        .is_ok()
    );
    let _ = ready.await.unwrap();

    release_tx.send(()).unwrap();
    focus.await.unwrap();
    assert!(matches!(
        monitor.snapshot(sys).unwrap().readiness,
        TargetState::Inspected(Inspection::Installed { .. })
    ));

    // Replacing installation fingerprint invalidates back to Pending.
    fp.store(2, Ordering::SeqCst);
    monitor.check_installations().await;
    assert_eq!(
        monitor.snapshot(sys).unwrap().readiness,
        TargetState::Pending
    );
}

#[tokio::test(start_paused = true)]
async fn usage_update_preserves_login_epoch_and_non_combined_probe_refreshes_expired_usage() {
    let mut raw = ScriptedMonitorAdapter::new(&CODEX);
    raw.combines = false;
    *raw.next_usage.lock().unwrap() = Some(reported_usage("id-1", "Session", 10.0, 100, None));
    let adapter = Arc::new(raw);
    let monitor = Arc::new(HarnessMonitor::new(
        vec![adapter.clone()],
        Arc::new(Locator::in_memory()),
    ));
    let sys = HarnessTarget::system("codex");

    // Probe readiness + usage (first readiness bumps login_epoch above 0).
    let snap = monitor.probe_target(sys, false, true).await;
    assert_eq!(adapter.inspect_calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.usage_calls.load(Ordering::SeqCst), 1);
    let update = snap.usage_update().expect("usage update");
    assert!(
        monitor.usage_login_is_current(&update),
        "usage_update() must carry the slot's real login_epoch, not 0"
    );

    // Repeating probe_target(false, true) while both caches are fresh reuses both.
    let _ = monitor.probe_target(sys, false, true).await;
    assert_eq!(adapter.inspect_calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.usage_calls.load(Ordering::SeqCst), 1);

    // Advancing past USAGE_CACHE_TTL (3m) refreshes ONLY usage, not readiness.
    *adapter.next_usage.lock().unwrap() = Some(reported_usage("id-1", "Session", 45.0, 300, None));
    advance(USAGE_CACHE_TTL).await;
    let refreshed = monitor.probe_target(sys, false, true).await;
    assert_eq!(adapter.inspect_calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.usage_calls.load(Ordering::SeqCst), 2);
    assert_eq!(refreshed.usage.unwrap().usage.windows[0].used_percent, 45.0);

    // Advancing past READINESS_TTL (15m): tick_due must recheck readiness ONLY without firing
    // a parallel usage probe against the expired readiness entry.
    let gate = Arc::new(tokio::sync::Notify::new());
    let started = Arc::new(tokio::sync::Notify::new());
    let hold = Arc::new(std::sync::atomic::AtomicBool::new(false));
    struct ToggleInspectAdapter {
        inner: Arc<ScriptedMonitorAdapter>,
        hold: Arc<std::sync::atomic::AtomicBool>,
        gate: Arc<tokio::sync::Notify>,
        started: Arc<tokio::sync::Notify>,
    }
    #[async_trait]
    impl HarnessAdapter for ToggleInspectAdapter {
        fn harness(&self) -> Harness {
            self.inner.harness()
        }
        fn combines_readiness_and_usage(&self) -> bool {
            false
        }
        async fn inspect(&self) -> Inspection {
            if self.hold.load(Ordering::SeqCst) {
                self.started.notify_one();
                self.gate.notified().await;
            }
            installed("1.0.0", LoginState::SignedIn)
        }
        async fn read_usage(&self) -> HarnessUsage {
            self.inner.read_usage().await
        }
        async fn open(&self, request: OpenRequest) -> Result<OpenedRuntime, Problem> {
            self.inner.open(request).await
        }
    }
    let inner2 = Arc::new(ScriptedMonitorAdapter::new(&CODEX));
    *inner2.next_usage.lock().unwrap() = Some(reported_usage("id-2", "Session", 20.0, 500, None));
    let m2 = Arc::new(HarnessMonitor::new(
        vec![Arc::new(ToggleInspectAdapter {
            inner: inner2.clone(),
            hold: hold.clone(),
            gate: gate.clone(),
            started: started.clone(),
        })],
        Arc::new(Locator::in_memory()),
    ));
    let _ = m2.probe_target(sys, false, true).await;
    assert_eq!(inner2.usage_calls.load(Ordering::SeqCst), 1);

    advance(READINESS_TTL).await;
    hold.store(true, Ordering::SeqCst);
    let _ = m2.tick_due(Instant::now(), true).await;
    started.notified().await;
    assert_eq!(
        inner2.usage_calls.load(Ordering::SeqCst),
        1,
        "tick_due must not trigger usage while readiness is expired/rechecking"
    );
    gate.notify_waiters();
    tokio::time::sleep(Duration::from_millis(1)).await;
    let _ = m2.tick_due(Instant::now(), true).await;
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(inner2.usage_calls.load(Ordering::SeqCst), 2);
}
