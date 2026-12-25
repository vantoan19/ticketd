//! Focus-gated automatic refresh and push notifications for device-local
//! harness usage.

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use ticketd_chat_host::HarnessUsageUpdate;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use crate::chat_commands::ChatBridge;
use crate::chats::{Chats, HarnessReadiness};

/// Fired whenever a harness's cached usage entry settles. Payload: `HarnessUsageUpdate`.
pub const USAGE_EVENT: &str = "chat-harness-usage";

/// Defer the initial automatic usage probe past first paint, matching Orca's startup guard.
pub const USAGE_STARTUP_DEFER: Duration = Duration::from_secs(1);

pub fn start(app: &AppHandle) {
    let chats = app.state::<ChatBridge>().chats();
    let readiness_app = app.clone();
    let readiness_chats = chats.clone();
    let readiness_emit = app.clone();
    let readiness_events = chats.subscribe_readiness();
    tauri::async_runtime::spawn(async move {
        run_readiness_scheduler(
            readiness_chats.clone(),
            move || window_is_active(&readiness_app, &readiness_chats),
            readiness_events,
            move |update| {
                let _ = readiness_emit.emit("chat-harness-readiness", update);
            },
        )
        .await;
    });
    let active_app = app.clone();
    let active_chats = chats.clone();
    let emit_app = app.clone();
    tauri::async_runtime::spawn(async move {
        run_usage_scheduler(
            chats,
            move || window_is_active(&active_app, &active_chats),
            move |update| {
                let _ = emit_app.emit(USAGE_EVENT, update);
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

async fn run_readiness_scheduler(
    chats: Arc<Chats>,
    is_active: impl Fn() -> bool,
    mut updates: tokio::sync::broadcast::Receiver<HarnessReadiness>,
    emit: impl Fn(HarnessReadiness),
) {
    let mut wake = chats.usage_wake();
    loop {
        wake.borrow_and_update();
        let deadline = if is_active() {
            chats.refresh_due_readiness_async().await
        } else {
            None
        };
        tokio::select! {
            () = sleep_until(deadline) => {}
            changed = wake.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            event = updates.recv() => {
                match event {
                    Ok(update) => emit(update),
                    Err(RecvError::Lagged(_)) => {
                        let (snapshot, following) = chats.readiness_snapshot_and_updates();
                        updates = following;
                        for update in snapshot {
                            emit(update);
                        }
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        }
    }
}

pub(crate) async fn run_usage_scheduler<F, E>(chats: Arc<Chats>, is_active: F, emit: E)
where
    F: Fn() -> bool + Send + Sync + 'static,
    E: Fn(HarnessUsageUpdate) + Send + Sync + 'static,
{
    let mut wake = chats.usage_wake();
    let host = loop {
        wake.borrow_and_update();
        if let Some(host) = chats.started_usage_host() {
            break host;
        }
        if wake.changed().await.is_err() {
            return;
        }
    };

    let mut updates = host.subscribe_usage();
    let mut activity = host.subscribe_usage_activity();
    let mut live = host.changed();
    let mut running = host.running_chat_ids();
    let startup_ready_at = Instant::now() + USAGE_STARTUP_DEFER;
    let mut startup_done = false;

    loop {
        wake.borrow_and_update();
        // Stay suspended while quitting or restoring so a cancelled Windows installer
        // handoff (`cancel_quit`) resumes automatic refreshes when woken.
        let deadline = match host.serving() {
            Err(_) => None,
            Ok(()) => {
                let now = Instant::now();
                if now >= startup_ready_at {
                    startup_done = true;
                }
                let ready = if is_active() {
                    chats.ready_usage_targets_async(&host).await
                } else {
                    Vec::new()
                };
                if ready.is_empty() {
                    None
                } else if !startup_done {
                    Some(startup_ready_at)
                } else {
                    for id in host.due_usage_targets(&ready, now) {
                        host.trigger_target_usage(id);
                    }
                    host.next_target_usage_at(&ready, now)
                }
            }
        };

        let received = tokio::select! {
            () = sleep_until(deadline) => None,
            changed = wake.changed() => {
                if changed.is_err() {
                    return;
                }
                None
            }
            changed = activity.changed() => {
                if changed.is_err() {
                    return;
                }
                None
            }
            changed = live.wait_for(|_| host.running_chat_ids() != running) => {
                if changed.is_err() {
                    return;
                }
                running = host.running_chat_ids();
                chats.notify_usage_activity();
                None
            }
            event = updates.recv() => Some(event),
        };
        if let Some(event) = received {
            match event {
                Ok(update) => {
                    if chats.accept_usage_update_async(&host, &update).await {
                        emit(update);
                    }
                    chats.notify_usage_activity();
                }
                Err(RecvError::Lagged(_)) => {
                    let (snapshot, following) = host.usage_snapshot_and_updates();
                    updates = following;
                    for update in snapshot {
                        if chats.accept_usage_update_async(&host, &update).await {
                            emit(update);
                        }
                    }
                    chats.notify_usage_activity();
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

    use ticketd_chat_host::{
        Capabilities, Capability, Harness, HarnessAdapter, HarnessUsage, Inspection, LoginState,
        OpenRequest, OpenedRuntime, Problem, USAGE_CACHE_TTL, UsageState,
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

    #[tokio::test(start_paused = true)]
    async fn readiness_waits_at_the_boundary_until_the_desktop_refocuses() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes, _) = mpsc::unbounded_channel();
        let signed_in = Arc::new(AtomicBool::new(true));
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: signed_in.clone(),
                probes,
            })],
            Vec::new(),
            None,
        );
        chats.harnesses().await.unwrap();
        signed_in.store(false, Ordering::SeqCst);

        let active = Arc::new(AtomicBool::new(true));
        let (events, mut observed) = mpsc::unbounded_channel();
        let activity = active.clone();
        let scheduler = tokio::spawn(run_readiness_scheduler(
            chats.clone(),
            move || activity.load(Ordering::SeqCst),
            chats.subscribe_readiness(),
            move |update| {
                if update.harness_id == "codex" {
                    events.send(update.status.unwrap().status).unwrap();
                }
            },
        ));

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
        assert_eq!(
            observed.recv().await,
            Some(ticketd_chat_host::conditions::HarnessState::NotSignedIn)
        );

        scheduler.abort();
        let _ = scheduler.await;
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_lag_recovers_the_latest_status_and_only_forwards_later_changes() {
        use ticketd_chat_host::conditions::HarnessState;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes, _) = mpsc::unbounded_channel();
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: Arc::new(AtomicBool::new(true)),
                probes,
            })],
            Vec::new(),
            None,
        );
        let updates = chats.subscribe_readiness();
        for _ in 0..64 {
            chats.invalidate_harness_readiness("codex");
        }
        chats.harnesses().await.unwrap();

        let (events, mut observed) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_readiness_scheduler(
            chats.clone(),
            || false,
            updates,
            move |update| {
                if update.harness_id == "codex" {
                    events
                        .send(update.status.map(|status| status.status))
                        .unwrap();
                }
            },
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
        use ticketd_chat_host::conditions::HarnessState;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes, mut pending) = mpsc::unbounded_channel();
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: Arc::new(AtomicBool::new(true)),
                probes,
            })],
            Vec::new(),
            None,
        );
        assert!(
            chats
                .harnesses()
                .await
                .unwrap()
                .iter()
                .any(|status| status.id == "codex" && status.status == HarnessState::Ready)
        );
        let mut readiness = chats.subscribe_readiness();
        let scheduler = tokio::spawn(run_usage_scheduler(chats.clone(), || false, |_| {}));
        tokio::task::yield_now().await;
        let read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", false).await.unwrap() }
        });
        reply(
            pending.recv().await.unwrap(),
            HarnessUsage::empty(UsageState::SignedOut),
        );
        assert_eq!(read.await.unwrap().state, UsageState::SignedOut);
        let _invalidation = readiness.recv().await.unwrap();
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
        use ticketd_chat_host::conditions::HarnessState;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes, mut pending) = mpsc::unbounded_channel();
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: Arc::new(AtomicBool::new(true)),
                probes,
            })],
            Vec::new(),
            None,
        );
        chats.harnesses().await.unwrap();
        let mut readiness = chats.subscribe_readiness();
        let scheduler = tokio::spawn(run_usage_scheduler(chats.clone(), || false, |_| {}));
        tokio::task::yield_now().await;
        let read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", false).await.unwrap() }
        });
        reply(
            pending.recv().await.unwrap(),
            HarnessUsage::empty(UsageState::IdentityUnknown),
        );
        assert_eq!(read.await.unwrap().state, UsageState::IdentityUnknown);
        let _invalidation = readiness.recv().await.unwrap();
        let updated = readiness.recv().await.unwrap().status.unwrap();
        assert_eq!(updated.status, HarnessState::SignInUnknown);
        assert!(updated.usable);
        assert!(updated.problem.is_some());
        assert!(updated.command.is_some());
        scheduler.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_usage_probe_wakes_the_scheduler_instead_of_stalling() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes, mut pending) = mpsc::unbounded_channel();
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: Arc::new(AtomicBool::new(true)),
                probes,
            })],
            Vec::new(),
            None,
        );
        chats.harnesses().await.unwrap();
        let (events, mut observed) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_usage_scheduler(
            chats.clone(),
            || true,
            move |update| {
                let _ = events.send(update);
            },
        ));
        tokio::time::advance(USAGE_STARTUP_DEFER).await;
        let first = pending.recv().await.unwrap();
        // Bump login_epoch without invalidating readiness so the first SignedOut is dropped.
        let host = chats.started_usage_host().unwrap();
        host.confirm_usage_login(ticketd_chat_host::UsageTarget::system("codex"));
        reply(first, HarnessUsage::empty(UsageState::SignedOut));

        // Scheduler must wake and spawn the next probe without hanging in pending().
        let second = tokio::time::timeout(Duration::from_secs(5), pending.recv())
            .await
            .expect("scheduler must re-schedule after a dropped usage probe")
            .unwrap();
        reply(
            second,
            HarnessUsage {
                read_at: Some(100),
                ..HarnessUsage::empty(UsageState::Reported)
            },
        );
        assert_eq!(
            observed.recv().await.unwrap().usage.state,
            UsageState::Reported
        );
        scheduler.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_usage_probe_that_started_before_a_new_login_check_cannot_revoke_readiness() {
        use ticketd_chat_host::conditions::HarnessState;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes, mut pending) = mpsc::unbounded_channel();
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: Arc::new(AtomicBool::new(true)),
                probes,
            })],
            Vec::new(),
            None,
        );
        chats.harnesses().await.unwrap();
        let (events, mut observed) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_usage_scheduler(
            chats.clone(),
            || false,
            move |update| {
                events.send(update).unwrap();
            },
        ));
        tokio::task::yield_now().await;
        let read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", false).await.unwrap() }
        });
        let older = pending.recv().await.unwrap();
        let status = chats.harnesses_with(true).await.unwrap();
        let checked = status
            .into_iter()
            .find(|status| status.id == "codex")
            .unwrap();
        assert_eq!(checked.status, HarnessState::Ready);
        let host = chats.started_usage_host().unwrap();
        assert_eq!(
            host.usage_due_harnesses(&["codex"], Instant::now()),
            ["codex"]
        );

        reply(
            older,
            HarnessUsage {
                read_at: Some(10),
                ..HarnessUsage::empty(UsageState::SignedOut)
            },
        );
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
            async move { chats.read_usage("codex", false).await.unwrap() }
        });
        reply(
            pending.recv().await.unwrap(),
            HarnessUsage {
                read_at: Some(20),
                ..HarnessUsage::empty(UsageState::SignedOut)
            },
        );
        assert_eq!(fresh.await.unwrap().state, UsageState::SignedOut);
        let accepted = observed.recv().await.unwrap();
        assert_eq!(accepted.generation, checked.usage_generation);
        assert_eq!(accepted.usage.state, UsageState::SignedOut);
        assert_eq!(accepted.usage.read_at, Some(20));
        scheduler.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn forced_readiness_settles_before_a_shared_post_click_usage_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes, mut pending) = mpsc::unbounded_channel();
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: Arc::new(AtomicBool::new(true)),
                probes,
            })],
            Vec::new(),
            None,
        );
        chats.harnesses().await.unwrap();
        let mut readiness = chats.subscribe_readiness();
        let automatic_read = tokio::spawn({
            let chats = chats.clone();
            async move { chats.read_usage("codex", false).await.unwrap() }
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
        while readiness.recv().await.unwrap().harness_id != "codex" {}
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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let (probes_tx, mut probes_rx) = mpsc::unbounded_channel();
        let signed_in = Arc::new(AtomicBool::new(true));
        let chats = Chats::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            vec![Arc::new(ControlledUsageAdapter {
                signed_in: signed_in.clone(),
                probes: probes_tx,
            })],
            Vec::new(),
            None,
        );

        let active = Arc::new(AtomicBool::new(true));
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let scheduler = tokio::spawn(run_usage_scheduler(
            chats.clone(),
            {
                let active = active.clone();
                move || active.load(Ordering::SeqCst)
            },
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

        // Unfocusing pauses background polling even past the 1-minute TTL.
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

        // While staying active, refreshes automatically again after 1 minute.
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
