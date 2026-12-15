use std::future::Future;
use std::pin::Pin;

use ticketd_chat_host::{OpenRequest, OpenedRuntime, Problem};
use ticketd_core::harnesses::{CLAUDE_CODE, CODEX};
use ticketd_core::{Workspace, WorkspaceSession};
use tokio::sync::mpsc;

use super::*;

type Inspect = (&'static str, oneshot::Sender<Inspection>);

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
