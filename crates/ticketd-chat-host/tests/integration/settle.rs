//! Waiting on Tokio's paused clock for the host to have saved what it received.

use std::time::Duration;

use ticketd_chat_host::{ChatHost, ChatProblem};

/// Lets every task run until all of them wait, then until no Chat is still saving.
///
/// Paused time does not move while a save runs on a blocking thread, so a Chat still
/// saving after that is waiting for a retry timer. The wait is bounded: a test that
/// holds the Workspace locked stays saving.
pub async fn settle(host: &ChatHost) {
    tokio::time::sleep(Duration::from_millis(1)).await;
    for _ in 0..2 {
        if !host.live().values().any(|live| {
            live.saving && !matches!(live.problem, Some(ChatProblem::StorageFailed { .. }))
        }) {
            break;
        }
        // The retry delay for a save the Workspace or the journal could not take.
        tokio::time::sleep(Duration::from_millis(125)).await;
    }
}
