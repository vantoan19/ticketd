//! What one Chat does while a change of who does its work is pending: nothing that
//! would start or feed a Turn there. The write boundary itself is the admission in
//! `advice.rs`; these keep work from being scheduled, consumed or closed for it.

use std::sync::Arc;

use ticketd_core::{ChatReleaseRecords, ChatSessionOrigin, Error, HandoverPhase, HandoverTarget};
use tokio::time::{Instant, timeout};

use super::background_tasks::task_label;
use super::{
    Command, DispatchProgress, Done, INTERRUPT_TIMEOUT, QUEUE_READ_RETRY, Reply, StopState,
    Supervisor,
};
use crate::handover::{CLOSED_BEFORE_SENT, STOPPED_BEFORE_SENT, destination_name};
use crate::host::{HostLifecycle, is_refusal};
use crate::turn_ending::StopReason;
use crate::{
    HostError, InterruptOutcome, InterruptRequest, OutstandingKind, OutstandingWork, Release,
    SessionStart, StartSettings,
};

mod recovery;

/// The host asks a fresh supervisor to open the destination and give it the message.
pub(crate) struct OpeningRequest {
    pub(crate) handover_id: String,
    pub(crate) message_id: String,
    pub(crate) to: HandoverTarget,
    /// The Chat's Stops when the person continued. A later one keeps it unsent.
    pub(crate) stop_epoch: u64,
}

/// The destination's message, from the request until the write of its attempt has been
/// answered. However it goes away, it tells the host: no way out can forget to.
pub(super) struct HandoverOpening {
    pub(super) handover_id: String,
    pub(super) message_id: String,
    name: String,
    /// The submission that carries it, once recorded. From then the saved delivery
    /// evidence says what happened.
    pub(super) attempt: Option<String>,
    reason: Option<String>,
    chat_id: String,
    lifecycle: Arc<HostLifecycle>,
}

impl Drop for HandoverOpening {
    fn drop(&mut self) {
        let signals = &self.lifecycle.handovers;
        if self.attempt.is_some() {
            signals.look_at(&self.chat_id);
        } else {
            let reason = self.reason.take();
            signals.never_sent(
                &self.chat_id,
                &self.handover_id,
                reason.unwrap_or_else(|| CLOSED_BEFORE_SENT.to_owned()),
            );
        }
    }
}

/// The destination starts with the choices on its row, and without one for permissions
/// in the mode of its Harness that asks first: never with what the source was allowed.
fn start_picks(to: &HandoverTarget) -> StartSettings {
    let asks_first = || {
        ticketd_core::harnesses::descriptor(&to.harness)?
            .asking_permission()
            .map(str::to_owned)
    };
    StartSettings {
        model: to.model.clone(),
        forget_recorded_model: to.model.is_none(),
        effort: to.effort.clone(),
        retain_effort_if_supported: false,
        permission: to.permission.clone().or_else(asks_first),
    }
}

fn outstanding(id: &str, kind: OutstandingKind, title: impl Into<String>) -> OutstandingWork {
    OutstandingWork {
        id: id.to_owned(),
        kind,
        title: title.into(),
        stoppable: false,
        stopping: false,
    }
}

fn program() -> OutstandingWork {
    outstanding(
        "program",
        OutstandingKind::Program,
        "The program running this Chat",
    )
}

/// What a supervisor remembers of the handover that holds its Chat.
#[derive(Default)]
pub(super) struct Watch {
    /// What the last release named, for views.
    pub(super) outstanding: Vec<OutstandingWork>,
    pub(super) opening: Option<HandoverOpening>,
    /// The handover this supervisor was asked to open a destination for, so a Stop
    /// during it is not about outgoing work. It outlives `opening`; a later handover
    /// of the same Chat has another ID.
    opens_for: Option<String>,
    /// How much was saved, and whether the Chat was quiet, when last compared.
    seen: Option<(u64, bool)>,
}

impl Supervisor {
    pub(super) fn start_opening(&mut self, request: OpeningRequest, reply: Reply<()>) {
        if self.lifecycle.advice_stops().held(&self.chat_id) != Some(&request.handover_id) {
            let _ = reply.send(Err(Error::Chat(
                "This handoff is no longer waiting.".to_owned(),
            )
            .into()));
            return;
        }
        if self.handover.opening.is_none() {
            self.handover.opens_for = Some(request.handover_id.clone());
            self.permissions.start_with(start_picks(&request.to));
            self.handover.opening = Some(HandoverOpening {
                name: destination_name(&request.to),
                handover_id: request.handover_id,
                message_id: request.message_id,
                attempt: None,
                reason: None,
                chat_id: self.chat_id.clone(),
                lifecycle: Arc::clone(&self.lifecycle),
            });
            if self.lifecycle.advice_stops().epoch(&self.chat_id) != request.stop_epoch {
                self.end_opening(STOPPED_BEFORE_SENT);
            }
        }
        let _ = reply.send(Ok(()));
    }

    /// Whether the destination's message has yet to be tried.
    pub(super) fn opening_waits(&self) -> bool {
        self.handover
            .opening
            .as_ref()
            .is_some_and(|opening| opening.attempt.is_none())
    }

    /// The message will not be tried, for this reason. One already tried is left to its
    /// delivery evidence.
    pub(super) fn end_opening(&mut self, reason: &str) {
        if let Some(mut opening) = self.handover.opening.take_if(|o| o.attempt.is_none()) {
            opening.reason = Some(reason.to_owned());
        }
    }

    /// The same, for a problem with the destination itself.
    pub(super) fn fail_opening(&mut self, detail: &str) {
        if let Some(opening) = &self.handover.opening {
            let reason = format!("{} couldn't start: {detail}", opening.name);
            self.end_opening(&reason);
        }
    }

    /// The one thing that goes out of a held Chat: the destination opens a new session
    /// and is given the message. Nothing is tried twice, except that a busy Workspace
    /// is asked again before anything was recorded.
    pub(super) async fn pump_opening(&mut self) {
        let Some(message_id) = self
            .handover
            .opening
            .as_ref()
            .map(|opening| opening.message_id.clone())
        else {
            return;
        };
        let lookup = self.chat_id.clone();
        let Some(read) = self
            .read_queue_workspace(move |core| core.chat(&lookup))
            .await
        else {
            return;
        };
        let chat = match read {
            Ok(chat) => chat,
            Err(error) if is_refusal(&error) => return self.fail_opening(&error.to_string()),
            Err(_) => {
                self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                return;
            }
        };
        if self.runtime.is_none() {
            self.open(&chat, SessionStart::New, ChatSessionOrigin::New, None, None);
            return;
        }
        let stop_revision = self.stop_revision;
        let progress = self
            .defer_image_steer_or_dispatch(&message_id, false, false)
            .await;
        match progress {
            DispatchProgress::WorkspaceBusy if self.stop_revision == stop_revision => {
                self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
            }
            // Does nothing once the attempt is recorded.
            _ => self.fail_opening("ticketd could not send the message."),
        }
    }

    pub(super) fn outstanding(&self) -> Vec<OutstandingWork> {
        if self.held() {
            self.handover.outstanding.clone()
        } else {
            Vec::new()
        }
    }

    /// Run at the end of every turn of the loop: tells the host to look again once more
    /// has been saved, or the Chat has gone quiet.
    pub(super) fn signal_handover(&mut self) {
        if !self.held() {
            self.handover.seen = None;
            return;
        }
        if self.saving() {
            return;
        }
        let now = (self.journal.accepted_position(), self.held_idle());
        let news = match self.handover.seen.replace(now) {
            Some((saved, idle)) => saved != now.0 || (now.1 && !idle),
            None => true,
        };
        if news {
            self.lifecycle.handovers.look_at(&self.chat_id);
        }
    }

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
            self.continue_state.cancel_unsent();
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
            Command::ScheduleSaved { reply, .. }
            | Command::ScheduleReviewHandoff(reply)
            | Command::SendReleased { reply, .. } => {
                let _ = reply.send(Ok(()));
                None
            }
            command => Some(command),
        }
    }

    /// Noted before a Stop: one that arrives while the handover still waits for work
    /// to end cancels it. In review there is nothing to stop, and the review stays.
    pub(super) fn note_stop_for_handover(&self) {
        let stops = self.lifecycle.advice_stops();
        let Some(handover) = stops.held(&self.chat_id).map(str::to_owned) else {
            return;
        };
        drop(stops);
        if !self.held_idle() && self.handover.opens_for.as_ref() != Some(&handover) {
            self.lifecycle
                .handovers
                .person_stopped(&self.chat_id, &handover);
        }
    }

    /// The Turn alone: its sub-agents and background tasks run on, each to be stopped
    /// or waited for by itself.
    fn interrupt_turn_alone(&mut self) {
        let (Some(runtime), Some(active)) = (&self.runtime, &self.active) else {
            return;
        };
        if self.stop.is_some() {
            return;
        }
        let (handle, done, generation) = (
            runtime.handle.clone(),
            self.done.clone(),
            runtime.generation,
        );
        let request = InterruptRequest {
            generation,
            expected_turn: active.native.clone(),
        };
        self.stop = Some(StopState::Requested);
        self.stop_deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
        tokio::spawn(async move {
            let outcome = timeout(INTERRUPT_TIMEOUT, handle.interrupt(request))
                .await
                .unwrap_or(InterruptOutcome::Unconfirmed);
            let _ = done.send(Done::Interrupted {
                generation,
                outcome,
            });
        });
    }

    pub(super) async fn stop_handover_work(&mut self, work_id: &str) -> Result<Release, HostError> {
        if !self.held() {
            return Err(Error::Chat("This Chat has no pending handoff.".to_owned()).into());
        }
        let listed = self.outstanding_work(false).await?;
        if let Some(work) = listed.outstanding.iter().find(|work| work.id == work_id) {
            if !work.stoppable {
                return Err(Error::Chat(
                    "This cannot be stopped on its own. Wait for it to end.".to_owned(),
                )
                .into());
            }
            match work.kind {
                OutstandingKind::Turn => self.interrupt_turn_alone(),
                OutstandingKind::SubAgent => self.stop_sub_agent(work_id).await?,
                OutstandingKind::BackgroundTask => self.stop_background_task(work_id).await?,
                // Never listed as stoppable.
                OutstandingKind::Message
                | OutstandingKind::ServiceChange
                | OutstandingKind::Saving
                | OutstandingKind::Program => {}
            }
        }
        let left = self.outstanding_work(false).await?;
        self.handover.outstanding.clone_from(&left.outstanding);
        self.views.invalidate_live();
        Ok(left)
    }

    /// Held, and nothing this task watches still runs.
    pub(super) fn held_idle(&self) -> bool {
        self.held()
            && self.active.is_none()
            && self.opening.is_none()
            && self.dispatching.is_none()
            && self.unconfirmed_start.is_none()
            && self.sub_agents.is_empty()
            && !self.has_pending_sub_agent_start()
            && self.sub_agents.grace_deadline().is_none()
            && self.background_tasks.is_empty()
            && !self.saving()
            && !self.opening_waits()
    }

    /// Refused before anything is written, when what only this task holds would be lost.
    pub(super) fn require_replaceable(&self) -> Result<(), HostError> {
        if let Some(detail) = self.journal.failure() {
            return Err(HostError::StorageFailed(detail.to_string()));
        }
        if self.saving() {
            return Err(Error::Chat(
                "This Chat is still saving what happened. Try again in a moment.".to_owned(),
            )
            .into());
        }
        if !self.prepared_queue_edits.is_empty() {
            return Err(Error::Chat(
                "A queued message is being edited in another window. Finish that first.".to_owned(),
            )
            .into());
        }
        if self.runtime.is_some() || self.opening.is_some() {
            return Err(Error::Chat("Work is still running in this Chat.".to_owned()).into());
        }
        Ok(())
    }

    pub(super) fn require_replaceable_now(&self) -> Result<(), HostError> {
        if self.saving() || self.journal.failure().is_some() {
            return Err(HostError::Working);
        }
        if self.runtime.is_some() || self.opening.is_some() {
            return Err(Error::Chat("Work is still running in this Chat.".to_owned()).into());
        }
        Ok(())
    }

    /// Nothing is closed while anything is outstanding. Otherwise the program is
    /// closed, everything it said is saved, and the question is asked once more.
    pub(super) async fn release(&mut self) -> Result<Release, HostError> {
        let handover = self
            .lifecycle
            .advice_stops()
            .held(&self.chat_id)
            .map(str::to_owned)
            .ok_or_else(|| Error::Chat("This Chat has no pending handoff.".to_owned()))?;
        let found = self.outstanding_work(false).await?;
        if !found.outstanding.is_empty() {
            return Ok(found);
        }
        // Nobody can approve for a program that is about to close.
        self.expire_part_questions();
        if self.runtime.is_some() || self.lifecycle.has_retired_permission_runtime(&self.chat_id) {
            // A cancelled handover leaves the source as it was: what it has not been
            // told yet goes with the next message.
            let news = self.sub_agents.set_news_aside();
            self.preserve_model_and_effort_for_reopen();
            self.stop_runtime_inner(StopReason::ExplicitResume, true)
                .await;
            self.sub_agents.bring_news_back(news);
        }
        let found = self.outstanding_work(true).await?;
        if found.outstanding.is_empty() {
            // A busy Workspace is not broken storage: the step is taken again.
            self.write_user_input(move |core| core.record_chat_release(&handover))
                .await?;
        }
        Ok(found)
    }

    /// Trash gives a claimed Chat back to its source, so the destination's program
    /// goes first: what it reports while closing is saved as its own. Returns why its
    /// exit is not confirmed, which keeps the handle but not the Chat from the Trash.
    pub(super) async fn close_destination_before_trash(
        &mut self,
    ) -> Result<Option<String>, HostError> {
        let chat = self.chat_id.clone();
        let open = self
            .read_workspace_command(move |core| core.open_chat_handover(&chat))
            .await?;
        let claimed = open.is_some_and(|handover| {
            matches!(
                handover.phase,
                HandoverPhase::Starting | HandoverPhase::Sending | HandoverPhase::Unknown
            )
        });
        if !claimed {
            return Ok(None);
        }
        self.expire_part_questions();
        let unconfirmed = self.stop_runtime_inner(StopReason::Trashed, true).await;
        if self.saving() {
            let _ = self.wait_for_save_bounded().await;
        }
        Ok(unconfirmed)
    }

    /// What this task and the saved records still name. Only once the program was
    /// closed does a program that may be live count against the release.
    async fn outstanding_work(&mut self, closed: bool) -> Result<Release, HostError> {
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
        let mut lost = None;
        if closed {
            let lifecycle = Arc::clone(&self.lifecycle);
            let chat = self.chat_id.clone();
            lost = self
                .drive(async move { lifecycle.close_lost_runtimes(&chat).await })
                .await;
        }
        let chat = self.chat_id.clone();
        let records = self
            .read_workspace_command(move |core| core.chat_release_records(&chat))
            .await?;
        let mut found = self.outstanding_from(&records);
        let unconfirmed = closed
            && (records.program
                || lost.is_some()
                || self.runtime.is_some()
                || self.lifecycle.has_retired_permission_runtime(&self.chat_id));
        if unconfirmed
            || self.opening.is_some()
            || self.lifecycle.has_pending_open_cleanup(&self.chat_id)
        {
            found.push(program());
        }
        Ok(Release {
            outstanding: found,
            lost_turn: records.lost_turn,
        })
    }

    fn outstanding_from(&self, records: &ChatReleaseRecords) -> Vec<OutstandingWork> {
        let mut found = Vec::new();
        let stopping = self.stop.is_some() || self.sub_agents.person_stopping().is_some();
        let turn = self
            .active
            .as_ref()
            .map(|active| &active.turn_id)
            .or(records.active_turn.as_ref());
        // A start ticketd made itself has no saved message to name.
        let starting = self
            .dispatching
            .as_ref()
            .map(|dispatch| &dispatch.attempt)
            .or(self.unconfirmed_start.as_ref())
            .filter(|_| records.messages.is_empty());
        if let Some(turn) = turn {
            found.push(OutstandingWork {
                stoppable: true,
                stopping,
                ..outstanding(turn, OutstandingKind::Turn, "The current Turn")
            });
        } else if let Some(attempt) = starting {
            found.push(outstanding(
                attempt,
                OutstandingKind::Turn,
                "A Turn that is starting",
            ));
        } else if self.sub_agents.grace_deadline().is_some() {
            found.push(outstanding(
                "resume",
                OutstandingKind::Turn,
                "The Agent may go on by itself",
            ));
        }

        let harness = self.adapter.as_ref().map(|adapter| adapter.harness());
        let stops_sub_agents = harness.is_some_and(|harness| harness.sub_agents.stop);
        let stops_tasks = harness.is_some_and(|harness| harness.background_tasks.stop);
        let sub_agent = |id: &str, title: &str| OutstandingWork {
            stoppable: stops_sub_agents,
            stopping,
            ..outstanding(id, OutstandingKind::SubAgent, title)
        };
        for (native, title) in &records.sub_agents {
            found.push(sub_agent(native, title));
        }
        for (native, title) in self.sub_agents.running_titles() {
            if !records.sub_agents.iter().any(|(saved, _)| saved == native) {
                found.push(sub_agent(native, title.unwrap_or("A sub-agent")));
            }
        }
        if self.has_pending_sub_agent_start() {
            found.push(sub_agent("starting", "A sub-agent that is starting"));
        }

        let task = |id: &str, title: String| OutstandingWork {
            stoppable: stops_tasks,
            stopping: self
                .background_tasks
                .get(id)
                .is_some_and(|task| task.stop.is_some()),
            ..outstanding(id, OutstandingKind::BackgroundTask, title)
        };
        for saved in &records.background_tasks {
            found.push(task(&saved.native_id, task_label(saved)));
        }
        for native in self.background_tasks.keys() {
            if !records
                .background_tasks
                .iter()
                .any(|saved| &saved.native_id == native)
            {
                found.push(task(native, "A background task".to_owned()));
            }
        }

        if let Some(opening) = &self.handover.opening
            && records
                .messages
                .iter()
                .all(|(id, _)| id != &opening.message_id)
        {
            found.push(outstanding(
                &opening.message_id,
                OutstandingKind::Message,
                format!("The message to {}", opening.name),
            ));
        }
        for (message, text) in &records.messages {
            found.push(outstanding(message, OutstandingKind::Message, text));
        }
        for (call, target) in &records.changes {
            found.push(outstanding(call, OutstandingKind::ServiceChange, target));
        }
        found
    }
}
