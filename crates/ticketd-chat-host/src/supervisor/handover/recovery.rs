//! Looking again at a handover whose message may or may not have arrived. It reads and
//! closes; it never starts, resumes or prompts anything.

use std::sync::Arc;

use ticketd_core::{Error, HandoverPhase};

use super::{Supervisor, outstanding, program};
use crate::TurnEnding;
use crate::{HostError, OutstandingKind, Release};

impl Supervisor {
    /// What can be known without sending: what was observed is saved first, a delivery
    /// that nobody is making any more is recorded as lost, and the handover is settled
    /// by what is then saved. Lists the destination's program while it may run.
    pub(in crate::supervisor) async fn look_again(&mut self) -> Result<Release, HostError> {
        let handover = self
            .lifecycle
            .advice_stops()
            .held(&self.chat_id)
            .map(str::to_owned)
            .ok_or_else(|| Error::Chat("This Chat has no pending handoff.".to_owned()))?;
        match self.wait_for_save_bounded().await {
            Err(HostError::Working) => {}
            result => result?,
        }
        if self.saving() {
            return Ok(Release {
                outstanding: vec![outstanding(
                    "saving",
                    OutstandingKind::Saving,
                    "What happened last is still being saved",
                )],
                lost_turn: None,
            });
        }
        let id = handover.clone();
        let phase = self
            .read_workspace_command(move |core| core.chat_handover(&id))
            .await?
            .phase;
        // Its task ended without saying so, or the row was never heard of here.
        let nobody_sends =
            self.dispatching.is_none() && self.unconfirmed_start.is_none() && self.active.is_none();
        if phase == HandoverPhase::Sending && nobody_sends {
            let chat = self.chat_id.clone();
            let ending =
                TurnEnding::ContactLost(Some("ticketd lost contact while sending".to_owned()));
            self.write_user_input(move |core| {
                core.mark_chat_contact_lost(
                    Some(&chat),
                    &ending.detail().unwrap_or_default(),
                    &ending.key(),
                )
            })
            .await?;
        }
        self.write_user_input(move |core| core.reconcile_chat_handover(&handover))
            .await?;
        let lifecycle = Arc::clone(&self.lifecycle);
        let chat = self.chat_id.clone();
        let lost = self
            .drive(async move { lifecycle.close_lost_runtimes(&chat).await })
            .await;
        let chat = self.chat_id.clone();
        let records = self
            .read_workspace_command(move |core| core.chat_release_records(&chat))
            .await?;
        let runs = records.program
            || lost.is_some()
            || self.runtime.is_some()
            || self.opening.is_some()
            || self.lifecycle.has_retired_permission_runtime(&self.chat_id)
            || self.lifecycle.has_pending_open_cleanup(&self.chat_id);
        Ok(Release {
            outstanding: runs.then(program).into_iter().collect(),
            lost_turn: records.lost_turn,
        })
    }
}
