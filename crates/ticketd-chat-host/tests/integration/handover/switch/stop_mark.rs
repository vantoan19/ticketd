//! Stop remains a manual hold even when a Workspace write is delayed or fails.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

use ticketd_chat_host::{CloseOutcome, HarnessAdapter, WorkspaceOpener};
use ticketd_core::{
    BeginHandover, Error, HandoverTiming, HandoverTo, HandoverWait, WorkspaceSession,
};
use ticketd_test_support::chat::chat_host_with_memory;
use tokio::sync::oneshot;

use super::super::address_as_the_desktop_does;
use super::{Three, sent_with, settle, submissions};

fn host_with_opener(h: &mut Three, opener: WorkspaceOpener) {
    let adapters: Vec<Arc<dyn HarnessAdapter>> =
        vec![Arc::new(h.codex.clone()), Arc::new(h.claude.clone())];
    let host = chat_host_with_memory(opener, adapters).unwrap();
    address_as_the_desktop_does(&host);
    h.f.host = host;
}

fn message(h: &Three) -> ticketd_core::SendHandover {
    sent_with(
        BeginHandover {
            request_id: "stop-racing-send".into(),
            chat_id: h.f.chat.clone(),
            to: HandoverTo {
                harness: Some("claude-code".into()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::AfterTurn,
            cancel_restart: None,
        },
        "Check the retry.",
    )
}

fn busy_error() -> Error {
    Error::Database(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
        None,
    ))
}

#[tokio::test(start_paused = true)]
async fn stop_during_the_provisional_hold_requires_a_deliberate_start() {
    let mut h = Three::new("codex");
    let workspace = WorkspaceSession::for_file(&h.f.path).unwrap();
    let gate = Arc::new(Mutex::new(
        None::<(oneshot::Sender<()>, mpsc::Receiver<()>)>,
    ));
    let (rejected, stopped_during_save) = oneshot::channel();
    let stopper = Mutex::new(Some(rejected));
    let saving = AtomicBool::new(false);
    host_with_opener(
        &mut h,
        Arc::new({
            let gate = gate.clone();
            move || {
                let held = gate.lock().unwrap().take();
                if let Some((reached, release)) = held {
                    saving.store(true, Ordering::SeqCst);
                    reached.send(()).unwrap();
                    release.recv().unwrap();
                    saving.store(false, Ordering::SeqCst);
                } else if saving.load(Ordering::SeqCst) {
                    if let Some(rejected) = stopper.lock().unwrap().take() {
                        rejected.send(()).unwrap();
                    }
                    return Err(busy_error());
                }
                workspace.workspace()
            }
        }),
    );
    let (reached, saving) = oneshot::channel();
    let (release, wait) = mpsc::channel();
    *gate.lock().unwrap() = Some((reached, wait));
    let send = tokio::spawn({
        let host = h.f.host.clone();
        let request = message(&h);
        async move { host.send_handover(request).await }
    });

    saving.await.unwrap();
    let stop = tokio::spawn({
        let (host, chat) = (h.f.host.clone(), h.f.chat.clone());
        async move { host.stop(&chat).await }
    });
    stopped_during_save.await.unwrap();
    release.send(()).unwrap();
    let row = send.await.unwrap().unwrap();
    let _ = stop.await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    assert_eq!(
        h.f.core().chat_handover(&row.id).unwrap().waits,
        Some(HandoverWait::Stopped)
    );
    assert!(submissions(&h.claude).is_empty());

    h.f.host.start_handover(&row.id).await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(
        submissions(&h.claude).len(),
        1,
        "{:?}",
        h.f.core().chat_handover(&row.id).unwrap()
    );
}

#[tokio::test(start_paused = true)]
async fn stop_survives_a_workspace_outage_until_a_deliberate_start() {
    let mut h = Three::new("codex");
    let workspace = WorkspaceSession::for_file(&h.f.path).unwrap();
    let busy = Arc::new(AtomicBool::new(false));
    host_with_opener(
        &mut h,
        Arc::new({
            let busy = busy.clone();
            move || {
                if busy.load(Ordering::SeqCst) {
                    return Err(busy_error());
                }
                workspace.workspace()
            }
        }),
    );
    h.says("codex", "Fix the retry.").await;
    h.codex.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "still running".into(),
    });
    let row = h.f.host.send_handover(message(&h)).await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();

    busy.store(true, Ordering::SeqCst);
    // Stop itself may also need storage. Its intent must survive that failure.
    let _ = h.f.host.stop(&h.f.chat).await;
    busy.store(false, Ordering::SeqCst);
    h.codex
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });

    h.f.host.check_handover(&h.f.chat).await.unwrap();
    assert_eq!(
        h.f.core().chat_handover(&row.id).unwrap().waits,
        Some(HandoverWait::Stopped)
    );
    assert!(submissions(&h.claude).is_empty());

    h.f.host.start_handover(&row.id).await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(
        submissions(&h.claude).len(),
        1,
        "{:?}",
        h.f.core().chat_handover(&row.id).unwrap()
    );
}
