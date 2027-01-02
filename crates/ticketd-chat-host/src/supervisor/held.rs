//! A held message the person has just sent goes the way a message from the composer
//! does.

use super::*;

impl Supervisor {
    /// The message is saved in the Queue. It is sent now when the Chat is idle or the
    /// Turn can be steered, after the older input of a Queue that runs, and otherwise
    /// waits there.
    pub(super) async fn send_released(
        &mut self,
        message_id: String,
        stop_epoch: u64,
    ) -> Result<(), HostError> {
        let stop_revision = self.stop_revision;
        self.recover_pending_storage().await?;
        let chat = self.chat_id.clone();
        let (found, older) = self
            .read_workspace_command(move |core| {
                core.read(|core| {
                    let found = core
                        .chat_queue(&chat)?
                        .into_iter()
                        .find(|message| message.id == message_id);
                    let older = Self::older_input_waits(core, &chat, &message_id)?;
                    Ok((found, older))
                })
            })
            .await?;
        // Gone already: this command was sent before.
        let Some(message) = found else {
            return Ok(());
        };
        if stop_revision != self.stop_revision
            || self.lifecycle.advice_stops().epoch(&self.chat_id) != stop_epoch
            || self.lifecycle.serving().is_err()
        {
            return Ok(());
        }
        self.continue_state.cancel();
        self.clear_continue_at_if_set().await;
        self.discard_held_direct();
        let has_images = message
            .attachments
            .iter()
            .any(|file| file.media_type.starts_with("image/"));
        let steers = self.can_steer_input(has_images) && !is_slash_command(&message.text);
        self.schedule_saved(&message, self.active.is_none() || steers, older);
        self.views.invalidate_live();
        Ok(())
    }
}
