//! Subscription usage through the host with a probe whose completion the test controls.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;

use ticketd_chat_host::{
    ChatHost, Harness, HarnessAdapter, HarnessUsage, Inspection, OpenRequest, OpenedRuntime,
    Problem, UsageState,
};
use ticketd_core::harnesses::{CLAUDE_CODE, CODEX};
use ticketd_core::{Workspace, WorkspaceSession};
use tokio::sync::{mpsc, oneshot};

struct UsageAdapter {
    harness: Harness,
    probes: mpsc::UnboundedSender<oneshot::Sender<u64>>,
}

#[async_trait::async_trait]
impl HarnessAdapter for UsageAdapter {
    fn harness(&self) -> Harness {
        self.harness
    }

    async fn inspect(&self) -> Inspection {
        panic!("usage does not inspect the harness")
    }

    async fn read_usage(&self) -> HarnessUsage {
        let (reply, observation) = oneshot::channel();
        self.probes.send(reply).unwrap();
        HarnessUsage {
            read_at: Some(observation.await.unwrap()),
            ..HarnessUsage::empty(UsageState::Reported)
        }
    }

    async fn open(&self, _request: OpenRequest) -> Result<OpenedRuntime, Problem> {
        panic!("usage does not start a Chat")
    }
}

fn assert_waiting<T>(read: Pin<&mut impl Future<Output = T>>) {
    assert!(
        read.poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
}

#[tokio::test(start_paused = true)]
async fn overlapping_usage_reads_share_a_probe_that_outlives_the_first_reader() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let (codex_probes, mut codex_reads) = mpsc::unbounded_channel();
    let (claude_probes, mut claude_reads) = mpsc::unbounded_channel();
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

    tokio::time::timeout(Duration::from_secs(1), async {
        let mut first = Box::pin(host.read_usage("codex"));
        assert_waiting(first.as_mut());
        let codex_probe = codex_reads.recv().await.unwrap();
        drop(first);

        let mut second = Box::pin(host.read_usage("codex"));
        let mut third = Box::pin(host.read_usage("codex"));
        assert_waiting(second.as_mut());
        assert_waiting(third.as_mut());

        let mut claude = Box::pin(host.read_usage("claude-code"));
        assert_waiting(claude.as_mut());
        claude_reads.recv().await.unwrap().send(2).unwrap();
        assert_eq!(claude.await.unwrap().read_at, Some(2));

        assert!(codex_reads.try_recv().is_err());
        codex_probe.send(1).unwrap();
        assert_eq!(second.await.unwrap().read_at, Some(1));
        assert_eq!(third.await.unwrap().read_at, Some(1));

        let mut refresh = Box::pin(host.read_usage("codex"));
        assert_waiting(refresh.as_mut());
        codex_reads.recv().await.unwrap().send(3).unwrap();
        assert_eq!(refresh.await.unwrap().read_at, Some(3));
    })
    .await
    .unwrap();
}
