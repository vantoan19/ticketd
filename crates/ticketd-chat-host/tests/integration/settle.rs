//! Waiting on Tokio's paused clock for the host to have saved what it received.
#![allow(clippy::unwrap_used)] // test setup

use std::path::Path;
use std::time::Duration;

use ticketd_chat_host::{ChatHost, ChatProblem, HarnessAdapter, Inspection, LoginState};
use ticketd_core::{
    BeginHandover, ChatHandover, HandoverTiming, HandoverWait, SendHandover, Workspace,
};
use ticketd_test_support::chat::FakeAdapter;

/// Lets every task run until all of them wait, then until no Chat is still saving.
///
/// Paused time does not move while a save runs on a blocking thread, so a Chat still
/// saving after that is waiting for a retry timer. Tests holding a lock must wait for
/// the event they need instead of asking for a completed save.
pub async fn settle(host: &ChatHost) {
    tokio::time::sleep(Duration::from_millis(1)).await;
    let saved = tokio::time::timeout(Duration::from_secs(5), async {
        while host.live().values().any(|live| {
            live.saving && !matches!(live.problem, Some(ChatProblem::StorageFailed { .. }))
        }) {
            tokio::time::sleep(Duration::from_millis(125)).await;
        }
    })
    .await;
    assert!(
        saved.is_ok(),
        "the Chat host still has pending saves after 5 seconds"
    );
}

/// A Chat held with no message saved, as one is after a restart until the person
/// clicks: the host releases it, and stops its work when asked to, but sends nothing.
pub async fn hold(host: &ChatHost, path: &Path, request: BeginHandover) -> ChatHandover {
    let mut core = Workspace::open(path).unwrap();
    let handover = core.begin_chat_handover(&request).unwrap();
    core.hold_chat_handover(&handover.id, HandoverWait::Reopened, None)
        .unwrap();
    if let Some(binding) =
        ticketd_chat_host::test_hooks::approve_handover_fixture_account(host, &handover)
            .await
            .unwrap()
    {
        // This fixture separates approval from the draft so tests can drive the
        // hold and release before any message is eligible to start.
        rusqlite::Connection::open(path)
            .unwrap()
            .execute(
                "UPDATE chat_handovers SET account_binding = ?2 WHERE id = ?1",
                [&handover.id, &serde_json::to_string(&binding).unwrap()],
            )
            .unwrap();
    }
    host.notify_changed(&request.chat_id).await.unwrap();
    settle(host).await;
    if request.timing == HandoverTiming::Stop {
        // It stops what runs; with no words to send, the message waits again.
        host.take_over_now(&handover.id).await.unwrap();
        settle(host).await;
    }
    core.chat_handover(&handover.id).unwrap()
}

/// The words of a handoff that was only held.
pub fn write_message(path: &Path, handover_id: &str, text: &str) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute(
            "UPDATE chat_handovers SET draft = ?2 WHERE id = ?1",
            [handover_id, text],
        )
        .unwrap();
}

/// A handoff sent with these words and nothing else.
pub fn sent_with(begin: BeginHandover, text: &str) -> SendHandover {
    SendHandover {
        begin,
        text: text.to_owned(),
        files: Vec::new(),
        left_out: Vec::new(),
        edits: Vec::new(),
        account: None,
        links: Vec::new(),
        desktop_access: Default::default(),
    }
}

/// The fake's program says nobody is signed in to it.
pub async fn sign_out(fake: &FakeAdapter) {
    if let Inspection::Installed {
        executable,
        version,
        capabilities,
        ..
    } = HarnessAdapter::inspect(fake).await
    {
        fake.set_inspection(Inspection::Installed {
            executable,
            version,
            login: LoginState::SignedOut,
            capabilities,
        });
    }
}
