//! Sends one of the messages a handoff left waiting, when the person says so.

use crate::supervisor::Command;
use crate::{ChatHost, HostError};

impl ChatHost {
    /// Sends a held message to `to` (an Agent's ID), or to whoever is responsible now.
    /// From then on it is a message just sent from the composer: it goes out at once
    /// when the Chat is idle, also when the Queue is paused, and otherwise steers or
    /// queues. Repeating a command never sends twice. The caller going away does not
    /// stop it half way.
    pub async fn send_held(
        &self,
        chat_id: &str,
        message_id: &str,
        command_id: &str,
        to: Option<&str>,
    ) -> Result<(), HostError> {
        self.serving()?;
        let host = self.clone();
        let chat = chat_id.to_owned();
        let message = message_id.to_owned();
        let command = command_id.to_owned();
        let to = to.map(str::to_owned);
        tokio::spawn(async move {
            // No handoff can begin between the release and the send.
            let _turn = host.handover_turns().take(&chat).await;
            // A Stop pressed from here on keeps the message in the Queue.
            let stop_epoch = host.advice_stops().epoch(&chat);
            let chat_id = chat.clone();
            // Not the supervisor's write: a busy Workspace is no storage failure here.
            let released = host
                .route_io(move |host| {
                    Ok(host.workspace()?.release_held_chat_input(
                        &command,
                        &chat_id,
                        &message,
                        to.as_deref(),
                    )?)
                })
                .await?;
            host.ask(&chat, |reply| Command::SendReleased {
                message_id: released.id,
                stop_epoch,
                reply,
            })
            .await
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }
}
