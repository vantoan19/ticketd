//! What one Chat does while a change of who does its work is pending: nothing that
//! would start or feed a Turn there. The write boundary itself is the admission in
//! `advice.rs`; these keep work from being scheduled, consumed or closed for it.

use ticketd_core::Error;

use super::{Command, Supervisor};
use crate::HostError;

impl Supervisor {
    pub(super) fn held(&self) -> bool {
        self.lifecycle.advice_stops().held(&self.chat_id).is_some()
    }

    pub(super) fn require_unheld(&self) -> Result<(), HostError> {
        match self.lifecycle.advice_stops().held(&self.chat_id) {
            Some(id) => Err(Error::ChatHandoverPending(id.to_owned()).into()),
            None => Ok(()),
        }
    }

    /// The person's Stop marks before it reaches this task.
    pub(super) fn stop_not_yet_processed(&self) -> bool {
        let stops = self.lifecycle.advice_stops();
        stops.stopped(&self.chat_id) && stops.epoch(&self.chat_id) != self.processed_stop_epoch
    }

    /// The hold began or ended. Nothing that was waiting for its moment goes out on
    /// its own later: it stays in the Queue, which the hold left paused.
    pub(super) fn on_handover_changed(&mut self) {
        if self.held() {
            self.clear_direct();
            self.resend = None;
            self.queue_start = None;
            self.continue_state.cancel();
            self.queue_paused = true;
        }
        self.views.invalidate_live();
    }

    /// Refuses, before anything is saved or closed, a command that would start or
    /// feed a Turn. Input the Workspace already saved simply waits.
    pub(super) fn refuse_while_held(&self, command: Command) -> Option<Command> {
        let Err(refused) = self.require_unheld() else {
            return Some(command);
        };
        match command {
            Command::ResumeQueue(_, reply)
            | Command::ContinueAfterLimit(reply)
            | Command::ContinueInterrupted { reply, .. }
            | Command::SendQueuedNow { reply, .. }
            | Command::Resend { reply, .. }
            | Command::Resume { reply, .. }
            | Command::PrepareFirstSend { reply, .. } => {
                let _ = reply.send(Err(refused));
                None
            }
            Command::SendSubAgent { reply, .. } => {
                let _ = reply.send(Err(refused));
                None
            }
            Command::ScheduleSaved { reply, .. } | Command::ScheduleReviewHandoff(reply) => {
                let _ = reply.send(Ok(()));
                None
            }
            command => Some(command),
        }
    }
}
