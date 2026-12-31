//! Holds a Chat for a change of who does its work. The saved record decides; the mark
//! in memory, under the Stop marks, is what a write checks at its own moment.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ticketd_core::{BeginHandover, ChatHandover, ContinueHandover, Error, Workspace};

use crate::host::HostLifecycle;
use crate::supervisor::Command;
use crate::{ChatHost, HostError};

/// The answer to whether a held Chat's last work has ended. Nothing outstanding is the
/// proof, and it is then saved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    pub outstanding: Vec<OutstandingWork>,
    /// A Turn that ended without a recorded result, for the review to say so.
    pub lost_turn: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutstandingKind {
    Turn,
    SubAgent,
    BackgroundTask,
    /// A message nothing says was received or not.
    Message,
    /// A change being sent to a service.
    ServiceChange,
    /// What was observed is still being saved.
    Saving,
    /// The program's exit is not confirmed.
    Program,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutstandingWork {
    pub id: String,
    pub kind: OutstandingKind,
    /// What the person already sees for it.
    pub title: String,
    /// The Harness can be asked to stop this one.
    pub stoppable: bool,
    pub stopping: bool,
}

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

    /// Asks whether the held Chat's program and everything it started have ended, and
    /// closes the program when nothing is left for it to do. It works on whichever
    /// program the Chat names now, and can be asked again.
    pub async fn release(&self, chat_id: &str) -> Result<Release, HostError> {
        self.serving()?;
        let _turn = self.handover_turns().take(chat_id).await;
        self.ask(chat_id, Command::Release).await
    }

    /// Continues a reviewed handover: the destination becomes the Chat's program and
    /// gets the instruction as its first message. Answers once that is saved; what
    /// follows arrives as Chat changes. Repeating a request never sends twice.
    pub async fn continue_handover(
        &self,
        _request: ContinueHandover,
    ) -> Result<ChatHandover, HostError> {
        Err(Error::Chat("A handoff cannot be continued yet.".into()).into())
    }

    /// Looks again at what the Chat's handover waits for and takes the next step once
    /// nothing is left. Safe to repeat at any time.
    pub async fn check_handover(&self, chat_id: &str) -> Result<Release, HostError> {
        self.release(chat_id).await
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
