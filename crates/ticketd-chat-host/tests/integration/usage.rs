//! Subscription usage caching, coalescing, backoff, invalidation, and force refresh
//! through `ChatHost` with controlled probes and paused Tokio time.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;

use ticketd_chat_host::{
    ChatHost, Harness, HarnessAdapter, HarnessTarget, HarnessUsage, Inspection, OpenRequest,
    OpenedRuntime, Problem, USAGE_CACHE_TTL, USAGE_FAILURE_BACKOFF_MAX, UsageState,
};
use ticketd_core::harnesses::{CLAUDE_CODE, CODEX};
use ticketd_core::{Workspace, WorkspaceSession};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

struct UsageAdapter {
    harness: Harness,
    probes: mpsc::UnboundedSender<oneshot::Sender<HarnessUsage>>,
}

#[async_trait::async_trait]
impl HarnessAdapter for UsageAdapter {
    fn harness(&self) -> Harness {
        self.harness
    }

    async fn inspect(&self) -> Inspection {
        panic!("usage does not inspect the harness")
    }

    fn installation_fingerprint(&self) -> Option<u64> {
        Some(1)
    }

    async fn read_usage(&self) -> HarnessUsage {
        let (reply, observation) = oneshot::channel();
        self.probes.send(reply).unwrap();
        observation.await.unwrap()
    }

    async fn open(&self, _request: OpenRequest) -> Result<OpenedRuntime, Problem> {
        panic!("usage does not start a Chat")
    }
}

fn reported(read_at: u64) -> HarnessUsage {
    HarnessUsage {
        read_at: Some(read_at),
        ..HarnessUsage::empty(UsageState::Reported)
    }
}

fn unavailable() -> HarnessUsage {
    HarnessUsage::empty(UsageState::Unavailable)
}

fn reply(probe: oneshot::Sender<HarnessUsage>, usage: HarnessUsage) {
    assert!(probe.send(usage).is_ok());
}

fn assert_waiting<T>(read: Pin<&mut impl Future<Output = T>>) {
    assert!(
        read.poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
}

fn setup_host() -> (
    tempfile::TempDir,
    ChatHost,
    mpsc::UnboundedReceiver<oneshot::Sender<HarnessUsage>>,
    mpsc::UnboundedReceiver<oneshot::Sender<HarnessUsage>>,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let (codex_probes, codex_reads) = mpsc::unbounded_channel();
    let (claude_probes, claude_reads) = mpsc::unbounded_channel();
    ticketd_chat_host::test_hooks::raise_input_checkout_timeout();
    let host = ChatHost::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![
            Arc::new(UsageAdapter {
                harness: &CODEX,
                probes: codex_probes,
            }),
            Arc::new(UsageAdapter {
                harness: &CLAUDE_CODE,
                probes: claude_probes,
            }),
        ],
    )
    .unwrap();
    (dir, host, codex_reads, claude_reads)
}

#[tokio::test(start_paused = true)]
async fn overlapping_usage_reads_share_a_probe_and_cache_within_ttl() {
    let (_dir, host, mut codex_reads, mut claude_reads) = setup_host();
    let monitor = host.monitor();
    let codex = HarnessTarget::system("codex");
    let claude_target = HarnessTarget::system("claude-code");
    let mut updates = monitor.subscribe_usage();

    tokio::time::timeout(Duration::from_secs(1), async {
        let mut first = Box::pin(monitor.read_usage(codex, false));
        assert_waiting(first.as_mut());
        let codex_probe = codex_reads.recv().await.unwrap();
        drop(first);

        let mut second = Box::pin(monitor.read_usage(codex, false));
        let mut third = Box::pin(monitor.read_usage(codex, false));
        assert_waiting(second.as_mut());
        assert_waiting(third.as_mut());

        let mut claude = Box::pin(monitor.read_usage(claude_target, false));
        assert_waiting(claude.as_mut());
        reply(claude_reads.recv().await.unwrap(), reported(2));
        assert_eq!(claude.await.read_at, Some(2));
        let claude_event = updates.recv().await.unwrap();
        assert_eq!(claude_event.harness_id, "claude-code");
        assert_eq!(claude_event.usage.read_at, Some(2));

        assert!(codex_reads.try_recv().is_err());
        reply(codex_probe, reported(1));
        assert_eq!(second.await.read_at, Some(1));
        assert_eq!(third.await.read_at, Some(1));
        let codex_event = updates.recv().await.unwrap();
        assert_eq!(codex_event.harness_id, "codex");
        assert_eq!(codex_event.usage.read_at, Some(1));

        // Within the 3-minute TTL, cached reads return immediately without probing.
        assert_eq!(monitor.read_usage(codex, false).await.read_at, Some(1));
        assert!(codex_reads.try_recv().is_err());
        assert_eq!(monitor.cached_usage(codex).unwrap().read_at, Some(1));
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_skipped_probe_leaves_the_first_bound_usage_read_due() {
    let (_dir, host, mut reads, _) = setup_host();
    let monitor = host.monitor();
    let target = HarnessTarget::system("codex");
    let executable = PathBuf::from("codex");
    monitor.bind_usage_executable(target, executable.clone(), 1);
    monitor.invalidate_target_usage(target);

    assert_eq!(
        monitor.read_usage(target, false).await.state,
        UsageState::Unavailable
    );
    assert!(reads.try_recv().is_err());
    monitor.bind_usage_executable(target, executable, 1);
    assert_eq!(
        monitor.due_usage_targets(&[target], Instant::now()),
        [target]
    );

    let mut read = Box::pin(monitor.read_usage(target, false));
    assert_waiting(read.as_mut());
    reply(reads.recv().await.unwrap(), reported(10));
    assert_eq!(read.await.read_at, Some(10));
}

#[tokio::test(start_paused = true)]
async fn a_new_login_check_clears_an_earlier_auth_failure_and_leaves_usage_due() {
    let (_dir, host, mut reads, _) = setup_host();
    let monitor = host.monitor();
    let target = HarnessTarget::system("codex");
    let mut updates = monitor.subscribe_usage();
    let mut read = Box::pin(monitor.read_usage(target, false));
    assert_waiting(read.as_mut());
    reply(
        reads.recv().await.unwrap(),
        HarnessUsage::empty(UsageState::SignedOut),
    );
    let queued = updates.recv().await.unwrap();
    assert_eq!(queued.usage.state, UsageState::SignedOut);
    monitor.confirm_usage_login(target);

    assert_eq!(read.await.state, UsageState::Unavailable);
    assert!(!monitor.usage_login_is_current(&queued));
    assert!(monitor.cached_usages().is_empty());
    assert_eq!(
        monitor.due_usage_targets(&[target], Instant::now()),
        [target]
    );
}

#[tokio::test(start_paused = true)]
async fn only_the_latest_usage_result_can_revoke_a_login() {
    let (_dir, host, mut reads, _) = setup_host();
    let monitor = host.monitor();
    let codex = HarnessTarget::system("codex");
    let mut updates = monitor.subscribe_usage();
    let mut first = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(first.as_mut());
    let old_probe = reads.recv().await.unwrap();
    let mut follow_up = Box::pin(monitor.read_usage(codex, true));
    assert_waiting(follow_up.as_mut());

    reply(old_probe, HarnessUsage::empty(UsageState::SignedOut));
    reply(reads.recv().await.unwrap(), reported(20));
    let newer = follow_up.await;
    assert_eq!(first.await.state, UsageState::Unavailable);
    let older = updates.recv().await.unwrap();
    assert_eq!(older.usage.state, UsageState::SignedOut);
    assert!(!monitor.usage_login_is_current(&older));
    assert_eq!(monitor.invalidate_current_usage_login(&older), None);
    assert_eq!(monitor.cached_usage(codex).unwrap().read_at, newer.read_at);

    let mut read = Box::pin(monitor.read_usage(codex, true));
    assert_waiting(read.as_mut());
    reply(
        reads.recv().await.unwrap(),
        HarnessUsage::empty(UsageState::SignedOut),
    );
    assert_eq!(read.await.state, UsageState::SignedOut);
    let _reported = updates.recv().await.unwrap();
    let signed_out = updates.recv().await.unwrap();
    assert_eq!(
        monitor.invalidate_current_usage_login(&signed_out),
        Some(signed_out.generation + 1)
    );
    assert!(monitor.cached_usage(codex).is_none());
}

#[tokio::test(start_paused = true)]
async fn usage_snapshot_subscribes_only_to_readings_it_does_not_cover() {
    let (_dir, host, mut reads, _) = setup_host();
    let monitor = host.monitor();
    let codex = HarnessTarget::system("codex");
    let mut lagging = monitor.subscribe_usage();
    for reading in 1..=64 {
        let mut refresh = Box::pin(monitor.read_usage(codex, true));
        assert_waiting(refresh.as_mut());
        reply(reads.recv().await.unwrap(), reported(reading));
        refresh.await;
    }
    assert!(matches!(
        lagging.recv().await,
        Err(tokio::sync::broadcast::error::RecvError::Lagged(_))
    ));
    let (snapshot, mut following) = monitor.usage_snapshot_and_updates();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].usage.read_at, Some(64));
    assert!(following.try_recv().is_err());

    let mut refresh = Box::pin(monitor.read_usage(codex, true));
    assert_waiting(refresh.as_mut());
    reply(reads.recv().await.unwrap(), reported(65));
    assert_eq!(following.recv().await.unwrap().usage.read_at, Some(65));
    refresh.await;
}

#[tokio::test(start_paused = true)]
async fn cached_usage_is_reused_until_three_minutes() {
    let (_dir, host, mut codex_reads, _claude_reads) = setup_host();
    let monitor = host.monitor();
    let codex = HarnessTarget::system("codex");

    let mut initial = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(initial.as_mut());
    reply(codex_reads.recv().await.unwrap(), reported(10));
    assert_eq!(initial.await.read_at, Some(10));

    // At 2:59, still a cache hit.
    tokio::time::advance(Duration::from_secs(179)).await;
    assert!(
        monitor
            .due_usage_targets(&[codex], Instant::now())
            .is_empty()
    );
    assert_eq!(monitor.read_usage(codex, false).await.read_at, Some(10));
    assert!(codex_reads.try_recv().is_err());

    // At 3:00, the entry expires and triggers a new probe.
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(
        monitor.due_usage_targets(&[codex], Instant::now()),
        vec![codex]
    );
    let mut refreshed = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(refreshed.as_mut());
    reply(codex_reads.recv().await.unwrap(), reported(20));
    assert_eq!(refreshed.await.read_at, Some(20));
}

#[tokio::test(start_paused = true)]
async fn force_refresh_bypasses_fresh_cache_and_queues_after_in_flight_auto_probe() {
    let (_dir, host, mut codex_reads, _claude_reads) = setup_host();
    let monitor = host.monitor();
    let codex = HarnessTarget::system("codex");

    // Seed a fresh cached reading.
    let mut initial = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(initial.as_mut());
    reply(codex_reads.recv().await.unwrap(), reported(1));
    assert_eq!(initial.await.read_at, Some(1));

    // Force refresh bypasses the fresh cache immediately.
    let mut forced = Box::pin(monitor.read_usage(codex, true));
    assert_waiting(forced.as_mut());
    reply(codex_reads.recv().await.unwrap(), reported(2));
    assert_eq!(forced.await.read_at, Some(2));

    // Let cache expire, start an automatic probe, then issue two overlapping force refreshes.
    tokio::time::advance(USAGE_CACHE_TTL).await;
    let mut auto = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(auto.as_mut());
    let auto_probe = codex_reads.recv().await.unwrap();

    let mut forced_a = Box::pin(monitor.read_usage(codex, true));
    let mut forced_b = Box::pin(monitor.read_usage(codex, true));
    assert_waiting(forced_a.as_mut());
    assert_waiting(forced_b.as_mut());
    // Must not spawn a second concurrent OS process while the automatic probe is still active.
    assert!(codex_reads.try_recv().is_err());

    reply(auto_probe, reported(3));
    assert_eq!(auto.await.read_at, Some(3));

    // Immediately runs one follow-up forced probe shared by both forced callers.
    let follow_up = codex_reads.recv().await.unwrap();
    assert!(codex_reads.try_recv().is_err());
    reply(follow_up, reported(4));
    assert_eq!(forced_a.await.read_at, Some(4));
    assert_eq!(forced_b.await.read_at, Some(4));
    assert_eq!(monitor.cached_usage(codex).unwrap().read_at, Some(4));
}

#[tokio::test(start_paused = true)]
async fn unavailable_reads_back_off_exponentially_and_reset_on_success() {
    let (_dir, host, mut codex_reads, _claude_reads) = setup_host();
    let monitor = host.monitor();
    let codex = HarnessTarget::system("codex");

    let expected_delays = [
        Duration::from_secs(60),
        Duration::from_secs(120),
        Duration::from_secs(240),
        Duration::from_secs(480),
        USAGE_FAILURE_BACKOFF_MAX,
        USAGE_FAILURE_BACKOFF_MAX,
    ];

    for delay in expected_delays {
        let mut attempt = Box::pin(monitor.read_usage(codex, false));
        assert_waiting(attempt.as_mut());
        reply(codex_reads.recv().await.unwrap(), unavailable());
        assert_eq!(attempt.await.state, UsageState::Unavailable);

        // Still backed off 1 second before the delay elapses.
        tokio::time::advance(delay - Duration::from_secs(1)).await;
        assert!(
            monitor
                .due_usage_targets(&[codex], Instant::now())
                .is_empty()
        );
        assert_eq!(
            monitor.read_usage(codex, false).await.state,
            UsageState::Unavailable
        );
        assert!(codex_reads.try_recv().is_err());

        // Due right at the backoff deadline.
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(
            monitor.due_usage_targets(&[codex], Instant::now()),
            vec![codex]
        );
    }

    // Force refresh bypasses backoff, and a successful read resets the streak back to 60 s.
    let mut fail_again = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(fail_again.as_mut());
    reply(codex_reads.recv().await.unwrap(), unavailable());
    assert_eq!(fail_again.await.state, UsageState::Unavailable);

    let mut forced = Box::pin(monitor.read_usage(codex, true));
    assert_waiting(forced.as_mut());
    reply(codex_reads.recv().await.unwrap(), reported(99));
    assert_eq!(forced.await.read_at, Some(99));

    // Back to a normal 3-minute TTL after recovery.
    tokio::time::advance(USAGE_CACHE_TTL).await;
    assert_eq!(
        monitor.due_usage_targets(&[codex], Instant::now()),
        vec![codex]
    );
}

#[tokio::test(start_paused = true)]
async fn invalidation_drops_cached_and_in_flight_readings() {
    let (_dir, host, mut codex_reads, _claude_reads) = setup_host();
    let monitor = host.monitor();
    let codex = HarnessTarget::system("codex");
    let mut updates = monitor.subscribe_usage();

    let mut stale = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(stale.as_mut());
    let stale_probe = codex_reads.recv().await.unwrap();

    // Invalidate before the probe finishes: the harness is due immediately until a
    // replacement probe is queued, after which scheduling waits instead of busy-looping.
    monitor.invalidate_target_usage(codex);
    assert_eq!(
        monitor.due_usage_targets(&[codex], Instant::now()),
        vec![codex]
    );
    monitor.trigger_usage(codex);
    assert!(
        monitor
            .due_usage_targets(&[codex], Instant::now())
            .is_empty()
    );
    assert!(
        monitor
            .next_usage_refresh_at(&[codex], Instant::now())
            .is_none()
    );

    let mut fresh = Box::pin(monitor.read_usage(codex, false));
    assert_waiting(fresh.as_mut());

    // An active request cannot receive the prior account's observation after invalidation.
    reply(stale_probe, reported(1));
    let superseded = stale.await;
    assert_eq!(superseded.state, UsageState::Unavailable);
    assert_eq!(superseded.read_at, None);
    assert!(updates.try_recv().is_err());
    assert!(monitor.cached_usage(codex).is_none());

    // The queued post-invalidation probe runs and populates the cache.
    reply(codex_reads.recv().await.unwrap(), reported(2));
    assert_eq!(fresh.await.read_at, Some(2));
    let event = updates.recv().await.unwrap();
    assert_eq!(event.harness_id, "codex");
    assert_eq!(event.usage.read_at, Some(2));
    assert_eq!(event.generation, 1);
    assert_eq!(monitor.usage_generation(codex), 1);

    // Explicit invalidation clears the cached reading immediately.
    monitor.invalidate_target_usage(codex);
    assert!(monitor.cached_usage(codex).is_none());
}
