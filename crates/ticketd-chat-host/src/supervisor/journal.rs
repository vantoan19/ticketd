//! Journal admission, recovery and saving state for one Chat.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ticketd_core::{
    ChatObservation, ChatObservationBatch, ChatRuntimeLoss, ChatTurnReceipt, Error, FailureKind,
    Workspace,
};
use tokio::sync::{oneshot, watch};
use tokio::task::{JoinError, JoinHandle, spawn_blocking};
use tokio::time::{Instant, sleep_until, timeout};

use super::{Command, Supervisor, next_event, sleep_until_some};
use crate::StopReason;
use crate::TurnEnding;
use crate::host::{CLOSE_TIMEOUT, ChatProblem, HostError, is_refusal};
use crate::persistence::{
    BatchAdmission, Confirmation, DeferredObservationBudget, MAX_DRAIN_BATCH_BYTES,
    MAX_DRAIN_BATCH_ENTRIES, Persistence,
};
use crate::unattended::ObservedEnd;

const ADMISSION_RETRY: Duration = Duration::from_millis(125);

/// Bounded busy wait for saving a person's Chat input so brief same-process writes
/// (such as another Chat's `synchronous = FULL` journal commit on loaded disks) settle
/// cleanly while prolonged external Workspace locks still fail promptly.
const SEND_INPUT_BUSY_TIMEOUT: Duration = Duration::from_millis(400);
const INPUT_CHECKOUT_TIMEOUT: Duration = Duration::from_millis(700);

/// Set only by `test_hooks`: integration tests run many hosts at once, and a real
/// 700 ms is not enough for a loaded machine to check out input.
#[cfg(any(test, feature = "test-support"))]
static LONG_INPUT_CHECKOUT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn raise_input_checkout_timeout() {
    LONG_INPUT_CHECKOUT.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn input_checkout_timeout() -> Duration {
    #[cfg(any(test, feature = "test-support"))]
    if LONG_INPUT_CHECKOUT.load(std::sync::atomic::Ordering::Relaxed) {
        return Duration::from_secs(10);
    }
    INPUT_CHECKOUT_TIMEOUT
}
/// How long a write that no person waits on may wait for its checkout to start: the
/// Workspace's own busy wait, so a loaded computer does not fail what nobody retries.
const UNATTENDED_CHECKOUT_TIMEOUT: Duration = Duration::from_secs(10);

enum WorkspaceAccess {
    Read,
    Write,
}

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

impl PendingStopPause {
    fn pause_only(chat_id: String) -> Self {
        Self {
            batch: ChatObservationBatch {
                pause_queue: true,
                ..ChatObservationBatch::new(chat_id, Vec::new())
            },
            checkpoint_bytes: None,
        }
    }
}

struct PendingObservedEnding {
    turn_id: String,
    batch: ChatObservationBatch,
    after_stop_pause: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AdmissionPolicy {
    Ordinary,
    Checkpoint,
    StopPause,
}

struct DeferredObservation {
    batch: Arc<ChatObservationBatch>,
    encoded: Arc<[u8]>,
    stop_pause: bool,
    ending: Option<String>,
    retain_on_rejection: bool,
    _budget: DeferredObservationBudget,
}

struct AdmittedObservation {
    batch: Arc<ChatObservationBatch>,
    ending: Option<String>,
    position: u64,
}

type AdmissionResult = Result<Result<BatchAdmission, String>, JoinError>;

pub(super) enum JournalEvent {
    Confirmed(Confirmation),
    Retry,
    AdmissionFinished(AdmissionResult),
}

fn recorded_settings(batch: &ChatObservationBatch) -> Option<&str> {
    batch
        .observations
        .iter()
        .rev()
        .find_map(|observation| match observation {
            ChatObservation::EffectiveSettings { settings } => Some(settings.as_str()),
            _ => None,
        })
}

/// Whether `report` can change anything for a Chat whose newest batch is `accepted`.
fn concerns(report: &Confirmation, seen: &Confirmation, accepted: u64) -> bool {
    (report.committed != seen.committed && accepted > report.committed.min(seen.committed))
        || report.waiting_for_workspace != seen.waiting_for_workspace
        || report.failure != seen.failure
        || report.admission_failure != seen.admission_failure
}

pub(super) struct Journal {
    confirmations: watch::Receiver<Confirmation>,
    /// The last report this Chat acted on.
    seen: Confirmation,
    accepted: u64,
    storage_failed: Option<String>,
    pending_runtime_loss: Option<PendingRuntimeLoss>,
    // Batches waiting for the journal itself. Only the oldest can be admitted next.
    deferred: VecDeque<DeferredObservation>,
    admission_retry_at: Option<Instant>,
    admission: Option<JoinHandle<Result<BatchAdmission, String>>>,
    admission_recheck: Option<JoinHandle<Result<(), String>>>,
    input_checkout: Option<JoinHandle<()>>,
    #[cfg(test)]
    pub(super) before_claimed_write: Option<Box<dyn FnOnce() + Send + Sync>>,
    #[cfg(test)]
    pub(super) before_note_write: Option<Box<dyn FnOnce() + Send + Sync>>,
    admission_unconfirmed: bool,
    /// A refused attempt left an intact FIFO that Retry storage can admit.
    retained_prefix: bool,
    pending_stop_pause: Option<PendingStopPause>,
    pending_ending: Option<PendingObservedEnding>,
}

impl Journal {
    pub(super) fn new(confirmations: watch::Receiver<Confirmation>) -> Self {
        Self {
            confirmations,
            seen: Confirmation::default(),
            accepted: 0,
            storage_failed: None,
            pending_runtime_loss: None,
            deferred: VecDeque::new(),
            admission_retry_at: None,
            admission: None,
            admission_recheck: None,
            input_checkout: None,
            #[cfg(test)]
            before_claimed_write: None,
            #[cfg(test)]
            before_note_write: None,
            admission_unconfirmed: false,
            retained_prefix: false,
            pending_stop_pause: None,
            pending_ending: None,
        }
    }

    fn enqueue(
        &mut self,
        persistence: &Arc<Persistence>,
        generation: u64,
        batch: ChatObservationBatch,
        ending: Option<String>,
        policy: AdmissionPolicy,
    ) -> Result<(), String> {
        let (budget, encoded) = persistence.reserve_deferred(generation, &batch)?;
        self.deferred.push_back(DeferredObservation {
            batch: Arc::new(batch),
            encoded,
            ending,
            stop_pause: policy == AdmissionPolicy::StopPause,
            retain_on_rejection: policy != AdmissionPolicy::Ordinary || !self.deferred.is_empty(),
            _budget: budget,
        });
        Ok(())
    }

    fn start_admission(&mut self, persistence: &Arc<Persistence>, generation: u64) {
        if self.admission.is_some() || self.admission_unconfirmed {
            return;
        }
        if self.deferred.is_empty() {
            return;
        }
        self.admission_retry_at = None;
        let mut entries = Vec::with_capacity(self.deferred.len().min(MAX_DRAIN_BATCH_ENTRIES));
        let mut total_bytes = 0usize;
        for pending in &self.deferred {
            let bytes = pending.encoded.len();
            if entries.len() >= MAX_DRAIN_BATCH_ENTRIES
                || (!entries.is_empty()
                    && total_bytes.saturating_add(bytes) > MAX_DRAIN_BATCH_BYTES)
            {
                break;
            }
            total_bytes = total_bytes.saturating_add(bytes);
            entries.push((pending.batch.clone(), pending.encoded.clone()));
        }
        let persistence = persistence.clone();
        self.admission = Some(spawn_blocking(move || {
            persistence.try_accept_many(generation, entries)
        }));
    }

    fn finish_admission(
        &mut self,
        result: AdmissionResult,
    ) -> Result<Vec<AdmittedObservation>, String> {
        self.admission = None;
        match result {
            Ok(Ok(BatchAdmission::Accepted(positions))) => {
                let mut admitted = Vec::with_capacity(positions.len());
                for position in positions {
                    let Some(DeferredObservation { batch, ending, .. }) = self.deferred.pop_front()
                    else {
                        break;
                    };
                    admitted.push(AdmittedObservation {
                        batch,
                        ending,
                        position,
                    });
                }
                self.admission_retry_at = (!self.deferred.is_empty()).then(Instant::now);
                Ok(admitted)
            }
            Ok(Ok(BatchAdmission::Busy)) => {
                if let Some(head) = self.deferred.front_mut() {
                    head.retain_on_rejection = true;
                }
                self.admission_retry_at = Some(Instant::now() + ADMISSION_RETRY);
                Ok(Vec::new())
            }
            Ok(Err(error)) => {
                if self
                    .deferred
                    .front()
                    .is_some_and(|head| head.retain_on_rejection)
                {
                    self.retained_prefix |= self.storage_failed.is_none();
                } else {
                    // An ordinary first attempt was definitively refused. Only
                    // a durable prefix or an explicitly retained checkpoint is recoverable.
                    if let Some(stop) = self.deferred.iter().find(|pending| pending.stop_pause) {
                        self.pending_stop_pause =
                            Some(PendingStopPause::pause_only(stop.batch.chat_id.clone()));
                        self.pending_ending = None;
                    }
                    self.deferred.clear();
                    self.admission_retry_at = None;
                    self.retained_prefix = false;
                }
                self.fail(error.clone());
                Err(error)
            }
            Err(error) => {
                // An interrupted worker may have handed the batch to SQLite. Never
                // replay it or move past its unconfirmed position in this generation.
                self.admission_unconfirmed = true;
                self.retained_prefix = false;
                let detail = format!("Chat journal admission did not complete: {error}");
                self.fail(detail.clone());
                Err(detail)
            }
        }
    }

    pub(super) async fn next_event(&mut self) -> JournalEvent {
        let retry = self
            .admission_retry_at
            .filter(|_| self.storage_failed.is_none());
        let (accepted, seen, confirmations) = (self.accepted, &self.seen, &mut self.confirmations);
        // Every opened Chat hears of every save, and one that wakes reads the Workspace.
        let confirmed = async {
            confirmations
                .wait_for(|report| concerns(report, seen, accepted))
                .await
                .map(|report| report.clone())
        };
        tokio::select! {
            Ok(report) = confirmed => JournalEvent::Confirmed(report),
            result = wait_admission(&mut self.admission) => JournalEvent::AdmissionFinished(result),
            () = sleep_until_some(retry) => JournalEvent::Retry,
        }
    }

    fn reconcile_failure(&mut self, report: &Confirmation) {
        if self.accepted > report.committed
            && let Some(error) = &report.failure
        {
            self.storage_failed = Some(error.clone());
        }
    }

    fn confirmed(&mut self, report: Confirmation) {
        self.reconcile_failure(&report);
        self.seen = report;
    }

    pub(super) fn accept(&mut self, position: u64) {
        self.accepted = position;
        // The Workspace drain can report failure before this admission completion
        // reaches the supervisor. Reconcile that report without advancing `seen`,
        // so `next_event()` still wakes once for an already-committed batch and
        // triggers `on_confirmation` (`views.history_changed()`).
        let report = self.confirmations.borrow().clone();
        self.reconcile_failure(&report);
    }

    pub(super) fn accepted_position(&self) -> u64 {
        self.accepted
    }

    pub(super) fn waiting_for_admission(&self) -> bool {
        !self.deferred.is_empty()
    }

    pub(super) fn deferred_batches(&self) -> impl Iterator<Item = &ChatObservationBatch> {
        self.deferred.iter().map(|deferred| deferred.batch.as_ref())
    }

    /// Whether an answer or withdrawal of this request still waits to be admitted. Its
    /// preview is made from the request, so the request is kept until then.
    pub(super) fn resolution_pending(&self, id: &str) -> bool {
        self.deferred_batches().flat_map(|batch| &batch.observations).any(|observation| {
            matches!(observation, ChatObservation::InteractionResolved { interaction_id, .. } if interaction_id == id)
        })
    }

    pub(super) fn pending_recorded_settings(&self) -> Option<&str> {
        self.deferred
            .iter()
            .rev()
            .find_map(|deferred| recorded_settings(&deferred.batch))
    }

    pub(super) fn pending_batch_count(&self) -> usize {
        self.deferred.len()
    }

    pub(super) fn discard_rejected_idle_settings(&mut self) {
        if self.admission.is_some() || self.admission_unconfirmed {
            return;
        }
        let Some(tail) = self.deferred.back_mut() else {
            return;
        };
        let batch = Arc::make_mut(&mut tail.batch);
        batch.observations.retain(|observation| {
            !matches!(observation, ChatObservation::EffectiveSettings { .. })
        });
        if batch.observations.is_empty()
            && batch.turn_start.is_none()
            && batch.turn_end.is_none()
            && batch.runtime_loss.is_none()
            && !batch.pause_queue
        {
            self.deferred.pop_back();
            if self.deferred.is_empty() {
                self.admission_retry_at = None;
            }
        }
    }

    pub(super) fn failure(&self) -> Option<&String> {
        self.storage_failed.as_ref()
    }

    pub(super) fn fail(&mut self, detail: String) {
        self.storage_failed = Some(detail);
    }

    pub(super) fn rechecking_admission(&self) -> bool {
        self.admission_recheck
            .as_ref()
            .is_some_and(|task| !task.is_finished())
    }

    pub(super) fn input_checkout_running(&self) -> bool {
        self.input_checkout
            .as_ref()
            .is_some_and(|task| !task.is_finished())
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

    #[cfg(test)]
    pub(super) fn set_confirmations(&mut self, confirmations: watch::Receiver<Confirmation>) {
        self.confirmations = confirmations;
    }

    #[cfg(test)]
    pub(super) fn set_accepted_position(&mut self, position: u64) {
        self.accepted = position;
    }
}

async fn wait_admission(
    task: &mut Option<JoinHandle<Result<BatchAdmission, String>>>,
) -> AdmissionResult {
    match task {
        Some(task) => task.await,
        None => std::future::pending().await,
    }
}

impl Supervisor {
    pub(super) fn remember_runtime_loss(
        &mut self,
        ending: TurnEnding,
        turn: Option<String>,
        pause_queue: bool,
    ) {
        if pause_queue {
            self.supersede_queue_resume();
        }
        self.journal
            .pending_runtime_loss
            .get_or_insert_with(|| PendingRuntimeLoss {
                ending,
                turn: turn.map(|id| self.persistence.receipt_reader.capture(id)),
                pause_queue,
            });
    }

    #[cfg(test)]
    pub(super) fn core<T>(
        &self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut workspace = (self.open_workspace)()?;
        call(&mut workspace)
    }

    pub(super) async fn read_user_input<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.run_workspace_io(
            input_checkout_timeout(),
            WorkspaceAccess::Read,
            Some(SEND_INPUT_BUSY_TIMEOUT),
            move |workspace| call(workspace),
        )
        .await?
        .map_err(Into::into)
    }

    pub(super) async fn write_user_input<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.write_input_off_task(SEND_INPUT_BUSY_TIMEOUT, call)
            .await
    }

    pub(super) async fn write_input_off_task<T: Send + 'static>(
        &mut self,
        busy_timeout: Duration,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.views.history_changed();
        let result = self
            .run_workspace_io(
                input_checkout_timeout(),
                WorkspaceAccess::Write,
                Some(busy_timeout),
                call,
            )
            .await?;
        if let Err(error) = &result
            && error.kind() != FailureKind::WorkspaceLocked
            && !is_refusal(error)
        {
            self.mark_storage_failed(error);
        }
        result.map_err(Into::into)
    }

    pub(super) async fn read_workspace_command<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.run_workspace_io(
            input_checkout_timeout(),
            WorkspaceAccess::Read,
            None,
            move |workspace| call(workspace),
        )
        .await?
        .map_err(Into::into)
    }

    pub(super) async fn write_workspace_command<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.write_workspace_command_within(input_checkout_timeout(), call)
            .await
    }

    /// A write nobody retries, such as an Automation run's first message: it waits as
    /// long as the Workspace's own busy wait instead of failing the run the way a
    /// person's input fails, for them to send again.
    pub(super) async fn write_unattended_command<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.write_workspace_command_within(UNATTENDED_CHECKOUT_TIMEOUT, call)
            .await
    }

    async fn write_workspace_command_within<T: Send + 'static>(
        &mut self,
        checkout_timeout: Duration,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, HostError> {
        self.views.history_changed();
        let result = self
            .run_workspace_io(checkout_timeout, WorkspaceAccess::Write, None, call)
            .await?;
        if let Err(error) = &result
            && !is_refusal(error)
        {
            self.mark_storage_failed(error);
        }
        result.map_err(Into::into)
    }

    /// Clears a scheduled usage-limit continuation if one is set, without marking the
    /// Chat's storage failed when an unrelated writer holds the Workspace lock.
    pub(super) async fn clear_continue_at_if_set(&mut self) {
        if self.journal.failure().is_some() {
            return;
        }
        let chat_id = self.chat_id.clone();
        let scheduled = matches!(
            self.run_workspace_io(
                input_checkout_timeout(),
                WorkspaceAccess::Read,
                None,
                move |core| {
                    // A pending handover keeps the restart while it holds the Chat.
                    Ok(core.chat(&chat_id)?.continue_at.is_some()
                        || core
                            .open_chat_handover(&chat_id)?
                            .is_some_and(|handover| handover.continue_at.is_some()))
                },
            )
            .await,
            Ok(Ok(true))
        );
        if !scheduled {
            return;
        }
        let chat_id = self.chat_id.clone();
        match self
            .run_workspace_io(
                input_checkout_timeout(),
                WorkspaceAccess::Write,
                None,
                move |core| core.set_chat_continue_at(&chat_id, None),
            )
            .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::warn!(
                    chat_id = %self.chat_id,
                    error = %error,
                    "failed to clear scheduled usage-limit continuation"
                );
            }
            Err(error) => {
                tracing::warn!(
                    chat_id = %self.chat_id,
                    error = %error,
                    "workspace write failed while clearing scheduled usage-limit continuation"
                );
            }
        }
    }

    async fn run_workspace_io<T: Send + 'static>(
        &mut self,
        checkout_timeout: Duration,
        access: WorkspaceAccess,
        busy_timeout: Option<Duration>,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Result<Result<T, Error>, HostError> {
        if self.journal.input_checkout_running() {
            return Err(HostError::Working);
        }
        let open = self.open_workspace.clone();
        let lifecycle = self.lifecycle.clone();
        let generation = self.workspace_generation;
        let lease = Arc::new(AtomicBool::new(false));
        let worker_lease = lease.clone();
        let (reply, mut answer) = oneshot::channel();
        // SQLite's wall-clock wait still runs when Tokio's test clock is paused.
        let write_deadline = std::time::Instant::now() + checkout_timeout;
        let deadline = Instant::now() + checkout_timeout;
        #[cfg(test)]
        let before_claimed_write = if matches!(access, WorkspaceAccess::Write) {
            self.journal.before_claimed_write.take()
        } else {
            None
        };
        self.journal.input_checkout = Some(spawn_blocking(move || {
            let checked_out = (|| -> Result<Result<T, Error>, HostError> {
                lifecycle.serving()?;
                let mut workspace = match open() {
                    Ok(workspace) => workspace,
                    Err(error) => return Ok(Err(error)),
                };
                lifecycle.serving()?;
                if generation != lifecycle.workspace_generation() {
                    return Err(HostError::StorageFailed(
                        "The Workspace changed while saving Chat input.".into(),
                    ));
                }
                if std::time::Instant::now() >= write_deadline
                    || worker_lease.swap(true, Ordering::SeqCst)
                {
                    return Err(HostError::Working);
                }
                #[cfg(test)]
                if let Some(before_claimed_write) = before_claimed_write {
                    before_claimed_write();
                }
                Ok(match busy_timeout {
                    Some(wait) => workspace.try_chat_write_before(wait, write_deadline, call),
                    None => call(&mut workspace),
                })
            })();
            let _ = reply.send(checked_out);
        }));
        let mut checkout_deadline = Some(deadline);
        let completed = loop {
            let journal = &mut self.journal;
            tokio::select! {
                biased;
                Some(routed) = self.commands.control.recv(), if matches!(access, WorkspaceAccess::Write) => {
                    let Some(command) = self.command_after_stop(routed) else {
                        continue;
                    };
                    match command {
                        Command::Shutdown(why, reply) => {
                            if self.pending_shutdown.is_none() {
                                self.shutting_down = true;
                                self.stop_revision += 1;
                                self.supersede_queue_resume();
                                self.views.cancel_attaches();
                                self.pending_shutdown = Some(why);
                                if why == StopReason::TimeLimit
                                    && let Some(unattended) = &self.unattended
                                {
                                    self.pending_shutdown_save = Some(unattended.begin_shutdown_save());
                                }
                                let claimed = lease.swap(true, Ordering::SeqCst);
                                let cleanup = Box::pin(self.stop_runtime(why)).await;
                                if !claimed {
                                    // The worker cannot start mutating after shutdown.
                                    let _ = reply.send(cleanup);
                                    return Err(HostError::Quitting);
                                }
                                let mut reason = cleanup.unwrap_or_default();
                                if !reason.is_empty() {
                                    reason.push_str(". ");
                                }
                                reason.push_str("a Workspace operation was still running at shutdown");
                                let _ = reply.send(Some(reason));
                            } else {
                                let _ = reply.send(Some("a Workspace operation was still running at shutdown".into()));
                            }
                        }
                        Command::Stop(reply) => {
                            let result = if self.shutting_down {
                                Err(HostError::Quitting)
                            } else {
                                self.note_stop_for_handover();
                                Box::pin(self.stop_requested(true)).await
                            };
                            let _ = reply.send(result);
                        }
                        Command::StopForHandover(reply) => {
                            let result = if self.shutting_down {
                                Err(HostError::Quitting)
                            } else {
                                Box::pin(self.stop_for_handover()).await
                            };
                            let _ = reply.send(result);
                        }
                        Command::StopOrdinary(reply) => {
                            let result = if self.shutting_down {
                                Err(HostError::Quitting)
                            } else if self.unattended.is_some() {
                                Ok(false)
                            } else {
                                self.note_stop_for_handover();
                                Box::pin(self.stop_requested(true)).await.map(|()| true)
                            };
                            let _ = reply.send(result);
                        }
                        _ => {}
                    }
                }
                result = &mut answer => break result,
                () = sleep_until_some(checkout_deadline) => {
                    let claimed = lease.swap(true, Ordering::SeqCst);
                    if matches!(access, WorkspaceAccess::Read) || !claimed {
                        // Cancel an unclaimed checkout before it can run later.
                        // A claimed read can finish without changing Chat storage.
                        return Err(HostError::Working);
                    }
                    // Preserve the started write's outcome without holding Stop or Shutdown.
                    checkout_deadline = None;
                }
                event = journal.next_event() => match event {
                    JournalEvent::Confirmed(report) => self.on_confirmation(report),
                    JournalEvent::Retry => self.retry_deferred(),
                    JournalEvent::AdmissionFinished(result) => {
                        let _ = self.receive_admission(result);
                    }
                },
                Some(done) = self.finished.recv() => self.on_done(done),
                () = sleep_until_some(self.stop_deadline) => {
                    let _ = self.on_timer();
                }
                event = next_event(&mut self.runtime) => {
                    self.on_event(event);
                    self.flush_if_due();
                }
            }
        };
        self.journal.input_checkout = None;
        completed.map_err(|_| HostError::Quitting)?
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
        self.stage_batch(batch, None, false)
    }

    pub(super) fn stage_batch(
        &mut self,
        batch: ChatObservationBatch,
        ending: Option<&str>,
        retain_on_rejection: bool,
    ) -> Result<(), String> {
        let policy = if retain_on_rejection {
            AdmissionPolicy::Checkpoint
        } else {
            AdmissionPolicy::Ordinary
        };
        self.stage_with_policy(batch, ending, policy)
    }

    fn stage_with_policy(
        &mut self,
        batch: ChatObservationBatch,
        ending: Option<&str>,
        policy: AdmissionPolicy,
    ) -> Result<(), String> {
        if let Some(error) = self.journal.storage_failed.clone() {
            if !batch.observations.is_empty() || batch.turn_start.is_some() {
                self.lose_stop_checkpoint_prefix();
            }
            return Err(error);
        }
        let start = !self.journal.waiting_for_admission();
        self.journal
            .enqueue(
                &self.persistence,
                self.workspace_generation,
                batch,
                ending.map(str::to_owned),
                policy,
            )
            .inspect_err(|error| self.journal.fail(error.clone()))?;
        if start {
            self.retry_deferred();
        }
        Ok(())
    }

    pub(super) fn retry_deferred(&mut self) {
        self.journal
            .start_admission(&self.persistence, self.workspace_generation);
    }

    pub(super) fn receive_admission(&mut self, result: AdmissionResult) -> Result<(), String> {
        for admitted in self.journal.finish_admission(result)? {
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
        if let Some(settings) = recorded_settings(&batch) {
            self.permissions.admit_recorded(settings);
        }
        self.views.admitted(position, &batch);
        self.journal.accept(position);
        if let Some(unattended) = &self.unattended {
            if unattended.turn_id.get().is_some_and(|id| {
                batch
                    .turn_start
                    .as_ref()
                    .is_some_and(|start| start.turn_id() == id)
            }) {
                let _ = unattended.start_position.set(position);
            }
            if let Some(observed) = unattended.ending.get()
                && ending.as_deref() == Some(observed.turn_id.as_str())
            {
                let _ = observed.position.set(position);
            }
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
        self.stage_batch(batch, Some(turn_id), true)
    }

    pub(super) fn record_observed_ending(&mut self, batch: ChatObservationBatch, turn_id: String) {
        if batch.pause_queue {
            self.supersede_queue_resume();
        }
        if self.journal.retained_prefix
            && self.journal.storage_failed.is_some()
            && self
                .journal
                .enqueue(
                    &self.persistence,
                    self.workspace_generation,
                    batch.clone(),
                    Some(turn_id.clone()),
                    AdmissionPolicy::Checkpoint,
                )
                .is_ok()
        {
            return;
        }
        let after_stop_pause = self.journal.storage_failed.is_some();
        let limit = self.persistence.recovery_batch_limit();
        let remaining_bytes = if !after_stop_pause {
            if self.stage_ending(batch.clone(), &turn_id).is_ok() {
                return;
            }
            limit
        } else if let Some(checkpoint_bytes) = self
            .journal
            .pending_stop_pause
            .as_mut()
            .and_then(|pause| pause.checkpoint_bytes.take())
        {
            // Retry can save this ending after the full Stop checkpoint if no
            // intervening observation was lost. Both use the one recovery budget.
            limit - checkpoint_bytes
        } else {
            return;
        };
        if recovery_batch_bytes(&batch, limit).is_some_and(|bytes| bytes <= remaining_bytes) {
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

    pub(super) async fn wait_for_admission_attempt(&mut self) -> Result<(), HostError> {
        loop {
            tokio::select! {
                biased;
                result = wait_admission(&mut self.journal.admission) => {
                    return self.receive_admission(result).map_err(HostError::StorageFailed);
                }
                event = next_event(&mut self.runtime) => {
                    self.on_event(event);
                    self.flush_if_due();
                }
            }
        }
    }

    pub(super) fn admission_running(&self) -> bool {
        self.journal.admission.is_some()
    }

    pub(super) async fn wait_for_admission(&mut self) -> Result<(), HostError> {
        while self.journal.waiting_for_admission() {
            if self.journal.admission_unconfirmed {
                return Err(HostError::StorageFailed(
                    self.journal.storage_failed.clone().unwrap_or_default(),
                ));
            }
            if !self.admission_running() {
                let retry = self.journal.admission_retry_at.unwrap_or_else(Instant::now);
                self.drive(sleep_until(retry)).await;
                self.retry_deferred();
            }
            self.wait_for_admission_attempt().await?;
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
        let mut confirmations = self.journal.confirmations.clone();
        let confirmation = self
            .drive(async move {
                confirmations
                    .wait_for(|report| report.committed >= accepted || report.failure.is_some())
                    .await
                    .map(|report| report.clone())
            })
            .await
            .map_err(|_| HostError::Quitting)?;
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
        self.supersede_queue_resume();
        self.queue_paused = true;
        let observations = self.observation_batch(Vec::new());
        let mut batch = ChatObservationBatch::new(self.chat_id.clone(), observations);
        batch.turn_start = self.turn_start.take();
        batch.pause_queue = true;
        batch
    }

    pub(super) fn stage_stop_pause(&mut self) -> Result<(), String> {
        self.stop_pause_epoch = self.accepted_stop_epoch;
        let preserve_checkpoint = self.journal.storage_failed.is_none();
        let batch = self.pause_batch();
        self.stage_with_policy(batch.clone(), None, AdmissionPolicy::StopPause)
            .inspect_err(|_| {
                self.journal.pending_stop_pause.get_or_insert_with(|| {
                    let checkpoint_bytes = if preserve_checkpoint {
                        recovery_batch_bytes(&batch, self.persistence.recovery_batch_limit())
                    } else {
                        None
                    };
                    if checkpoint_bytes.is_some() {
                        PendingStopPause {
                            batch,
                            checkpoint_bytes,
                        }
                    } else {
                        // A gap or oversized checkpoint still leaves the person's Stop in effect.
                        PendingStopPause::pause_only(batch.chat_id)
                    }
                });
            })
    }

    pub(super) fn lose_stop_checkpoint_prefix(&mut self) {
        self.journal.retained_prefix = false;
        if let Some(pause) = &mut self.journal.pending_stop_pause {
            pause.checkpoint_bytes = None;
        }
    }

    pub(super) fn settle_stop_pause(&mut self) -> Result<(), HostError> {
        if let Some(pause) = self.journal.pending_stop_pause.take()
            && let Err(error) =
                self.stage_with_policy(pause.batch.clone(), None, AdmissionPolicy::StopPause)
        {
            self.journal.pending_stop_pause = Some(pause);
            return Err(HostError::StorageFailed(error));
        }
        Ok(())
    }

    /// Clears a storage error once the supervisor can read ownership or reconcile a lost runtime.
    pub(super) async fn recover_storage(&mut self) -> Result<(), HostError> {
        if self.journal.storage_failed.is_none() {
            if matches!(self.problem, Some(ChatProblem::StorageFailed { .. })) {
                // The ownership read failed before submission and left the runtime intact.
                let problem = self.problem.clone();
                let chat_id = self.chat_id.clone();
                let run_id = self
                    .unattended
                    .as_ref()
                    .map(|unattended| unattended.settings.run_id.clone());
                self.read_workspace_within(CLOSE_TIMEOUT, move |core| match run_id {
                    Some(run_id) => core
                        .unattended_chat_owned_by_run(&chat_id, &run_id)
                        .map(|_| ()),
                    None => core.chat(&chat_id).map(|_| ()),
                })
                .await
                .ok_or(HostError::Working)?
                .map_err(|error| HostError::StorageFailed(error.to_string()))?;
                if self.problem == problem && self.journal.storage_failed.is_none() {
                    self.problem = None;
                }
            }
            return Ok(());
        }
        if self.saving() {
            return Err(HostError::StorageFailed(
                self.journal.storage_failed.clone().unwrap_or_default(),
            ));
        }
        self.journal.storage_failed = None;
        self.journal.retained_prefix = false;
        let has_observed_ending = self.journal.pending_ending.is_some();
        self.settle_observed_ending()?;
        self.settle_stop_pause()?;
        if self.journal.pending_runtime_loss.is_none() && !has_observed_ending {
            let ending = TurnEnding::StoppedByTicketd(StopReason::StorageFailed);
            self.remember_runtime_loss(ending, None, false);
            self.settle_runtime_loss()?;
            self.wait_for_save_bounded().await?;
        } else if self.journal.pending_runtime_loss.is_some() {
            self.settle_runtime_loss()?;
        }
        if !matches!(self.problem, Some(ChatProblem::CleanupUnconfirmed { .. })) {
            self.problem = None;
        }
        Ok(())
    }

    async fn recheck_admission(&mut self) -> Result<(), HostError> {
        let mut recheck = match self.journal.admission_recheck.take() {
            Some(task) => task,
            None => {
                if self.journal.confirmation().admission_failure.is_none() {
                    return Ok(());
                }
                let persistence = self.persistence.clone();
                spawn_blocking(move || persistence.retry_admission())
            }
        };
        match self.drive(timeout(CLOSE_TIMEOUT, &mut recheck)).await {
            Ok(result) => result
                .map_err(|_| HostError::Quitting)?
                .map_err(HostError::StorageFailed),
            Err(_) => {
                // Retry observes this checkout's actual result before starting another.
                self.journal.admission_recheck = Some(recheck);
                Err(HostError::Working)
            }
        }
    }

    pub(super) async fn recover_pending_storage(&mut self) -> Result<(), HostError> {
        if self.journal.storage_failed.is_none() {
            if self.journal.confirmations.borrow().failure.is_some() {
                // Another Chat's entry stopped the shared drain. Restart it from
                // that entry so this Chat's next save is not queued behind it.
                self.persistence.retry();
            }
            self.recheck_admission().await?;
            return self.recover_storage().await;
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
        self.recheck_admission().await?;
        if !self.journal.deferred.is_empty() {
            // Settle the retained prefix before the recovery records that follow it.
            timeout(CLOSE_TIMEOUT, async {
                self.wait_for_admission().await?;
                self.wait_for_confirmation().await
            })
            .await
            .map_err(|_| HostError::Working)??;
        }
        self.recover_storage().await?;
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
            self.stage_batch(batch, None, true)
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
        Error::Directory(source) | Error::RestoreLock { source } | Error::UploadLock { source } => {
            Some(source.kind().to_string())
        }
        Error::NoDataDirectory
        | Error::LegacyEffortWorkspace
        | Error::NewerSchema(_)
        | Error::UnknownWorkspaceMigration(_) => Some(error.to_string()),
        _ => None,
    }
}

fn recovery_batch_bytes(batch: &ChatObservationBatch, limit: usize) -> Option<usize> {
    let bytes = serde_json::to_vec(batch).ok()?.len();
    (bytes <= limit).then_some(bytes)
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

    async fn next_confirmation(journal: &mut Journal) -> Option<Confirmation> {
        let event = timeout(Duration::from_millis(50), journal.next_event()).await;
        match event {
            Ok(JournalEvent::Confirmed(report)) => {
                journal.confirmed(report.clone());
                Some(report)
            }
            _ => None,
        }
    }

    async fn woken(journal: &mut Journal) -> bool {
        next_confirmation(journal).await.is_some()
    }

    #[tokio::test(start_paused = true)]
    async fn another_chats_save_does_not_wake_a_chat_with_nothing_waiting() {
        let (line, receiver) = watch::channel(Confirmation::default());
        let mut journal = Journal::new(receiver);
        line.send_modify(|report| report.committed = 4);
        assert!(!woken(&mut journal).await);

        // Its own batch, also when that was saved before the Chat learned its position.
        line.send_modify(|report| report.committed = 5);
        journal.accepted = 5;
        assert!(woken(&mut journal).await);
        assert!(!woken(&mut journal).await);

        // What holds saves back concerns every Chat, in both directions.
        for waiting in [true, false] {
            line.send_modify(|report| report.waiting_for_workspace = waiting);
            assert!(woken(&mut journal).await);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn admission_reconciling_an_already_committed_batch_still_wakes_next_event() {
        let (line, receiver) = watch::channel(Confirmation::default());
        let mut journal = Journal::new(receiver);

        // Drain commits the batch before `AdmissionFinished` reaches `record_admission`.
        line.send_modify(|report| report.committed = 5);
        journal.accept(5);

        // `next_event()` must still wake once so `on_confirmation` runs `views.history_changed()`.
        let report = next_confirmation(&mut journal)
            .await
            .expect("already-committed batch must still wake next_event() after admission");
        assert_eq!(report.committed, 5);
        assert!(journal.failure().is_none());

        // Once confirmed, it stays quiet until another relevant change arrives.
        assert!(!woken(&mut journal).await);

        // If the drain reported a failure before admission finished for a newer batch,
        // `accept()` still records `storage_failed` immediately and wakes `next_event()`.
        line.send_modify(|report| report.failure = Some("disk full".into()));
        journal.accept(6);
        assert_eq!(journal.failure().map(String::as_str), Some("disk full"));
        let failure_report = next_confirmation(&mut journal)
            .await
            .expect("failure reported before admission must still wake next_event()");
        assert_eq!(failure_report.failure.as_deref(), Some("disk full"));
    }

    #[tokio::test(start_paused = true)]
    async fn fifty_five_idle_chats_do_not_wake_for_other_saves_but_wake_on_failures() {
        use std::collections::HashSet;
        use tokio::sync::mpsc;

        const IDLE_CHATS: usize = 55;

        let (line, receiver) = watch::channel(Confirmation::default());
        let mut active = Journal::new(receiver);
        let (woke_tx, mut woke_rx) = mpsc::unbounded_channel();

        let idle_tasks: Vec<_> = (0..IDLE_CHATS)
            .map(|idx| {
                let mut idle = Journal::new(line.subscribe());
                let woke_tx = woke_tx.clone();
                tokio::spawn(async move {
                    while let JournalEvent::Confirmed(report) = idle.next_event().await {
                        idle.confirmed(report.clone());
                        if woke_tx.send((idx, report)).is_err() {
                            break;
                        }
                    }
                })
            })
            .collect();

        // Give the idle tasks a chance to enter next_event().
        tokio::task::yield_now().await;

        // The active Chat wakes promptly for each of its own commits.
        for step in 1..=12 {
            active.accepted = step;
            line.send_modify(|report| report.committed = step);
            let report = next_confirmation(&mut active)
                .await
                .expect("active Chat should wake for its own commit");
            assert_eq!(report.committed, step);
        }

        // Commits for another Chat do not wake the now-caught-up Chat or any of the 55 idle Chats.
        for step in 13..=15 {
            line.send_modify(|report| report.committed = step);
        }
        assert!(!woken(&mut active).await);
        assert!(
            timeout(Duration::from_millis(50), woke_rx.recv())
                .await
                .is_err(),
            "idle Chats should not wake for another Chat's commits"
        );

        async fn expect_all_idle_woke(
            woke_rx: &mut mpsc::UnboundedReceiver<(usize, Confirmation)>,
            count: usize,
        ) -> Vec<Confirmation> {
            let mut seen_chats = HashSet::new();
            let mut reports = Vec::with_capacity(count);
            for _ in 0..count {
                let (idx, report) = timeout(Duration::from_millis(500), woke_rx.recv())
                    .await
                    .expect("all idle Chats should wake promptly")
                    .expect("idle wakeup channel should remain open");
                assert!(
                    seen_chats.insert(idx),
                    "each idle Chat should wake once per failure change"
                );
                reports.push(report);
            }
            reports
        }

        // Save failure changes wake every Chat in both directions.
        for failure in [Some("workspace locked".to_owned()), None] {
            line.send_modify(|report| report.failure = failure.clone());
            let active_report = next_confirmation(&mut active)
                .await
                .expect("active Chat should wake on save failure change");
            assert_eq!(active_report.failure, failure);
            let idle_reports = expect_all_idle_woke(&mut woke_rx, IDLE_CHATS).await;
            assert!(idle_reports.iter().all(|report| report.failure == failure));
        }

        // Admission failure changes wake every Chat in both directions.
        for admission_failure in [Some("journal full".to_owned()), None] {
            line.send_modify(|report| report.admission_failure = admission_failure.clone());
            let active_report = next_confirmation(&mut active)
                .await
                .expect("active Chat should wake on admission failure change");
            assert_eq!(active_report.admission_failure, admission_failure);
            let idle_reports = expect_all_idle_woke(&mut woke_rx, IDLE_CHATS).await;
            assert!(
                idle_reports
                    .iter()
                    .all(|report| report.admission_failure == admission_failure)
            );
        }

        // Subsequent unrelated commits stay silent again.
        line.send_modify(|report| report.committed = 16);
        assert!(!woken(&mut active).await);
        assert!(
            timeout(Duration::from_millis(50), woke_rx.recv())
                .await
                .is_err(),
            "idle Chats should remain quiet after failures clear"
        );

        for task in idle_tasks {
            task.abort();
        }
    }
}
