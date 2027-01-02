//! What a person can do when nobody can say whether the destination got the message:
//! look again, or set it aside and get the Chat back.

use ticketd_core::{ChatHandover, HandoverPhase};

use crate::supervisor::Command;
use crate::{ChatHost, HostError, Release};

impl ChatHost {
    /// Gives up on a message that may have arrived. The decision is saved first; the
    /// source has the Chat again once the destination's program is proven gone, which
    /// Check again repeats until it is. It sends nothing. A receipt saved before the
    /// decision wins, and the accepted handover is the answer.
    pub async fn set_aside_handover(&self, id: &str) -> Result<ChatHandover, HostError> {
        self.serving()?;
        self.start_handover_loop();
        let host = self.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            let lookup = id.clone();
            let chat = host
                .route_io(move |host| Ok(host.workspace()?.chat_handover(&lookup)?.chat_id))
                .await?;
            let _turn = host.handover_turns().take(&chat).await;
            let row = host.row(&id).await?;
            // What was already observed is saved before the decision is.
            if row.set_aside_at.is_none()
                && matches!(row.phase, HandoverPhase::Sending | HandoverPhase::Unknown)
            {
                host.ask(&chat, Command::LookAgain).await?;
            }
            let lookup = id.clone();
            let decided = host
                .route_io(move |host| Ok(host.workspace()?.set_aside_chat_handover(&lookup)?))
                .await;
            if host.step_handover(&chat).await.is_err() {
                host.inner_lifecycle().handovers.look_at(&chat);
            }
            decided?;
            host.row(&id).await
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    async fn row(&self, id: &str) -> Result<ChatHandover, HostError> {
        let id = id.to_owned();
        self.route_io(move |host| Ok(host.workspace()?.chat_handover(&id)?))
            .await
    }

    /// The step of a handover whose message may have arrived. The caller holds the
    /// Chat's handover turn.
    pub(super) async fn step_unconfirmed(
        &self,
        handover: &ChatHandover,
    ) -> Result<Release, HostError> {
        let chat_id = handover.chat_id.as_str();
        if handover.set_aside_at.is_some() {
            return self.finish_set_aside(handover).await;
        }
        let found = self.ask(chat_id, Command::LookAgain).await?;
        match self.row(&handover.id).await?.phase {
            // It turned out not to have arrived: the ordinary way back to review.
            HandoverPhase::Starting => self.inner_lifecycle().handovers.look_at(chat_id),
            HandoverPhase::Accepted => {
                self.sync_hold(chat_id).await;
                self.tell_supervisor(chat_id).await;
            }
            _ => {}
        }
        Ok(found)
    }

    async fn finish_set_aside(&self, handover: &ChatHandover) -> Result<Release, HostError> {
        let chat_id = handover.chat_id.as_str();
        let found = self.ask(chat_id, Command::Release).await?;
        if found.outstanding.is_empty() {
            let id = handover.id.clone();
            self.route_io(move |host| Ok(host.workspace()?.finish_set_aside_chat_handover(&id)?))
                .await?;
            self.inner_lifecycle()
                .handovers
                .stale()
                .insert(chat_id.to_owned());
            self.replace_given_back(chat_id).await?;
            self.sync_hold(chat_id).await;
            self.tell_supervisor(chat_id).await;
        }
        Ok(found)
    }
}
