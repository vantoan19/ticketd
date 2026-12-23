//! Carries advice between Agents over the one Chat Host: sends each saved attempt in the
//! adviser's own Chat, records what came of it, and stops what the lead no longer waits
//! for. The rules live in the core; this only connects them to the host.

use std::sync::Arc;

use ticketd_core::{ADVICE_TIMEOUT_MS, AdviceState, Addressing, Workspace};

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
        self.save_stops().await?;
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

    /// Tick only when something waits for it, so an idle desktop writes nothing.
    pub async fn tend(&self) -> Result<(), HostError> {
        self.save_stops().await?;
        if self.core(|core| core.advice_outstanding()).await? {
            self.tick().await?;
        }
        Ok(())
    }

    /// The person's Stop on a Chat. Its right to publish and its advice are withdrawn
    /// before anything is asked to stop, but an unwritable Workspace never delays the
    /// Stop: what could not be saved is remembered and saved later.
    pub async fn stop(&self, lead_chat_id: &str) -> Result<(), HostError> {
        let advisers = match self.revoke(lead_chat_id).await {
            Ok(advisers) => advisers,
            Err(_) => {
                tracing::warn!("could not save a Stop yet");
                self.host.unsaved_stops().insert(lead_chat_id.to_owned());
                // Reading often still works, and the advisers should not keep running.
                let lead = lead_chat_id.to_owned();
                self.core(move |core| core.advice_asked_in(&lead))
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|advice| {
                        matches!(advice.state, AdviceState::Waiting | AdviceState::Asking)
                    })
                    .filter_map(|advice| advice.chat_id)
                    .collect()
            }
        };
        self.host.stop(lead_chat_id).await?;
        for chat in advisers {
            self.host.stop(&chat).await?;
        }
        Ok(())
    }

    /// Save that nothing of this Chat publishes, and return the adviser Chats to stop.
    async fn revoke(&self, lead_chat_id: &str) -> Result<Vec<String>, HostError> {
        let lead = lead_chat_id.to_owned();
        self.core(move |core| {
            core.stop_chat_agent_requests(&lead)?;
            core.cancel_advice(&lead)
        })
        .await
    }

    /// Save the Stops the Workspace could not take at the time.
    pub async fn save_stops(&self) -> Result<(), HostError> {
        let stopped: Vec<String> = self.host.unsaved_stops().iter().cloned().collect();
        for lead in stopped {
            let advisers = self.revoke(&lead).await?;
            self.host.unsaved_stops().remove(&lead);
            for chat in advisers {
                self.host.stop(&chat).await?;
            }
        }
        Ok(())
    }

    /// Stop the advisers a lead's Chat no longer waits for.
    pub async fn stop_abandoned(&self, lead_chat_id: &str) -> Result<(), HostError> {
        let lead = lead_chat_id.to_owned();
        for chat in self
            .core(move |core| core.abandoned_advice_chats(&lead))
            .await?
        {
            self.host.stop(&chat).await?;
        }
        Ok(())
    }

    /// Mark outstanding advice interrupted: before the host quits, and again when the
    /// desktop starts in case it could not.
    pub async fn interrupt(&self) -> Result<(), HostError> {
        self.core(Workspace::interrupt_advice).await
    }

    /// The person resumes a lead's Chat.
    pub async fn resume(&self, lead_chat_id: &str) -> Result<(), HostError> {
        self.save_stops().await?;
        let lead = lead_chat_id.to_owned();
        let inputs = self.core(move |core| core.resume_advice(&lead)).await?;
        self.host.resume_queue(lead_chat_id).await?;
        for input in inputs {
            self.host
                .send(
                    lead_chat_id,
                    Some(&input.command_id),
                    &input.text,
                    SendMode::Auto,
                )
                .await?;
        }
        self.tick().await
    }
}
