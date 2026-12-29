//! Waiting on Tokio's paused clock for the host to have saved what it received.

use std::time::Duration;

use ticketd_chat_host::{ChatHost, ChatProblem};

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
