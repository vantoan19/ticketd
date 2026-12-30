//! Thin window-focus and visibility signal feeder forwarding `HarnessMonitor`'s
//! monotonic per-target snapshot stream to the desktop UI.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use ticketd_chat_host::{
    HarnessSnapshot, HarnessTarget, HarnessUsageUpdate, READINESS_RETRY_DELAY,
};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use crate::chat_commands::ChatBridge;
use crate::chats::{Chats, HarnessReadiness, HarnessSnapshotView, HarnessStatus};

/// Fired whenever `HarnessMonitor` publishes a monotonic per-target snapshot.
pub const SNAPSHOT_EVENT: &str = "chat-harness-snapshot";

/// Legacy readiness push event kept until `HarnessStore` replaces split listeners.
pub const READINESS_EVENT: &str = "chat-harness-readiness";

/// Legacy usage push event kept until `HarnessStore` replaces split listeners.
pub const USAGE_EVENT: &str = "chat-harness-usage";

/// Defer the initial automatic usage probe past first paint, matching Orca's startup guard.
pub const USAGE_STARTUP_DEFER: Duration = Duration::from_secs(1);

pub fn start(app: &AppHandle) {
    let chats = app.state::<ChatBridge>().chats();
    let active_app = app.clone();
    let active_chats = chats.clone();
    let snapshot_app = app.clone();
    let readiness_app = app.clone();
    let usage_app = app.clone();
    tauri::async_runtime::spawn(async move {
        run_scheduler(
            chats,
            move || window_is_active(&active_app, &active_chats),
            move |snapshot| {
                let _ = snapshot_app.emit(SNAPSHOT_EVENT, snapshot);
            },
            move |update| {
                let _ = readiness_app.emit(READINESS_EVENT, update);
            },
            move |update| {
                let _ = usage_app.emit(USAGE_EVENT, update);
            },
        )
        .await;
    });
}

fn window_is_active(app: &AppHandle, chats: &Chats) -> bool {
    if !chats.is_focused() {
        return false;
    }
    let Some(window) = app.get_webview_window("main") else {
        return false;
    };
    window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

fn forward_snapshot(
    chats: &Chats,
    snapshot: &HarnessSnapshot,
    last_readiness: &mut HashMap<HarnessTarget, (Option<HarnessStatus>, bool)>,
    last_usage: &mut HashMap<HarnessTarget, (u64, u64)>,
    emit_snapshot: &impl Fn(HarnessSnapshotView),
    emit_readiness: &impl Fn(HarnessReadiness),
    emit_usage: &impl Fn(HarnessUsageUpdate),
) {
    let Some(view) = chats.snapshot_view(snapshot) else {
        return;
    };
    let next_readiness = (view.status.clone(), view.removed);
    let prev_readiness = last_readiness.get(&snapshot.target);
    let should_emit_readiness = prev_readiness != Some(&next_readiness)
        && (view.status.is_some()
            || view.removed
            || prev_readiness.is_some_and(|(status, _)| status.is_some()));
    if should_emit_readiness {
        last_readiness.insert(snapshot.target, next_readiness.clone());
        emit_readiness(HarnessReadiness {
            harness_id: view.harness_id,
            account_id: view.account_id,
            status: next_readiness.0,
            removed: next_readiness.1,
        });
    }

    match snapshot.usage_update() {
        Some(update) => {
            let entry = snapshot.usage.as_ref();
            let key = entry.map(|u| (u.generation, u.observation));
            if let Some(key) = key
                && last_usage.get(&snapshot.target) != Some(&key)
            {
                last_usage.insert(snapshot.target, key);
                emit_usage(update);
            }
        }
        None => {
            last_usage.remove(&snapshot.target);
        }
    }

    emit_snapshot(view);
}

pub(crate) async fn run_scheduler<F, S, R, U>(
    chats: Arc<Chats>,
    is_active: F,
    emit_snapshot: S,
    emit_readiness: R,
    emit_usage: U,
) where
    F: Fn() -> bool + Send + Sync + 'static,
    S: Fn(HarnessSnapshotView) + Send + Sync + 'static,
    R: Fn(HarnessReadiness) + Send + Sync + 'static,
    U: Fn(HarnessUsageUpdate) + Send + Sync + 'static,
{
    let mut focus_wake = chats.usage_wake();
    let host = loop {
        focus_wake.borrow_and_update();
        if let Some(host) = chats.started_usage_host() {
            break host;
        }
        if focus_wake.changed().await.is_err() {
            return;
        }
    };

    let monitor = Arc::clone(host.monitor());
    let (initial, mut snapshots) = monitor.snapshot_and_subscribe();
    let mut wake = monitor.subscribe_wake();
    let mut activity = monitor.subscribe_usage_activity();
    let mut running_changed = host.running_changed();
    let startup_ready_at = Instant::now() + USAGE_STARTUP_DEFER;
    let mut startup_done = false;
    let mut last_readiness: HashMap<HarnessTarget, (Option<HarnessStatus>, bool)> = HashMap::new();
    let mut last_usage: HashMap<HarnessTarget, (u64, u64)> = HashMap::new();

    for snapshot in &initial {
        forward_snapshot(
            &chats,
            snapshot,
            &mut last_readiness,
            &mut last_usage,
            &emit_snapshot,
            &emit_readiness,
            &emit_usage,
        );
    }

    let mut deadline: Option<Instant> = None;
    let mut needs_tick = true;

    loop {
        if needs_tick {
            focus_wake.borrow_and_update();
            wake.borrow_and_update();
            activity.borrow_and_update();
            running_changed.borrow_and_update();

            // Stay suspended while quitting or restoring so a cancelled Windows installer
            // handoff (`cancel_quit`) resumes automatic refreshes when woken.
            deadline = if host.serving().is_ok() && is_active() {
                let now = Instant::now();
                if now >= startup_ready_at {
                    startup_done = true;
                }
                let retry_live = chats.sync_live_profiles_async(&host).await;
                let mut next = monitor.tick_due(now, startup_done).await;
                if !startup_done && monitor.has_ready_usage_targets() {
                    next = Some(next.map_or(startup_ready_at, |cur| cur.min(startup_ready_at)));
                }
                if retry_live {
                    let retry_at = now + READINESS_RETRY_DELAY;
                    next = Some(next.map_or(retry_at, |cur| cur.min(retry_at)));
                }
                next
            } else {
                None
            };
            needs_tick = false;
        }

        let received = tokio::select! {
            () = sleep_until(deadline) => {
                needs_tick = true;
                None
            }
            changed = focus_wake.changed() => {
                if changed.is_err() {
                    return;
                }
                needs_tick = true;
                None
            }
            changed = wake.changed() => {
                if changed.is_err() {
                    return;
                }
                needs_tick = true;
                None
            }
            changed = activity.changed() => {
                if changed.is_err() {
                    return;
                }
                needs_tick = true;
                None
            }
            changed = running_changed.changed() => {
                if changed.is_err() {
                    return;
                }
                chats.notify_usage_activity();
                needs_tick = true;
                None
            }
            event = snapshots.recv() => Some(event),
        };
        if let Some(event) = received {
            match event {
                Ok(snapshot) => {
                    forward_snapshot(
                        &chats,
                        &snapshot,
                        &mut last_readiness,
                        &mut last_usage,
                        &emit_snapshot,
                        &emit_readiness,
                        &emit_usage,
                    );
                }
                Err(RecvError::Lagged(_)) => {
                    let (current, following) = monitor.snapshot_and_subscribe();
                    snapshots = following;
                    for snapshot in &current {
                        forward_snapshot(
                            &chats,
                            snapshot,
                            &mut last_readiness,
                            &mut last_usage,
                            &emit_snapshot,
                            &emit_readiness,
                            &emit_usage,
                        );
                    }
                }
                Err(RecvError::Closed) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicBool, Ordering};

    use ticketd_chat_host::conditions::HarnessState;
    use ticketd_chat_host::{
        Capabilities, Capability, Harness, HarnessAdapter, HarnessTarget, HarnessUsage, Inspection,
        LoginState, OpenRequest, OpenedRuntime, Problem, USAGE_CACHE_TTL, UsageState,
    };
    use ticketd_core::harnesses::CODEX;
    use ticketd_core::{Workspace, WorkspaceSession};
    use tokio::sync::{mpsc, oneshot};

    use super::*;

    struct ControlledUsageAdapter {
        signed_in: Arc<AtomicBool>,
        probes: mpsc::UnboundedSender<oneshot::Sender<HarnessUsage>>,
    }

    impl HarnessAdapter for ControlledUsageAdapter {
        fn harness(&self) -> Harness {
            &CODEX
        }

        fn inspect<'life0, 'async_trait>(
            &'life0 self,
        ) -> Pin<Box<dyn Future<Output = Inspection> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let signed_in = self.signed_in.load(Ordering::SeqCst);
            Box::pin(async move {
                Inspection::Installed {
                    executable: PathBuf::from("/usr/local/bin/codex"),
                    version: Some("1.0.0".to_owned()),
                    login: if signed_in {
                        LoginState::SignedIn
                    } else {
                        LoginState::SignedOut
                    },
                    capabilities: Capabilities {
                        steering: Capability::Unsupported {
                            reason: "test".to_owned(),
                        },
                    },
                }
            })
        }

        fn read_usage<'life0, 'async_trait>(
            &'life0 self,
        ) -> Pin<Box<dyn Future<Output = HarnessUsage> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                let (tx, rx) = oneshot::channel();
                self.probes.send(tx).unwrap();
                rx.await.unwrap()
            })
        }

        fn open<'life0, 'async_trait>(
            &'life0 self,
            _request: OpenRequest,
        ) -> Pin<Box<dyn Future<Output = Result<OpenedRuntime, Problem>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            panic!("scheduler test does not open chats")
        }
    }

    fn reported(read_at: u64) -> HarnessUsage {
        HarnessUsage {
            read_at: Some(read_at),
            ..HarnessUsage::empty(UsageState::Reported)
        }
    }

    fn reply(probe: oneshot::Sender<HarnessUsage>, usage: HarnessUsage) {
        assert!(probe.send(usage).is_ok());
    }

    fn make_chats(
        signed_in: Arc<AtomicBool>,
        probes: mpsc::UnboundedSender<oneshot::Sender<HarnessUsage>>,
    ) -> (tempfile::TempDir, Arc<Chats>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter { signed_in, probes })],
            Vec::new(),
            None,
        );
        (dir, chats)
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_waits_at_the_boundary_until_the_desktop_refocuses() {
        let (probes, _) = mpsc::unbounded_channel();
        let signed_in = Arc::new(AtomicBool::new(true));
        let (_dir, chats) = make_chats(signed_in.clone(), probes);
        chats.harnesses().await.unwrap();
        signed_in.store(false, Ordering::SeqCst);

        let active = Arc::new(AtomicBool::new(true));
        let (events, mut observed) = mpsc::unbounded_channel();
        let (snaps_tx, mut snaps_rx) = mpsc::unbounded_channel();
        let activity = active.clone();
        let scheduler = tokio::spawn(run_scheduler(
            chats.clone(),
            move || activity.load(Ordering::SeqCst),
            move |snap| {
                if snap.harness_id == "codex" {
                    let _ = snaps_tx.send((snap.seq, snap.target_seq));
                }
            },
            move |update| {
                if update.harness_id == "codex"
                    && let Some(status) = update.status
                {
                    let _ = events.send(status.status);
                }
            },
            |_| {},
        ));

        // Initial snapshot emitted on connect.
        let (s0, t0) = snaps_rx.recv().await.unwrap();
        assert_eq!(observed.recv().await, Some(HarnessState::Ready));

        tokio::time::advance(Duration::from_secs(14 * 60 + 59)).await;
        tokio::task::yield_now().await;
        assert!(observed.try_recv().is_err());
        active.store(false, Ordering::SeqCst);
        chats.notify_usage_activity();
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert!(observed.try_recv().is_err());

        active.store(true, Ordering::SeqCst);
        chats.notify_usage_activity();
        assert_eq!(observed.recv().await, Some(HarnessState::NotSignedIn));
        let (s1, t1) = snaps_rx.recv().await.unwrap();
        assert!(s1 > s0 && t1 > t0);

        scheduler.abort();
        let _ = scheduler.await;
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_lag_recovers_the_latest_status_and_only_forwards_later_changes() {
        let (probes, _) = mpsc::unbounded_channel();
        let (_dir, chats) = make_chats(Arc::new(AtomicBool::new(true)), probes);
        chats.harnesses().await.unwrap();
        let host = chats.started_usage_host().unwrap();
        let mut snaps = host.monitor().subscribe();
        for _ in 0..70 {
            chats.invalidate_harness_readiness("codex");
        }
        assert!(matches!(snaps.recv().await, Err(RecvError::Lagged(_))));

        chats.harnesses().await.unwrap();
        let (events, mut observed) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_scheduler(
            chats.clone(),
            || false,
            |_| {},
            move |update| {
                if update.harness_id == "codex" {
                    let _ = events.send(update.status.map(|status| status.status));
                }
            },
            |_| {},
        ));
        assert_eq!(observed.recv().await, Some(Some(HarnessState::Ready)));
        assert!(observed.try_recv().is_err());

        chats.invalidate_harness_readiness("codex");
        assert_eq!(observed.recv().await, Some(None));
        assert!(observed.try_recv().is_err());
        scheduler.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_system_usage_sign_out_revokes_readiness_immediately() {
        let (probes, mut pending) = mpsc::unbounded_channel();
        let (_dir, chats) = make_chats(Arc::new(AtomicBool::new(true)), probes);
        assert!(
            chats
                .harnesses()
                .await
                .unwrap()
                .iter()
                .any(|status| status.id == "codex" && status.status == HarnessState::Ready)
        );
        let (tx, mut readiness) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_scheduler(
            chats.clone(),
            || false,
            |_| {},
            move |update| {
                let _ = tx.send(update);
            },
            |_| {},
        ));
        let _initial = readiness.recv().await.unwrap();
        let read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", None, false).await.unwrap() }
        });
        reply(
            pending.recv().await.unwrap(),
            HarnessUsage::empty(UsageState::SignedOut),
        );
        assert_eq!(read.await.unwrap().state, UsageState::SignedOut);
        let updated = readiness.recv().await.unwrap().status.unwrap();
        assert_eq!(updated.status, HarnessState::NotSignedIn);
        assert!(!updated.usable);
        assert!(updated.problem.is_some());
        assert!(updated.command.is_some());
        assert!(
            chats
                .harnesses()
                .await
                .unwrap()
                .iter()
                .any(|status| status.id == "codex" && !status.usable)
        );
        scheduler.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn codex_usage_identity_unknown_keeps_harness_usable_with_problem_and_command() {
        let (probes, mut pending) = mpsc::unbounded_channel();
        let (_dir, chats) = make_chats(Arc::new(AtomicBool::new(true)), probes);
        chats.harnesses().await.unwrap();
        let (tx, mut readiness) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_scheduler(
            chats.clone(),
            || false,
            |_| {},
            move |update| {
                let _ = tx.send(update);
            },
            |_| {},
        ));
        let _initial = readiness.recv().await.unwrap();
        let read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", None, false).await.unwrap() }
        });
        reply(
            pending.recv().await.unwrap(),
            HarnessUsage::empty(UsageState::IdentityUnknown),
        );
        assert_eq!(read.await.unwrap().state, UsageState::IdentityUnknown);
        let updated = readiness.recv().await.unwrap().status.unwrap();
        assert_eq!(updated.status, HarnessState::SignInUnknown);
        assert!(updated.usable);
        assert!(updated.problem.is_some());
        assert!(updated.command.is_some());
        scheduler.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_usage_probe_wakes_the_scheduler_instead_of_stalling() {
        let (probes, mut pending) = mpsc::unbounded_channel();
        let (_dir, chats) = make_chats(Arc::new(AtomicBool::new(true)), probes);
        chats.harnesses().await.unwrap();
        let (events, mut observed) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_scheduler(
            chats.clone(),
            || true,
            |_| {},
            |_| {},
            move |update| {
                let _ = events.send(update);
            },
        ));
        tokio::time::advance(USAGE_STARTUP_DEFER).await;
        let first = pending.recv().await.unwrap();
        // Bump login_epoch without invalidating readiness so the first SignedOut is dropped.
        let host = chats.started_usage_host().unwrap();
        host.monitor()
            .confirm_usage_login(HarnessTarget::system("codex"));
        reply(first, HarnessUsage::empty(UsageState::SignedOut));

        // Scheduler must wake and spawn the next probe without hanging in pending().
        let second = tokio::time::timeout(Duration::from_secs(5), pending.recv())
            .await
            .expect("scheduler must re-schedule after a dropped usage probe")
            .unwrap();
        reply(second, reported(100));
        assert_eq!(
            observed.recv().await.unwrap().usage.state,
            UsageState::Reported
        );
        scheduler.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_usage_probe_that_started_before_a_new_login_check_cannot_revoke_readiness() {
        let (probes, mut pending) = mpsc::unbounded_channel();
        let (_dir, chats) = make_chats(Arc::new(AtomicBool::new(true)), probes);
        chats.harnesses().await.unwrap();
        let (events, mut observed) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_scheduler(
            chats.clone(),
            || false,
            |_| {},
            |_| {},
            move |update| {
                let _ = events.send(update);
            },
        ));
        tokio::task::yield_now().await;
        let read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", None, false).await.unwrap() }
        });
        let older = pending.recv().await.unwrap();
        let status = chats.harnesses_with(true).await.unwrap();
        let checked = status
            .into_iter()
            .find(|status| status.id == "codex")
            .unwrap();
        assert_eq!(checked.status, HarnessState::Ready);
        let host = chats.started_usage_host().unwrap();
        let codex = HarnessTarget::system("codex");
        assert_eq!(
            host.monitor().due_usage_targets(&[codex], Instant::now()),
            [codex]
        );

        reply(older, reported(10).with_state(UsageState::SignedOut));
        assert_eq!(read.await.unwrap().state, UsageState::Unavailable);
        assert!(chats.cached_usages().is_empty());
        assert!(observed.try_recv().is_err());
        assert!(
            chats
                .harnesses()
                .await
                .unwrap()
                .iter()
                .any(|status| status.id == "codex" && status.status == HarnessState::Ready)
        );

        let fresh = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", None, false).await.unwrap() }
        });
        reply(
            pending.recv().await.unwrap(),
            reported(20).with_state(UsageState::SignedOut),
        );
        assert_eq!(fresh.await.unwrap().state, UsageState::SignedOut);
        let accepted = observed.recv().await.unwrap();
        assert_eq!(accepted.generation, checked.usage_generation);
        assert_eq!(accepted.usage.state, UsageState::SignedOut);
        assert_eq!(accepted.usage.read_at, Some(20));
        scheduler.abort();
    }

    trait WithState {
        fn with_state(self, state: UsageState) -> Self;
    }

    impl WithState for HarnessUsage {
        fn with_state(mut self, state: UsageState) -> Self {
            self.state = state;
            self
        }
    }

    #[tokio::test(start_paused = true)]
    async fn forced_readiness_settles_before_a_shared_post_click_usage_read() {
        let (probes, mut pending) = mpsc::unbounded_channel();
        let (_dir, chats) = make_chats(Arc::new(AtomicBool::new(true)), probes);
        chats.harnesses().await.unwrap();
        let host = chats.started_usage_host().unwrap();
        let mut snaps = host.monitor().subscribe();
        let automatic_read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", None, false).await.unwrap() }
        });
        let automatic = pending.recv().await.unwrap();

        let first = tokio::spawn({
            let chats = chats.clone();
            async move { chats.force_refresh_harnesses().await.unwrap() }
        });
        let second = tokio::spawn({
            let chats = chats.clone();
            async move { chats.force_refresh_harnesses().await.unwrap() }
        });
        while snaps.recv().await.unwrap().target.harness_id != "codex" {}
        assert!(!first.is_finished());
        assert!(pending.try_recv().is_err());
        reply(automatic, reported(10));
        assert_eq!(automatic_read.await.unwrap().read_at, Some(10));

        let after_click = pending.recv().await.unwrap();
        assert!(!second.is_finished());
        reply(after_click, reported(20));
        first.await.unwrap();
        second.await.unwrap();
        let latest = chats
            .cached_usages()
            .into_iter()
            .find(|update| update.harness_id == "codex")
            .unwrap();
        assert_eq!(latest.usage.read_at, Some(20));
        assert!(pending.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn defers_startup_refreshes_when_active_and_pauses_when_inactive() {
        let (probes_tx, mut probes_rx) = mpsc::unbounded_channel();
        let signed_in = Arc::new(AtomicBool::new(true));
        let (_dir, chats) = make_chats(signed_in.clone(), probes_tx);

        let active = Arc::new(AtomicBool::new(true));
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_scheduler(
            chats.clone(),
            {
                let active = active.clone();
                move || active.load(Ordering::SeqCst)
            },
            |_| {},
            |_| {},
            move |update| {
                let _ = events_tx.send(update);
            },
        ));

        // Discover ready harnesses and start the host.
        let statuses = chats.harnesses().await.unwrap();
        assert!(statuses.iter().any(|h| h.id == "codex"));

        // Deferred for 1 second after startup.
        tokio::time::advance(USAGE_STARTUP_DEFER - Duration::from_millis(10)).await;
        tokio::task::yield_now().await;
        assert!(probes_rx.try_recv().is_err());

        // Fires once startup defer elapses and publishes the update.
        tokio::time::advance(Duration::from_millis(10)).await;
        reply(probes_rx.recv().await.unwrap(), reported(100));
        let first = events_rx.recv().await.unwrap();
        assert_eq!(first.harness_id, "codex");
        assert_eq!(first.usage.read_at, Some(100));

        // Unfocusing pauses background polling even past the 3-minute TTL.
        active.store(false, Ordering::SeqCst);
        chats.notify_usage_activity();
        tokio::time::advance(USAGE_CACHE_TTL * 3).await;
        tokio::task::yield_now().await;
        assert!(probes_rx.try_recv().is_err());

        // Refocusing immediately catches up the stale harness.
        active.store(true, Ordering::SeqCst);
        chats.notify_usage_activity();
        reply(probes_rx.recv().await.unwrap(), reported(200));
        let second = events_rx.recv().await.unwrap();
        assert_eq!(second.usage.read_at, Some(200));

        // While staying active, refreshes automatically again after 3 minutes.
        tokio::time::advance(USAGE_CACHE_TTL - Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert!(probes_rx.try_recv().is_err());

        tokio::time::advance(Duration::from_secs(1)).await;
        reply(probes_rx.recv().await.unwrap(), reported(300));
        let third = events_rx.recv().await.unwrap();
        assert_eq!(third.usage.read_at, Some(300));

        // Signing out invalidates the cache; signing back in triggers a fresh probe immediately.
        signed_in.store(false, Ordering::SeqCst);
        let _ = chats.harnesses_with(true).await.unwrap();
        assert!(chats.cached_usages().is_empty());

        signed_in.store(true, Ordering::SeqCst);
        let _ = chats.harnesses_with(true).await.unwrap();
        reply(probes_rx.recv().await.unwrap(), reported(400));
        let fourth = events_rx.recv().await.unwrap();
        assert_eq!(fourth.usage.read_at, Some(400));

        // Quitting suspends automatic refreshes so no probes run after quit.
        let _ = chats.quit().await;
        tokio::time::advance(USAGE_CACHE_TTL * 3).await;
        tokio::task::yield_now().await;
        assert!(probes_rx.try_recv().is_err());

        scheduler.abort();
        let _ = scheduler.await;
    }
}
