//! Carries advice between Agents over the one Chat Host: sends each saved attempt in the
//! adviser's own Chat, records what came of it, and stops what the lead no longer waits
//! for. The rules live in the core; this only connects them to the host.

use std::sync::Arc;

use ticketd_core::{ADVICE_TIMEOUT_MS, Addressing, Workspace};

use crate::{AddressSource, ChatHost, HostError, SendMode, WorkspaceOpener};

/// The time now, in milliseconds. The desktop passes the system clock.
pub type AdviceClock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// What `base` answers about an input, with advice added: an adviser's Chat is addressed
/// here, and a lead's Chat learns its advisers and reuses saved advice.
pub fn with_advice(base: AddressSource) -> AddressSource {
    Arc::new(move |workspace, chat, message| {
        if let Some(advice) = workspace
            .address_advice_input(chat, message)
            .map_err(|error| error.to_string())?
        {
            return Ok(advice);
        }
        let addressing: Addressing = base(workspace, chat, message)?;
        workspace
            .extend_lead_addressing(chat, addressing)
            .map_err(|error| error.to_string())
    })
}

#[derive(Clone)]
pub struct AdviceCoordinator {
    host: ChatHost,
    opener: WorkspaceOpener,
    clock: AdviceClock,
}

impl AdviceCoordinator {
    pub fn new(host: ChatHost, opener: WorkspaceOpener, clock: AdviceClock) -> Self {
        Self {
            host,
            opener,
            clock,
        }
    }

    async fn core<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Workspace) -> Result<T, ticketd_core::Error> + Send + 'static,
    ) -> Result<T, HostError> {
        let opener = self.opener.clone();
        tokio::task::spawn_blocking(move || {
            let mut workspace = opener()?;
            operation(&mut workspace)
        })
        .await
        .map_err(|_| HostError::Quitting)?
        .map_err(HostError::from)
    }

    /// Record what arrived or ran out of time and send what is waiting. Safe to repeat
    /// and safe to miss: every step starts from saved records.
    pub async fn tick(&self) -> Result<(), HostError> {
        let now = (self.clock)();
        for chat in self.core(move |core| core.settle_advice(now)).await? {
            self.host.stop(&chat).await?;
        }
        for attempt in self
            .core(move |core| core.dispatch_advice(now, ADVICE_TIMEOUT_MS))
            .await?
        {
            self.host
                .send(
                    &attempt.chat_id,
                    Some(&attempt.command_id),
                    &attempt.question,
                    SendMode::Auto,
                )
                .await?;
        }
        Ok(())
    }

    /// The person's Stop on a lead's Chat. Advice is withdrawn before anything is asked
    /// to stop.
    pub async fn stop(&self, lead_chat_id: &str) -> Result<(), HostError> {
        let lead = lead_chat_id.to_owned();
        let advisers = self.core(move |core| core.cancel_advice(&lead)).await?;
        for chat in advisers {
            self.host.stop(&chat).await?;
        }
        self.host.stop(lead_chat_id).await
    }

    /// Mark outstanding advice interrupted: before the host quits, and again when the
    /// desktop starts in case it could not.
    pub async fn interrupt(&self) -> Result<(), HostError> {
        self.core(Workspace::interrupt_advice).await
    }

    /// The person resumes a lead's Chat.
    pub async fn resume(&self, lead_chat_id: &str) -> Result<(), HostError> {
        let lead = lead_chat_id.to_owned();
        self.core(move |core| core.resume_advice(&lead)).await?;
        self.host.resume_queue(lead_chat_id).await?;
        self.tick().await
    }
}
