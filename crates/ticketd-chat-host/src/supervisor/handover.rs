//! What one Chat does while a change of who does its work is pending: nothing that
//! would start or feed a Turn there. The write boundary itself is the admission in
//! `advice.rs`; these keep work from being scheduled, consumed or closed for it.

use std::sync::Arc;

use ticketd_core::{
    ChatReleaseRecords, ChatSessionOrigin, Error, HandoverPhase, HandoverTarget, HandoverWait,
};
use tokio::time::{Instant, timeout};

use super::background_tasks::{TaskStop, ask_task_stops, task_label};
use super::{
    Command, DispatchProgress, Done, INTERRUPT_TIMEOUT, QUEUE_READ_RETRY, Reply, StopState,
    Supervisor,
};
use crate::handover::{
    account::{ACCOUNT_CHANGED, CLAUDE_ACCOUNT_CHANGED, OpeningAccount},
    destination_name,
};
use crate::host::{HostLifecycle, is_refusal};
use crate::turn_ending::StopReason;
use crate::{
    HostError, InterruptOutcome, InterruptRequest, OutstandingKind, OutstandingWork, Problem,
    ProblemKind, Release, SessionStart, StartSettings,
};

mod recovery;

/// The work ID that stands for all of it: the program is closed with whatever runs.
const STOP_EVERYTHING: &str = "all";

/// The host asks a fresh supervisor to open the destination and give it the message.
pub(crate) struct OpeningRequest {
    pub(crate) handover_id: String,
    pub(crate) message_id: String,
    pub(crate) to: HandoverTarget,
    /// The Chat's Stops when the person continued. A later one keeps it unsent.
    pub(crate) stop_epoch: u64,
    pub(crate) approved_account: Option<OpeningAccount>,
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
    /// The Chat's Stops when the person continued.
    pub(super) stop_epoch: u64,
    pub(super) approved_account: Option<OpeningAccount>,
    reason: Option<(HandoverWait, Option<String>)>,
    chat_id: String,
    lifecycle: Arc<HostLifecycle>,
}

impl Drop for HandoverOpening {
    fn drop(&mut self) {
        let signals = &self.lifecycle.handovers;
        if self.attempt.is_some() {
            signals.look_at(&self.chat_id);
        } else {
            let (why, sentence) = self.reason.take().unwrap_or((HandoverWait::Reopened, None));
            signals.never_sent(&self.chat_id, &self.handover_id, why, sentence);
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
    /// The Turn was asked to stop by itself or for the handover: its end says nothing
    /// about the sub-agents that run beside it, which end when the Harness says so.
    pub(super) leaves_helpers: bool,
    /// How much was saved, and whether the Chat was quiet, when last compared.
    pub(super) seen: Option<(u64, bool)>,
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
            self.permissions.start_with(start_picks(&request.to));
            self.handover.opening = Some(HandoverOpening {
                name: destination_name(&request.to),
                handover_id: request.handover_id,
                message_id: request.message_id,
                attempt: None,
                stop_epoch: request.stop_epoch,
                approved_account: request.approved_account,
                reason: None,
                chat_id: self.chat_id.clone(),
                lifecycle: Arc::clone(&self.lifecycle),
            });
            if self.lifecycle.advice_stops().epoch(&self.chat_id) != request.stop_epoch {
                self.end_opening(HandoverWait::Stopped, None);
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
    pub(super) fn end_opening(&mut self, why: HandoverWait, sentence: Option<String>) {
        // A Stop is still noted for it, in case the program gives it back unread.
        if why == HandoverWait::Stopped
            && let Some(opening) = &self.handover.opening
            && opening.attempt.is_some()
        {
            self.lifecycle
                .handovers
                .never_sent(&self.chat_id, &opening.handover_id, why, None);
        }
        if let Some(mut opening) = self.handover.opening.take_if(|o| o.attempt.is_none()) {
            opening.reason = Some((why, sentence));
        }
    }

    /// The same, for a problem with the destination itself.
    pub(super) fn fail_opening(&mut self, detail: &str) {
        if let Some(opening) = &self.handover.opening {
            let reason = format!("{} couldn't start: {detail}", opening.name);
            self.end_opening(HandoverWait::Refused, Some(reason));
        }
    }

    /// The destination's start failed. A sign-in it lacks is the person's to fix first.
    pub(super) fn fail_opening_with(&mut self, problem: &Problem) {
        if matches!(
            problem.message.as_str(),
            ACCOUNT_CHANGED | CLAUDE_ACCOUNT_CHANGED
        ) {
            self.end_opening(HandoverWait::Changed, Some(problem.message.clone()));
        } else if matches!(
            problem.kind,
            ProblemKind::LoginRequired | ProblemKind::NotInstalled
        ) {
            self.end_opening(HandoverWait::SignIn, Some(problem.message.clone()));
        } else {
            self.fail_opening(&problem.message);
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
            _ => {
                let stops = self.lifecycle.advice_stops().epoch(&self.chat_id);
                if self
                    .handover
                    .opening
                    .as_ref()
                    .is_some_and(|opening| opening.stop_epoch != stops)
                {
                    self.end_opening(HandoverWait::Stopped, None);
                }
                self.fail_opening("ticketd could not send the message.");
            }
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
            self.continue_state.held_while_sent = self.continue_state.sent;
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
            | Command::ContinueAfterLimit(_, reply)
            | Command::ContinueInterrupted { reply, .. }
            | Command::SendQueuedNow { reply, .. }
            | Command::Resend { reply, .. }
            | Command::Resume { reply, .. }
            | Command::PrepareFirstSend { reply, .. } => {
                let _ = reply.send(Err(refused));
                None
            }
            // A planning prompt would be saved into the held Chat's Queue.
            Command::SendUnattended { reply, .. } => {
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

    /// Noted before a Stop: a message that waits to be sent then waits for the
    /// person's click instead.
    pub(super) fn note_stop_for_handover(&self) {
        let stops = self.lifecycle.advice_stops();
        let Some(handover) = stops.held(&self.chat_id).map(str::to_owned) else {
            return;
        };
        drop(stops);
        self.lifecycle
            .handovers
            .person_stopped(&self.chat_id, &handover);
        self.lifecycle.handovers.look_at(&self.chat_id);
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
        self.handover.leaves_helpers = true;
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

    /// The handover's own Stop: asks the Harness to end the Turn, and each sub-agent
    /// and background task it can stop by itself. It closes nothing, so what can only
    /// end with the program stays listed until the person stops everything.
    pub(super) async fn stop_for_handover(&mut self) -> Result<(), HostError> {
        self.processed_stop_epoch = self.lifecycle.advice_stops().epoch(&self.chat_id);
        self.expire_part_questions();
        self.continue_state.cancel();
        self.clear_continue_at_if_set().await;
        self.fence_queue_dispatch();
        // Nothing is to be told to the main agent after a Stop.
        self.sub_agents.drop_finished();
        if let Some(dispatch) = self.dispatching.as_mut() {
            dispatch.finished.clear();
        }
        // Where the Harness can stop sub-agents, its Stop of the Turn ends them with it,
        // as the person's own Stop does. Where it can't, they run on and stay named.
        self.handover.leaves_helpers = !self.stops_alone(OutstandingKind::SubAgent);
        if self.active.is_some() {
            self.interrupt();
        } else if self.unconfirmed_start.is_some()
            || self.dispatching.as_ref().is_some_and(|d| d.starts_turn)
        {
            self.stop_when_turn_known = true;
            self.stop = Some(StopState::Requested);
            self.stop_deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
        } else {
            self.stop_helpers_at_rest().await;
        }
        self.views.invalidate_live();
        Ok(())
    }

    /// With no Turn to stop, each sub-agent and task is asked by itself. One that
    /// refuses is still named, and one that ended is gone by itself.
    async fn stop_helpers_at_rest(&mut self) {
        if self.stops_alone(OutstandingKind::SubAgent) {
            let sub_agents: Vec<String> = self
                .sub_agents
                .running_titles()
                .map(|(native, _)| native.to_owned())
                .collect();
            for native in sub_agents {
                let _ = self.stop_sub_agent(&native).await;
            }
        }
        let Some(runtime) = &self.runtime else {
            return;
        };
        let (handle, generation, done) = (
            runtime.handle.clone(),
            runtime.generation,
            self.done.clone(),
        );
        // The ones this Harness can stop; their ends arrive as events.
        let tasks = self.stop_requests_for(None, TaskStop::Person);
        tokio::spawn(async move {
            ask_task_stops(&handle, generation, &done, tasks).await;
        });
    }

    /// Whether this Chat's Harness can stop one of these without closing.
    fn stops_alone(&self, kind: OutstandingKind) -> bool {
        self.adapter.as_ref().is_some_and(|adapter| {
            let harness = adapter.harness();
            match kind {
                OutstandingKind::SubAgent => harness.sub_agents.stop,
                OutstandingKind::BackgroundTask => harness.background_tasks.stop,
                _ => false,
            }
        })
    }

    /// The person's choice to close the program although something still runs. Release
    /// then asks for the same proof of its exit as ever.
    async fn stop_everything(&mut self) -> Result<(), HostError> {
        let chat = self.chat_id.clone();
        let waiting = self
            .read_workspace_command(move |core| core.open_chat_handover(&chat))
            .await?
            .is_some_and(|handover| handover.phase == HandoverPhase::Waiting);
        // Later the program is the destination's, or there is none.
        if !waiting || self.runtime.is_none() {
            return Ok(());
        }
        let running = if self.active.is_none() {
            self.sub_agents.running_titles().count()
        } else {
            0
        };
        self.preserve_model_and_effort_for_reopen();
        // Nothing is recorded as ended before the exit is confirmed.
        self.handover.leaves_helpers = true;
        // An unconfirmed exit keeps the program listed.
        let _ = self.close_for_person(running).await;
        self.handover.leaves_helpers = false;
        Ok(())
    }

    pub(super) async fn stop_handover_work(&mut self, work_id: &str) -> Result<Release, HostError> {
        if !self.held() {
            return Err(Error::Chat("This Chat has no pending handoff.".to_owned()).into());
        }
        let listed = self.outstanding_work(false).await?;
        if work_id == STOP_EVERYTHING {
            self.stop_everything().await?;
        } else if let Some(work) = listed.outstanding.iter().find(|work| work.id == work_id) {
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

    /// Held, and nothing this task watches still runs or is being saved.
    pub(super) fn held_idle(&self) -> bool {
        self.held() && !self.working() && !self.saving()
    }

    /// Whether anything this task watches still runs or has yet to go out.
    fn working(&self) -> bool {
        self.active.is_some()
            || self.opening.is_some()
            || self.dispatching.is_some()
            || self.unconfirmed_start.is_some()
            || !self.sub_agents.is_empty()
            || self.has_pending_sub_agent_start()
            || self.sub_agents.grace_deadline().is_some()
            || !self.background_tasks.is_empty()
            || self.opening_waits()
    }

    /// Refused before anything is written, when what only this task holds would be lost.
    pub(super) fn require_replaceable(&self) -> Result<(), HostError> {
        if let Some(detail) = self.journal.failure() {
            return Err(HostError::StorageFailed(detail.to_string()));
        }
        // The step is taken again once it is saved.
        if self.saving() {
            return Err(HostError::Working);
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
        if records.planning {
            found.push(crate::handover::planning_outstanding());
        }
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

        let stops_sub_agents = self.stops_alone(OutstandingKind::SubAgent);
        let stops_tasks = self.stops_alone(OutstandingKind::BackgroundTask);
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
            // It has no ID yet to be asked by.
            found.push(OutstandingWork {
                stoppable: false,
                ..sub_agent("starting", "A sub-agent that is starting")
            });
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
