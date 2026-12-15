//! Journal admission, recovery and saving state for one Chat.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use ticketd_core::{
    ChatObservation, ChatObservationBatch, ChatRuntimeLoss, ChatTurnReceipt, Error, FailureKind,
    Workspace,
};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout};

use super::Supervisor;
use crate::StopReason;
use crate::TurnEnding;
use crate::host::{CLOSE_TIMEOUT, ChatProblem, HostError, is_refusal};
use crate::persistence::{
    Admission, Confirmation, DeferredObservationBudget, MAX_PENDING_BYTES, Persistence,
};
use crate::unattended::ObservedEnd;

const ADMISSION_RETRY: Duration = Duration::from_millis(125);

/// Bounded busy wait for saving a person's Chat input so brief same-process writes
/// (such as another Chat's `synchronous = FULL` journal commit on Windows) settle
/// cleanly while prolonged external Workspace locks still fail promptly.
const SEND_INPUT_BUSY_TIMEOUT: Duration = Duration::from_millis(150);

struct PendingRuntimeLoss {
    ending: TurnEnding,
    turn: Option<ChatTurnReceipt>,
    pause_queue: bool,
}

struct PendingStopPause {
    batch: ChatObservationBatch,
    /// The serialized size while this still covers the prefix for a later ending.
    checkpoint_bytes: Option<usize>,
}

struct PendingObservedEnding {
    turn_id: String,
    batch: ChatObservationBatch,
    after_stop_pause: bool,
}

struct DeferredObservation {
    batch: ChatObservationBatch,
    ending: Option<String>,
    _budget: DeferredObservationBudget,
}

struct AdmittedObservation {
    batch: ChatObservationBatch,
    ending: Option<String>,
    position: u64,
}

pub(super) struct Journal {
    confirmations: watch::Receiver<Confirmation>,
    accepted: u64,
    storage_failed: Option<String>,
    pending_runtime_loss: Option<PendingRuntimeLoss>,
    // Batches waiting for the journal itself. Only the oldest can be admitted next.
    deferred: VecDeque<DeferredObservation>,
    admission_retry_at: Option<Instant>,
    pending_stop_pause: Option<PendingStopPause>,
    pending_ending: Option<PendingObservedEnding>,
}

impl Journal {
    pub(super) fn new(confirmations: watch::Receiver<Confirmation>) -> Self {
        Self {
            confirmations,
            accepted: 0,
            storage_failed: None,
            pending_runtime_loss: None,
            deferred: VecDeque::new(),
            admission_retry_at: None,
            pending_stop_pause: None,
            pending_ending: None,
        }
    }

    fn admit_or_defer(
        &mut self,
        persistence: &Arc<Persistence>,
        generation: u64,
        batch: ChatObservationBatch,
        ending: Option<String>,
    ) -> Result<Option<AdmittedObservation>, String> {
        if self.deferred.is_empty()
            && let Admission::Accepted(position) = persistence.try_accept(generation, &batch)?
        {
            return Ok(Some(AdmittedObservation {
                batch,
                ending,
                position,
            }));
        }
        let budget = persistence.reserve_deferred(generation, &batch)?;
        self.deferred.push_back(DeferredObservation {
            batch,
            ending,
            _budget: budget,
        });
        self.admission_retry_at
            .get_or_insert_with(|| Instant::now() + ADMISSION_RETRY);
        Ok(None)
    }

    fn retry_deferred(
        &mut self,
        persistence: &Arc<Persistence>,
        generation: u64,
    ) -> Result<Option<AdmittedObservation>, String> {
        self.admission_retry_at = None;
        let Some(deferred) = self.deferred.pop_front() else {
            return Ok(None);
        };
        match persistence.try_accept(generation, &deferred.batch) {
            Ok(Admission::Accepted(position)) => {
                // Yield to incoming events and controls between successful admissions.
                self.admission_retry_at = (!self.deferred.is_empty()).then(Instant::now);
                let DeferredObservation {
                    batch,
                    ending,
                    _budget,
                } = deferred;
                Ok(Some(AdmittedObservation {
                    batch,
                    ending,
                    position,
                }))
            }
            Ok(Admission::Busy) => {
                self.deferred.push_front(deferred);
                self.admission_retry_at = Some(Instant::now() + ADMISSION_RETRY);
                Ok(None)
            }
            Err(error) => {
                self.deferred.push_front(deferred);
                self.storage_failed = Some(error.clone());
                Err(error)
            }
        }
    }

    fn confirmed(&mut self, report: Confirmation) {
        if self.accepted > report.committed
            && let Some(error) = report.failure
        {
            self.storage_failed = Some(error);
        }
    }

    pub(super) fn accepted_position(&self) -> u64 {
        self.accepted
    }

    pub(super) fn retry_at(&self) -> Option<Instant> {
        self.admission_retry_at
    }

    pub(super) fn waiting_for_admission(&self) -> bool {
        !self.deferred.is_empty()
    }

    pub(super) fn deferred_batches(&self) -> impl Iterator<Item = &ChatObservationBatch> {
        self.deferred.iter().map(|deferred| &deferred.batch)
    }

    pub(super) fn failure(&self) -> Option<&String> {
        self.storage_failed.as_ref()
    }

    pub(super) fn fail(&mut self, detail: String) {
        self.storage_failed = Some(detail);
    }

    pub(super) fn runtime_loss_pending(&self) -> bool {
        self.pending_runtime_loss.is_some()
    }

    pub(super) fn stop_pause_pending(&self) -> bool {
        self.pending_stop_pause.is_some()
    }

    pub(super) fn ending_pending(&self) -> bool {
        self.pending_ending.is_some()
    }

    pub(super) fn confirmation(&self) -> watch::Ref<'_, Confirmation> {
        self.confirmations.borrow()
    }

    pub(super) async fn confirmation_changed(&mut self) -> Option<Confirmation> {
        self.confirmations.changed().await.ok()?;
        Some(self.confirmations.borrow_and_update().clone())
    }

    #[cfg(test)]
    pub(super) fn set_confirmations(&mut self, confirmations: watch::Receiver<Confirmation>) {
        self.confirmations = confirmations;
    }

    #[cfg(test)]
    pub(super) fn set_accepted_position(&mut self, position: u64) {
        self.accepted = position;
    }
}

impl Supervisor {
    pub(super) fn remember_runtime_loss(
        &mut self,
        ending: TurnEnding,
        turn: Option<String>,
        pause_queue: bool,
    ) {
        self.journal
            .pending_runtime_loss
            .get_or_insert_with(|| PendingRuntimeLoss {
                ending,
                turn: turn.map(|id| self.persistence.receipt_reader.capture(id)),
                pause_queue,
            });
    }

    pub(super) fn core<T>(
        &self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut workspace = (self.open_workspace)()?;
        call(&mut workspace)
    }

    /// A core write. A failure that is not a refusal of this one request means history
    /// can no longer be kept, so the Chat stops admitting and dispatching work.
    pub(super) fn write<T>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.views.history_changed();
        let result = self.core(call);
        if let Err(error) = &result
            && !is_refusal(error)
        {
            self.mark_storage_failed(error);
        }
        result
    }

    pub(super) fn write_input<T>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.write_input_within(Duration::ZERO, call)
    }

    pub(super) async fn read_user_input<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.run_user_input(call).await
    }

    pub(super) async fn write_user_input<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.views.history_changed();
        let result = self.run_user_input(call).await;
        if let Err(HostError::Core(error)) = &result
            && error.kind() != FailureKind::WorkspaceLocked
            && !is_refusal(error)
        {
            self.mark_storage_failed(error);
        }
        result
    }

    async fn run_user_input<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        let open = self.open_workspace.clone();
        let lifecycle = self.lifecycle.clone();
        let generation = self.workspace_generation;
        let work = tokio::task::spawn_blocking(move || -> Result<T, HostError> {
            let mut workspace = open()?;
            if generation != lifecycle.workspace_generation() {
                return Err(HostError::StorageFailed(
                    "The Workspace changed while saving Chat input.".into(),
                ));
            }
            lifecycle.serving()?;
            Ok(workspace.try_chat_write_within(SEND_INPUT_BUSY_TIMEOUT, call)?)
        });
        self.drive(work).await.map_err(|_| HostError::Quitting)?
    }

    pub(super) fn write_input_within<T>(
        &mut self,
        timeout: Duration,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.views.history_changed();
        let result = self.core(|workspace| workspace.try_chat_write_within(timeout, call));
        if let Err(error) = &result
            && error.kind() != FailureKind::WorkspaceLocked
            && !is_refusal(error)
        {
            self.mark_storage_failed(error);
        }
        result
    }

    pub(super) fn mark_storage_failed(&mut self, error: &Error) {
        if self.journal.storage_failed.is_none() {
            tracing::error!(
                chat_id = %self.chat_id,
                error_kind = error.diagnostic_name(),
                failure_code = error.kind().code(),
                error = storage_error_detail(error),
                "chat storage failed"
            );
        }
        self.journal.storage_failed = Some(error.to_string());
    }

    /// Records observations after any streamed text that precedes them.
    pub(super) fn record(&mut self, observations: Vec<ChatObservation>) {
        let _ = self.stage_observations(observations);
    }

    pub(super) fn stage_observations(
        &mut self,
        observations: Vec<ChatObservation>,
    ) -> Result<(), String> {
        let observations = self.observation_batch(observations);
        if observations.is_empty() {
            return Ok(());
        }
        let mut batch = ChatObservationBatch::new(self.chat_id.clone(), observations);
        batch.turn_start = self.turn_start.take();
        self.stage(batch)
    }

    pub(super) fn observation_batch(
        &mut self,
        mut observations: Vec<ChatObservation>,
    ) -> Vec<ChatObservation> {
        self.show_text();
        let mut batch = Vec::new();
        for buffer in &mut self.text {
            if buffer.saved < buffer.text.len() {
                batch.push(ChatObservation::AssistantTextAppend {
                    message_id: buffer.message_id.clone(),
                    turn_id: buffer.turn_id.clone(),
                    offset: buffer.saved,
                    text: buffer.text[buffer.saved..].to_owned(),
                });
                buffer.saved = buffer.text.len();
            }
        }
        batch.extend(self.pending_tools.drain(..).map(|(_, tool)| tool));
        batch.extend(self.drain_task_output());
        batch.append(&mut observations);
        self.checkpoint_at = None;
        batch
    }

    pub(super) fn stage(&mut self, batch: ChatObservationBatch) -> Result<(), String> {
        self.stage_batch(batch, None)
    }

    pub(super) fn stage_batch(
        &mut self,
        batch: ChatObservationBatch,
        ending: Option<&str>,
    ) -> Result<(), String> {
        if let Some(error) = self.journal.storage_failed.clone() {
            if !batch.observations.is_empty() || batch.turn_start.is_some() {
                self.lose_stop_checkpoint_prefix();
            }
            return Err(error);
        }
        let admitted = self
            .journal
            .admit_or_defer(
                &self.persistence,
                self.workspace_generation,
                batch,
                ending.map(str::to_owned),
            )
            .inspect_err(|error| self.journal.fail(error.clone()))?;
        if let Some(admitted) = admitted {
            self.record_admission(admitted);
        }
        Ok(())
    }

    pub(super) fn retry_deferred(&mut self) -> Result<(), String> {
        if let Some(admitted) = self
            .journal
            .retry_deferred(&self.persistence, self.workspace_generation)?
        {
            self.record_admission(admitted);
        }
        Ok(())
    }

    fn record_admission(&mut self, admitted: AdmittedObservation) {
        let AdmittedObservation {
            batch,
            ending,
            position,
        } = admitted;
        self.views.admitted(position, &batch);
        self.journal.accepted = position;
        if let Some(unattended) = &self.unattended
            && let Some(observed) = unattended.ending.get()
            && ending.as_deref() == Some(observed.turn_id.as_str())
        {
            let _ = observed.position.set(position);
        }
    }

    pub(super) fn observe_ending(&self, turn_id: &str, ending: &TurnEnding, at: Instant) {
        if let Some(unattended) = &self.unattended
            && unattended.turn_id.get().is_some_and(|id| id == turn_id)
        {
            let _ = unattended.ending.set(ObservedEnd {
                turn_id: turn_id.to_owned(),
                at,
                ending: ending.clone(),
                position: std::sync::OnceLock::new(),
            });
        }
    }

    pub(super) fn stage_ending(
        &mut self,
        batch: ChatObservationBatch,
        turn_id: &str,
    ) -> Result<(), String> {
        self.stage_batch(batch, Some(turn_id))
    }

    pub(super) fn record_observed_ending(&mut self, batch: ChatObservationBatch, turn_id: String) {
        let after_stop_pause = self.journal.storage_failed.is_some();
        let remaining_bytes = if !after_stop_pause {
            if self.stage_ending(batch.clone(), &turn_id).is_ok() {
                return;
            }
            MAX_PENDING_BYTES
        } else if let Some(checkpoint_bytes) = self
            .journal
            .pending_stop_pause
            .as_mut()
            .and_then(|pause| pause.checkpoint_bytes.take())
        {
            // Retry can save this ending after the full Stop checkpoint if no
            // intervening observation was lost. Both use the one recovery budget.
            MAX_PENDING_BYTES - checkpoint_bytes
        } else {
            return;
        };
        if recovery_batch_bytes(&batch).is_some_and(|bytes| bytes <= remaining_bytes) {
            self.journal.pending_ending = Some(PendingObservedEnding {
                turn_id,
                batch,
                after_stop_pause,
            });
        }
    }

    pub(super) fn settle_observed_ending(&mut self) -> Result<(), HostError> {
        if self
            .journal
            .pending_ending
            .as_ref()
            .is_some_and(|ending| ending.after_stop_pause)
        {
            self.settle_stop_pause()?;
        }
        if let Some(ending) = self.journal.pending_ending.take()
            && let Err(error) = self.stage_ending(ending.batch.clone(), &ending.turn_id)
        {
            self.journal.pending_ending = Some(ending);
            return Err(HostError::StorageFailed(error));
        }
        Ok(())
    }

    pub(super) fn saving(&self) -> bool {
        !self.journal.deferred.is_empty() || self.awaiting_confirmation()
    }

    pub(super) fn awaiting_confirmation(&self) -> bool {
        self.journal.accepted > self.journal.confirmations.borrow().committed
    }

    pub(super) fn on_confirmation(&mut self, report: Confirmation) {
        self.views.history_changed();
        self.journal.confirmed(report);
    }

    pub(super) async fn wait_for_admission(&mut self) -> Result<(), HostError> {
        while !self.journal.deferred.is_empty() {
            sleep_until(self.journal.admission_retry_at.unwrap_or_else(Instant::now)).await;
            self.retry_deferred().map_err(HostError::StorageFailed)?;
        }
        Ok(())
    }

    pub(super) async fn wait_for_save(&mut self) -> Result<(), HostError> {
        if !self.journal.deferred.is_empty() {
            if let Some(detail) = &self.journal.storage_failed {
                return Err(HostError::StorageFailed(detail.clone()));
            }
            self.wait_for_admission().await?;
        }
        self.wait_for_confirmation().await
    }

    pub(super) async fn wait_for_confirmation(&mut self) -> Result<(), HostError> {
        let accepted = self.journal.accepted;
        let confirmation = self
            .journal
            .confirmations
            .wait_for(|report| report.committed >= accepted || report.failure.is_some())
            .await
            .map_err(|_| HostError::Quitting)?
            .clone();
        let result = match &confirmation.failure {
            Some(error) if confirmation.committed < accepted => {
                Err(HostError::StorageFailed(error.clone()))
            }
            _ => Ok(()),
        };
        self.on_confirmation(confirmation);
        result
    }

    pub(super) async fn wait_for_save_bounded(&mut self) -> Result<(), HostError> {
        timeout(CLOSE_TIMEOUT, self.wait_for_save())
            .await
            .map_err(|_| HostError::Working)?
    }

    pub(super) fn stage_pause(&mut self) -> Result<(), String> {
        let batch = self.pause_batch();
        self.stage(batch)
    }

    pub(super) fn pause_batch(&mut self) -> ChatObservationBatch {
        self.queue_paused = true;
        let observations = self.observation_batch(Vec::new());
        let mut batch = ChatObservationBatch::new(self.chat_id.clone(), observations);
        batch.turn_start = self.turn_start.take();
        batch.pause_queue = true;
        batch
    }

    pub(super) fn stage_stop_pause(&mut self) -> Result<(), String> {
        let preserve_checkpoint = self.journal.storage_failed.is_none();
        let batch = self.pause_batch();
        self.stage(batch.clone()).inspect_err(|_| {
            self.journal.pending_stop_pause.get_or_insert_with(|| {
                let checkpoint_bytes = if preserve_checkpoint {
                    recovery_batch_bytes(&batch)
                } else {
                    None
                };
                let batch = if checkpoint_bytes.is_some() {
                    batch
                } else {
                    // A gap or oversized checkpoint still leaves the person's Stop in effect.
                    ChatObservationBatch {
                        pause_queue: true,
                        ..ChatObservationBatch::new(batch.chat_id, Vec::new())
                    }
                };
                PendingStopPause {
                    batch,
                    checkpoint_bytes,
                }
            });
        })
    }

    pub(super) fn lose_stop_checkpoint_prefix(&mut self) {
        if let Some(pause) = &mut self.journal.pending_stop_pause {
            pause.checkpoint_bytes = None;
        }
    }

    pub(super) fn settle_stop_pause(&mut self) -> Result<(), HostError> {
        if let Some(pause) = self.journal.pending_stop_pause.take()
            && let Err(error) = self.stage(pause.batch.clone())
        {
            self.journal.pending_stop_pause = Some(pause);
            return Err(HostError::StorageFailed(error));
        }
        Ok(())
    }

    /// Clears a storage error once the supervisor can read ownership or reconcile a lost runtime.
    pub(super) fn recover_storage(&mut self) -> Result<(), HostError> {
        if self.journal.storage_failed.is_none() {
            if matches!(self.problem, Some(ChatProblem::StorageFailed { .. })) {
                // The ownership read failed before submission and left the runtime intact.
                self.core(|core| match &self.unattended {
                    Some(unattended) => core
                        .automation_chat_owned_by_run(&self.chat_id, &unattended.settings.run_id)
                        .map(|_| ()),
                    None => core.chat(&self.chat_id).map(|_| ()),
                })
                .map_err(|error| HostError::StorageFailed(error.to_string()))?;
                self.problem = None;
            }
            return Ok(());
        }
        if self.saving() {
            return Err(HostError::StorageFailed(
                self.journal.storage_failed.clone().unwrap_or_default(),
            ));
        }
        self.journal.storage_failed = None;
        let has_observed_ending = self.journal.pending_ending.is_some();
        self.settle_observed_ending()?;
        self.settle_stop_pause()?;
        if self.journal.pending_runtime_loss.is_some() {
            self.settle_runtime_loss()?;
        } else if !has_observed_ending {
            let ending = TurnEnding::StoppedByTicketd(StopReason::StorageFailed);
            self.core(|core| {
                core.mark_chat_contact_lost(
                    Some(&self.chat_id),
                    &ending.detail().unwrap_or_default(),
                    &ending.key(),
                )?;
                Ok(())
            })
            .inspect_err(|error| self.mark_storage_failed(error))
            .map_err(|error| HostError::StorageFailed(error.to_string()))?;
        }
        if !matches!(self.problem, Some(ChatProblem::CleanupUnconfirmed { .. })) {
            self.problem = None;
        }
        Ok(())
    }

    pub(super) async fn recover_pending_storage(&mut self) -> Result<(), HostError> {
        if self.journal.storage_failed.is_none() {
            if self.journal.confirmations.borrow().failure.is_some() {
                // Another Chat's entry stopped the shared drain. Restart it from
                // that entry so this Chat's next save is not queued behind it.
                self.persistence.retry();
            }
            self.persistence
                .retry_admission()
                .map_err(HostError::StorageFailed)?;
            return self.recover_storage();
        }
        if self.awaiting_confirmation() {
            if self.journal.confirmations.borrow().failure.is_some() {
                self.persistence.retry();
            }
            let saved = timeout(CLOSE_TIMEOUT, self.wait_for_confirmation()).await;
            if matches!(saved, Ok(Err(_))) && self.awaiting_confirmation() {
                // The drain may have reported failure just as storage returned.
                self.persistence.retry();
                timeout(CLOSE_TIMEOUT, self.wait_for_confirmation())
                    .await
                    .map_err(|_| HostError::Working)??;
            }
        }
        self.persistence
            .retry_admission()
            .map_err(HostError::StorageFailed)?;
        if !self.journal.deferred.is_empty() {
            // Settle the retained prefix before the recovery records that follow it.
            timeout(CLOSE_TIMEOUT, async {
                self.wait_for_admission().await?;
                self.wait_for_confirmation().await
            })
            .await
            .map_err(|_| HostError::Working)??;
        }
        self.recover_storage()?;
        if self.saving() {
            self.wait_for_save_bounded().await?;
        }
        Ok(())
    }

    pub(super) fn settle_runtime_loss(&mut self) -> Result<(), HostError> {
        // Journal recovery must admit any earlier checkpoint or ending before cleanup.
        if self.journal.pending_ending.is_some() || self.journal.pending_stop_pause.is_some() {
            return Ok(());
        }
        let Some(loss) = self.journal.pending_runtime_loss.take() else {
            return Ok(());
        };
        let mut batch = ChatObservationBatch::new(self.chat_id.clone(), Vec::new());
        batch.turn_end.clone_from(&loss.turn);
        batch.pause_queue = loss.pause_queue;
        batch.runtime_loss = Some(ChatRuntimeLoss {
            detail: loss.ending.detail().unwrap_or_default(),
            ending: loss.ending.key(),
        });
        let saved = if let Some(turn) = &loss.turn {
            self.stage_ending(batch, turn.turn_id())
        } else {
            self.stage(batch)
        };
        if let Err(error) = saved {
            self.journal.pending_runtime_loss = Some(loss);
            return Err(HostError::StorageFailed(error));
        }
        Ok(())
    }
}

fn storage_error_detail(error: &Error) -> Option<String> {
    match error {
        Error::WorkspaceUnavailable { source, .. }
        | Error::Migration { source, .. }
        | Error::Restore { source, .. }
        | Error::SafetyCopy { source } => storage_error_detail(source),
        Error::PreMigrationBackup { source, .. } => storage_error_detail(source),
        Error::Database(source) => source.sqlite_error().map(ToString::to_string),
        Error::Directory(source) | Error::RestoreLock { source } => Some(source.kind().to_string()),
        Error::NoDataDirectory
        | Error::LegacyEffortWorkspace
        | Error::NewerSchema(_)
        | Error::UnknownWorkspaceMigration(_) => Some(error.to_string()),
        _ => None,
    }
}

fn recovery_batch_bytes(batch: &ChatObservationBatch) -> Option<usize> {
    let bytes = serde_json::to_vec(batch).ok()?.len();
    (bytes <= MAX_PENDING_BYTES).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_failure_to_confirm_an_accepted_position_blocks_the_chat() {
        let (_, confirmation) = watch::channel(Confirmation::default());
        let mut journal = Journal::new(confirmation);
        journal.set_accepted_position(4);

        journal.confirmed(Confirmation {
            committed: 4,
            failure: Some("another Chat failed to save".into()),
            ..Confirmation::default()
        });
        assert!(journal.failure().is_none());

        journal.confirmed(Confirmation {
            committed: 3,
            failure: Some("this Chat's accepted batch failed to save".into()),
            ..Confirmation::default()
        });
        assert_eq!(
            journal.failure().map(String::as_str),
            Some("this Chat's accepted batch failed to save")
        );
    }
}
