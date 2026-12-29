//! Advice between Agents: the desktop's part. The core owns the rules and the Chat Host
//! crate carries the exchange; this gives them the clock and keeps them ticking.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ticketd_chat_host::{AdviceCoordinator, ChatHost};

use super::{ChatFailure, Chats, Outcome, blocking, failed};

/// How often waiting advice is sent and settled, and timeouts are noticed.
const TEND_INTERVAL: Duration = Duration::from_secs(1);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Runs for the life of the app. Advice a previous process left open is marked
/// interrupted first: nothing is sent again until the person resumes.
pub(crate) async fn tend_advice(chats: Arc<Chats>) {
    chats.interrupt_advice().await;
    let mut interval = tokio::time::interval(TEND_INTERVAL);
    loop {
        interval.tick().await;
        // Advice is asked from a running Chat, so there is nothing to do without a host.
        let Some(host) = chats.started_host() else {
            continue;
        };
        let held = host.stops_unsaved();
        if let Err(error) = chats.advice(host.clone()).tend().await {
            // Only the code: the error's text may quote an Agent's name.
            let error_kind = ChatFailure::from(error).code;
            tracing::warn!(error_kind, "could not carry advice between Agents");
        }
        // Answers of other Chats waited for the Stop to be saved.
        if held && !host.stops_unsaved() {
            let chats = Arc::clone(&chats);
            let _ = blocking(move || chats.publish_agent_answers()).await;
        }
    }
}

impl Chats {
    pub(super) fn advice(&self, host: ChatHost) -> AdviceCoordinator {
        AdviceCoordinator::new(host, self.open_workspace.clone(), Arc::new(now_ms))
    }

    pub(super) async fn interrupt_advice(&self) {
        let open = self.open_workspace.clone();
        #[cfg(test)]
        self.workspace_uses
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let interrupted = blocking(move || -> Outcome<()> {
            let mut workspace = open()?;
            workspace.interrupt_advice()?;
            Ok(())
        })
        .await
        .map_err(|error| failed(error.to_string()))
        .and_then(|res| res);
        if let Err(error) = interrupted {
            tracing::warn!(error_kind = error.code, "could not mark advice interrupted");
        }
    }
}
