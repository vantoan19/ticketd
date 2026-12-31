//! What one Chat does while a change of who does its work is pending: nothing that
//! would start or feed a Turn there. The write boundary itself is the admission in
//! `advice.rs`; these keep work from being scheduled, consumed or closed for it.

use std::sync::Arc;

use ticketd_core::{ChatReleaseRecords, Error};

use super::background_tasks::task_label;
use super::{Command, Supervisor};
use crate::turn_ending::StopReason;
use crate::{HostError, OutstandingKind, OutstandingWork, Release};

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
            self.stop_runtime_inner(StopReason::ExplicitResume, true)
                .await;
        }
        let found = self.outstanding_work(true).await?;
        if found.outstanding.is_empty() {
            self.write_workspace_command(move |core| core.record_chat_release(&handover))
                .await?;
        }
        Ok(found)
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

        for (message, text) in &records.messages {
            found.push(outstanding(message, OutstandingKind::Message, text));
        }
        for (call, target) in &records.changes {
            found.push(outstanding(call, OutstandingKind::ServiceChange, target));
        }
        found
    }
}
