//! Holds a Chat for a change of who does its work. The saved record decides; the mark
//! in memory, under the Stop marks, is what a write checks at its own moment.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ticketd_core::{BeginHandover, ChatHandover, Error, Workspace};

use crate::host::HostLifecycle;
use crate::{ChatHost, HostError};

/// One change of the hold at a time per Chat.
#[derive(Default)]
pub(crate) struct HandoverTurns(Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>);

impl HandoverTurns {
    async fn take(&self, chat_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(chat_id.to_owned())
            .or_default()
            .clone();
        turn.lock_owned().await
    }
}

impl HostLifecycle {
    /// Replaces every mark with what this Workspace has saved.
    pub(crate) fn load_holds(&self, workspace: &Workspace) -> Result<(), Error> {
        let open = workspace.open_chat_handovers()?;
        self.advice_stops().replace_holds(
            open.into_iter()
                .map(|handover| (handover.chat_id, handover.id)),
        );
        Ok(())
    }
}

impl ChatHost {
    /// Holds the Chat: from here nothing starts or feeds a Turn in it until the
    /// handover is settled. The caller going away does not stop it half way.
    pub async fn begin_handover(&self, request: BeginHandover) -> Result<ChatHandover, HostError> {
        self.serving()?;
        let host = self.clone();
        tokio::spawn(async move {
            let chat = request.chat_id.clone();
            let _turn = host.handover_turns().take(&chat).await;
            if host.is_unattended(&chat) {
                return Err(Error::Chat(
                    "An Automation is running this Chat. Stop it before you hand off.".into(),
                )
                .into());
            }
            // Before the save, so nothing slips out while it is on its way.
            host.advice_stops()
                .hold_unless_held(&chat, &request.request_id);
            let saved = host
                .route_io(move |host| Ok(host.workspace()?.begin_chat_handover(&request)?))
                .await;
            host.sync_hold(&chat).await;
            host.tell_supervisor(&chat).await;
            saved
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    /// Releases the hold. The Queue stays paused.
    pub async fn cancel_handover(&self, id: &str) -> Result<ChatHandover, HostError> {
        self.serving()?;
        let host = self.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            let lookup = id.clone();
            let chat = host
                .route_io(move |host| Ok(host.workspace()?.chat_handover(&lookup)?.chat_id))
                .await?;
            let _turn = host.handover_turns().take(&chat).await;
            let cancelled = host
                .route_io(move |host| Ok(host.workspace()?.cancel_chat_handover(&id)?))
                .await;
            host.sync_hold(&chat).await;
            host.tell_supervisor(&chat).await;
            cancelled
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    /// Sets the Chat's mark from its saved row, and says whether that changed it. A
    /// row that can't be read keeps the mark.
    pub(crate) async fn sync_hold(&self, chat_id: &str) -> bool {
        let chat = chat_id.to_owned();
        self.route_io(move |host| {
            let open = host.workspace()?.open_chat_handover(&chat)?;
            Ok(host
                .advice_stops()
                .set_hold(&chat, open.map(|handover| handover.id)))
        })
        .await
        .unwrap_or_else(|_| {
            tracing::warn!("could not read a Chat's handoff; keeping its hold");
            false
        })
    }
}
