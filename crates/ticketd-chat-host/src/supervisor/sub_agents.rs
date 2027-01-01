//! Running sub-agents, their direct input, and when to wake the main agent.

use super::*;
use ticketd_core::Workspace;

pub(super) enum PreparedSubAgentInput {
    Ready {
        handle: Arc<dyn HarnessRuntime>,
        request: SendSubAgentRequest,
        admission: PromptAdmission,
    },
    Stale {
        request: SendSubAgentRequest,
        error: HostError,
    },
}

/// What the Chat keeps of a sub-agent of this session, for the words ticketd says about it.
struct SubAgentNote {
    /// The sub-agent that started it; `None` when the main agent did.
    parent: Option<String>,
    title: String,
    /// What it said last.
    report: Option<String>,
    /// The Chat's turn that was running when it started, if one was. Codex files a
    /// sub-agent's completion under the turn that started it, so only that turn sees it
    /// finish.
    spawned_in: Option<String>,
}

pub(super) struct News {
    finished: Vec<Finished>,
    names: Vec<(String, SubAgentNote)>,
}

pub(super) struct SubAgents {
    /// The sub-agents running in this runtime, by native ID, and whether each runs in the
    /// background. One in the foreground ends with its turn.
    running: HashMap<String, bool>,
    /// The run each of them is in, by native ID, for the harness that names runs: a frame of
    /// an earlier run that arrives after a resume is late.
    sub_agent_runs: HashMap<String, String>,
    /// What the Chat remembers of this session's sub-agents, by native ID.
    sub_agent_notes: HashMap<String, SubAgentNote>,
    /// While a sub-agent has just finished with no turn running: until when the main agent
    /// is still expected to resume by itself, and the Chat stays working.
    wake_until: Option<Instant>,
    /// Direct sub-agents that finished with no turn running and have not been told to the
    /// main agent, for a harness that never resumes it by itself.
    unreported: Vec<Finished>,
    /// From when ticketd may wake the main agent for them: a moment after the first
    /// finished, so those finishing together are covered by one message.
    wake_after: Option<Instant>,
    /// When `pump` last looked at whether to wake the main agent. A deadline that fell
    /// due after that look still gets its timer, so the wake is never lost to the gap
    /// between the look and the next wait; one that fell due before it is not polled
    /// again, so a wake that is blocked does not spin.
    wake_polled: Instant,
    /// The message that wakes the main agent is on its way; the turn it starts is the
    /// first turn seen next. Names the sub-agent whose finish it follows.
    wake_sent: Option<Option<NativeSubAgentId>>,
    /// How many wake messages this Chat has sent, which names the next.
    wakes: u32,
    /// The person asked to close the harness. At rest the Chat reports how many
    /// sub-agents were running, once the harness is confirmed closed.
    stopping_for_person: Option<usize>,
}

impl SubAgents {
    pub(super) fn new() -> Self {
        Self {
            running: HashMap::new(),
            sub_agent_runs: HashMap::new(),
            sub_agent_notes: HashMap::new(),
            wake_until: None,
            unreported: Vec::new(),
            wake_after: None,
            wake_polled: Instant::now(),
            wake_sent: None,
            wakes: 0,
            stopping_for_person: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.running.clear();
        self.sub_agent_runs.clear();
        self.sub_agent_notes.clear();
        self.drop_finished();
        self.wake_sent = None;
        self.wake_until = None;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.running.is_empty()
    }

    /// The running ones by native ID, with what the Chat calls each.
    pub(super) fn running_titles(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.running.keys().map(|native| {
            let title = self.sub_agent_notes.get(native).map(|note| &*note.title);
            (native.as_str(), title)
        })
    }

    pub(super) fn len(&self) -> usize {
        self.running.len()
    }

    pub(super) fn keep_background(&mut self) {
        self.running.retain(|_, background| *background);
    }

    pub(super) fn person_stopping(&self) -> Option<usize> {
        self.stopping_for_person
    }

    pub(super) fn descendants(&self, sub_agent: &str) -> HashSet<String> {
        let mut owners: HashSet<String> = HashSet::from([sub_agent.to_owned()]);
        // Nested sub-agents hang from it through their parents.
        loop {
            let before = owners.len();
            for (native, note) in &self.sub_agent_notes {
                if note
                    .parent
                    .as_ref()
                    .is_some_and(|parent| owners.contains(parent))
                {
                    owners.insert(native.clone());
                }
            }
            if owners.len() == before {
                break;
            }
        }
        owners
    }

    pub(super) fn mark_polled(&mut self) {
        self.wake_polled = Instant::now();
    }

    pub(super) fn grace_deadline(&self) -> Option<Instant> {
        self.wake_until
    }

    pub(super) fn clear_grace(&mut self) {
        self.wake_until = None;
    }

    pub(super) fn expire_grace(&mut self, now: Instant) -> bool {
        self.wake_until.take_if(|at| *at <= now).is_some()
    }

    pub(super) fn wake_deadline(&self) -> Option<Instant> {
        self.wake_after.filter(|at| *at > self.wake_polled)
    }

    pub(super) fn wake_scheduled(&self) -> bool {
        self.wake_after.is_some()
    }

    pub(super) fn sending_wake(&self) -> bool {
        self.wake_sent.is_some()
    }

    pub(super) fn take_wake_origin(&mut self) -> Option<Option<NativeSubAgentId>> {
        self.wake_sent.take()
    }

    pub(super) fn finished_waiting(&self) -> bool {
        !self.unreported.is_empty()
    }

    pub(super) fn drop_finished(&mut self) {
        self.unreported.clear();
        self.wake_after = None;
    }

    pub(super) fn take_finished(&mut self) -> Vec<Finished> {
        let finished = std::mem::take(&mut self.unreported);
        if !finished.is_empty() {
            self.wake_after = None;
        }
        finished
    }

    /// The finished results not yet told, with the names they are told by, across a
    /// close that forgets this runtime's sub-agents.
    pub(super) fn set_news_aside(&mut self) -> News {
        let finished = self.take_finished();
        let names = finished
            .iter()
            .filter_map(|one| self.sub_agent_notes.remove_entry(&one.native))
            .collect();
        News { finished, names }
    }

    pub(super) fn bring_news_back(&mut self, news: News) {
        self.sub_agent_notes.extend(news.names);
        self.restore_finished(news.finished);
    }

    pub(super) fn restore_finished(&mut self, finished: Vec<Finished>) {
        if !finished.is_empty() {
            // Not told after all, whatever finished meanwhile: for a sub-agent in both,
            // the newer result is the one that stands.
            let newer = std::mem::take(&mut self.unreported);
            let mut merged: Vec<Finished> = finished
                .into_iter()
                .filter(|old| newer.iter().all(|new| new.native != old.native))
                .collect();
            merged.extend(newer);
            self.unreported = merged;
            self.wake_after
                .get_or_insert_with(|| Instant::now() + WAKE_SETTLE);
        }
    }

    #[cfg(test)]
    pub(super) fn schedule_wake(&mut self, at: Instant) {
        self.wake_after = Some(at);
    }

    #[cfg(test)]
    pub(super) fn scheduled_wake(&self) -> Option<Instant> {
        self.wake_after
    }

    #[cfg(test)]
    pub(super) fn set_finished(&mut self, finished: Vec<Finished>) {
        self.unreported = finished;
    }

    #[cfg(test)]
    pub(super) fn finished(&self) -> &[Finished] {
        &self.unreported
    }
}

#[derive(Default)]
pub(super) struct RuntimeSubAgents {
    direct_input: HashSet<String>,
    // Starts reserved before dispatch can reach the harness even before a child turn is known.
    starts: HashMap<String, SubmissionId>,
}

impl RuntimeSubAgents {
    pub(super) fn direct_input(&self) -> HashSet<String> {
        self.direct_input.clone()
    }
}

impl Supervisor {
    pub(super) fn on_sub_agent_event(
        &mut self,
        event: EventKind,
        run: &str,
        mut observations: Vec<ChatObservation>,
    ) -> bool {
        match event {
            EventKind::SubAgentToolUpdated {
                sub_agent,
                item,
                title,
                status,
                output,
                detail,
            } => {
                // A sub-agent's Step belongs to the turn that is active, if one is, and
                // opens none.
                let turn_id = self.active.as_ref().map(|active| active.turn_id.clone());
                return self.on_tool(
                    run,
                    turn_id,
                    ChatOwner::SubAgent {
                        native_id: sub_agent.0,
                    },
                    item,
                    title,
                    status,
                    output,
                    detail,
                    observations,
                );
            }
            EventKind::SubAgentMessage {
                sub_agent,
                item,
                text,
            } => {
                if let Some(note) = self.sub_agents.sub_agent_notes.get_mut(&sub_agent.0) {
                    note.report = Some(text.clone());
                }
                // Said in the turn that is active, if one is; it opens none.
                let turn_id = self.active.as_ref().map(|active| active.turn_id.clone());
                observations.push(ChatObservation::AssistantText {
                    message_id: format!("{run}:{}:{}", sub_agent.0, item.0),
                    turn_id,
                    owner: ChatOwner::SubAgent {
                        native_id: sub_agent.0,
                    },
                    text,
                    complete: true,
                });
                self.record(observations);
            }
            EventKind::SubAgentReasoningUpdated {
                sub_agent,
                run: native_run,
                item,
                running,
                started_at,
                ended_at,
                text,
            } => {
                let record = ReasoningRecord {
                    running,
                    started_at,
                    ended_at,
                    text,
                    heading: None,
                };
                let state = if running {
                    ChatToolState::Running
                } else {
                    ChatToolState::Completed
                };
                let id = format!(
                    "{run}:reasoning:{}:{}:{}",
                    sub_agent.0,
                    native_run.as_deref().unwrap_or("-"),
                    item.0
                );
                self.sub_agent_record(sub_agent, id, REASONING_RECORD_NAME, &record, state);
            }
            EventKind::SubAgentFilesChanged {
                sub_agent,
                run: native_run,
                files,
            } => {
                let id = format!(
                    "{run}:files:{}:{}",
                    sub_agent.0,
                    native_run.as_deref().unwrap_or("-")
                );
                let record = FilesRecord::from(files.as_slice());
                self.sub_agent_record(
                    sub_agent,
                    id,
                    FILES_RECORD_NAME,
                    &record,
                    ChatToolState::Completed,
                );
            }
            EventKind::SubAgentDirectInput {
                sub_agent,
                available,
            } => {
                if let Some(runtime) = &mut self.runtime {
                    if available {
                        runtime.sub_agent_input.direct_input.insert(sub_agent.0);
                    } else {
                        runtime.sub_agent_input.direct_input.remove(&sub_agent.0);
                    }
                }
            }
            EventKind::SubAgentStartInvalidated {
                sub_agent,
                submission,
            } => self.clear_sub_agent_start(&sub_agent, &submission),
            EventKind::SubAgentInputAccepted {
                sub_agent,
                submission,
                run,
                launch_confirmed,
            } => {
                if launch_confirmed {
                    self.clear_sub_agent_start(&sub_agent, &submission);
                }
                let _ = self.stage_sub_agent_settlement(
                    &sub_agent,
                    &submission,
                    ChatSubAgentInputOutcome::Accepted {
                        native_run_id: run.0,
                    },
                    None,
                );
            }
            EventKind::SubAgentInputEnded {
                sub_agent,
                submission,
                run,
                outcome,
                detail,
            } => {
                self.clear_sub_agent_start(&sub_agent, &submission);
                let (state, stopped_by) = sub_agent_ending(outcome);
                let _ = self.stage_sub_agent_settlement(
                    &sub_agent,
                    &submission,
                    ChatSubAgentInputOutcome::AcceptedEnded {
                        native_run_id: run.0,
                        state,
                        stopped_by,
                        detail,
                    },
                    None,
                );
            }
            EventKind::SubAgentInputRejected {
                sub_agent,
                submission,
            } => {
                self.clear_sub_agent_start(&sub_agent, &submission);
                let _ = self.stage_sub_agent_settlement(
                    &sub_agent,
                    &submission,
                    ChatSubAgentInputOutcome::NotSent,
                    None,
                );
            }
            EventKind::SubAgentDirectInputRefreshNeeded(sub_agent) => {
                self.refresh_sub_agent_direct_input(sub_agent);
            }
            EventKind::SubAgentStarted(mut start) => {
                self.name_the_model(&mut start.native);
                if start.run.is_some() {
                    self.refresh_sub_agent_direct_input(start.sub_agent.clone());
                }
                self.sub_agents
                    .running
                    .insert(start.sub_agent.0.clone(), start.background);
                if let Some(run) = &start.run {
                    self.sub_agents
                        .sub_agent_runs
                        .insert(start.sub_agent.0.clone(), run.clone());
                }
                // Something runs again: the main agent is not about to resume alone, and a
                // sub-agent that runs again has nothing to be told yet.
                self.sub_agents.wake_until = None;
                self.sub_agents
                    .unreported
                    .retain(|finished| finished.native != start.sub_agent.0);
                if self.sub_agents.unreported.is_empty() {
                    self.sub_agents.wake_after = None;
                }
                let note = self
                    .sub_agents
                    .sub_agent_notes
                    .entry(start.sub_agent.0.clone())
                    .or_insert_with(|| SubAgentNote {
                        parent: None,
                        title: "Sub-agent".to_owned(),
                        report: None,
                        spawned_in: None,
                    });
                note.parent = start.parent.as_ref().map(|parent| parent.0.clone());
                let main_turn = if start.started_by_person {
                    None
                } else {
                    self.active.as_ref().map(|active| active.turn_id.clone())
                };
                note.spawned_in.clone_from(&main_turn);
                if let Some(title) = ticketd_core::sub_agent_title(&start.native) {
                    note.title = title;
                }
                observations.push(ChatObservation::SubAgentStarted {
                    native_id: start.sub_agent.0,
                    parent: start.parent.map(|parent| parent.0),
                    tool_id: start.tool.map(|item| format!("{run}:{}", item.0)),
                    turn_id: main_turn,
                    native_run_id: start.run,
                    background: start.background,
                    payload: start.native.to_string(),
                });
                self.record(observations);
            }
            EventKind::SubAgentUpdated {
                sub_agent,
                run: native_run_id,
                background,
                mut native,
            } => {
                if let Some(native) = &mut native {
                    self.name_the_model(native);
                }
                if let (Some(background), Some(running)) = (
                    background.filter(|_| !self.late_sub_agent_run(&sub_agent.0, &native_run_id)),
                    self.sub_agents.running.get_mut(&sub_agent.0),
                ) {
                    *running = background;
                }
                if let (Some(title), Some(note)) = (
                    native.as_ref().and_then(ticketd_core::sub_agent_title),
                    self.sub_agents.sub_agent_notes.get_mut(&sub_agent.0),
                ) {
                    note.title = title;
                }
                self.record(vec![ChatObservation::SubAgentUpdated {
                    native_id: sub_agent.0,
                    native_run_id,
                    background,
                    payload: native.map(|native| native.to_string()),
                }]);
            }
            EventKind::SubAgentEnded {
                sub_agent,
                run: native_run_id,
                outcome,
                detail,
            } => {
                let late = self.late_sub_agent_run(&sub_agent.0, &native_run_id);
                if !late {
                    self.sub_agent_ended(&sub_agent.0, &outcome);
                }
                let (state, stopped_by) = sub_agent_ending(outcome);
                // An earlier run's late end says nothing of what a resumed run asked.
                let mut observations = if late {
                    Vec::new()
                } else {
                    self.withdraw_asked_by(Some(&sub_agent.0))
                };
                observations.push(ChatObservation::SubAgentEnded {
                    native_id: sub_agent.0,
                    native_run_id,
                    state,
                    stopped_by,
                    stop_reason: None,
                    detail,
                });
                self.record(observations);
            }
            _ => unreachable!("a sub-agent event was expected"),
        }
        true
    }

    /// Whether a frame of a sub-agent names a run that sorts before the one it is in: the
    /// harness orders a task's run IDs by when they opened, and the Chat's history already
    /// drops such a frame.
    /// Adds the name the harness gives the model a sub-agent reported (`model_name`), from
    /// the models this session lists: once ticketd restarted nothing lists them, and the
    /// screens still name the model by it.
    pub(super) fn name_the_model(&self, native: &mut serde_json::Value) {
        let Some(model) = native.get("model").and_then(serde_json::Value::as_str) else {
            return;
        };
        let Some(model_setting) = self
            .runtime
            .as_ref()
            .and_then(|runtime| runtime.settings.reported())
            .and_then(|settings| settings.model.as_ref())
        else {
            return;
        };
        if let Some(name) = crate::model_display_name(model, &model_setting.options) {
            native["model_name"] = serde_json::Value::String(name);
        }
    }

    /// The name of the model that answers in the live session: the one that answered
    /// when not the chosen one, by the session's own list of names, else by its ID. The
    /// harness's default choice is named by the model it runs, which changes over time.
    pub(super) fn answering_model(&self) -> Option<String> {
        let model = self.runtime.as_ref()?.settings.reported()?.model.as_ref()?;
        let id = model.answered_by.as_deref().or(model.current.as_deref());
        let id = id.filter(|id| !id.is_empty())?;
        let id = model
            .options
            .iter()
            .find(|option| option.is_default && option.id == id)
            .and_then(|option| option.resolved.as_deref())
            .unwrap_or(id);
        Some(crate::model_display_name(id, &model.options).unwrap_or_else(|| id.to_owned()))
    }

    pub(super) fn late_sub_agent_run(&self, native: &str, run: &Option<String>) -> bool {
        matches!(
            (self.sub_agents.sub_agent_runs.get(native), run),
            (Some(current), Some(run)) if run < current
        )
    }

    /// A sub-agent run ended. When it was the last, and no turn runs, the main agent is
    /// expected to resume by itself, and the Chat stays working until it does.
    pub(super) fn sub_agent_ended(&mut self, native: &str, outcome: &SubAgentOutcome) {
        self.sub_agents.running.remove(native);
        if self.wakes_main_agent_for_sub_agents() {
            // This harness never resumes the main agent by itself, and it files a child's
            // completion under the turn that started it: only that turn sees the finish.
            // A direct sub-agent that finished in any other turn, or with none running, is
            // told to the main agent in one message once no turn runs, a moment from now
            // (the same message covers those that finish meanwhile). A nested one is its
            // parent's business.
            let note = self.sub_agents.sub_agent_notes.get(native);
            let direct = note.is_none_or(|note| note.parent.is_none());
            let seen_by_its_turn = self.active.as_ref().is_some_and(|active| {
                note.and_then(|note| note.spawned_in.as_deref()) == Some(active.turn_id.as_str())
            });
            if direct
                && self.unattended.is_none()
                && !seen_by_its_turn
                && matches!(
                    outcome,
                    SubAgentOutcome::Completed | SubAgentOutcome::Failed
                )
            {
                let finished = Finished {
                    native: native.to_owned(),
                    failed: *outcome == SubAgentOutcome::Failed,
                };
                self.sub_agents
                    .unreported
                    .retain(|one| one.native != native);
                self.sub_agents.unreported.push(finished);
                self.sub_agents
                    .wake_after
                    .get_or_insert_with(|| Instant::now() + WAKE_SETTLE);
            }
            return;
        }
        if self.active.is_none()
            && self.sub_agents.running.is_empty()
            && matches!(
                outcome,
                SubAgentOutcome::Completed | SubAgentOutcome::Failed
            )
        {
            self.sub_agents.wake_until = Some(Instant::now() + WAKE_GRACE);
        }
    }

    /// The harness never resumes the main agent when a sub-agent finishes (Codex), so
    /// ticketd does.
    pub(super) fn wakes_main_agent_for_sub_agents(&self) -> bool {
        self.adapter
            .as_ref()
            .is_some_and(|adapter| adapter.harness().sub_agents.wake)
    }

    /// What a sub-agent is called in what ticketd says to the main agent.
    pub(super) fn title_of(&self, native: &str) -> String {
        self.sub_agents
            .sub_agent_notes
            .get(native)
            .map_or("Sub-agent", |note| note.title.as_str())
            .to_owned()
    }

    /// Sends the main agent the one message that tells it which sub-agents finished, when
    /// there are some, a moment has passed and nothing else is going on. The person's
    /// own input is always sent first (it carries the same news), so this runs only when
    /// the pump found none.
    pub(super) fn wake_if_due(&mut self, chat: &Chat) {
        let due = self
            .sub_agents
            .wake_after
            .is_some_and(|at| at <= Instant::now());
        if !due
            || self.sub_agents.unreported.is_empty()
            // A command can arrive while the queue read is on the blocking pool.
            || !self.commands.ordinary.is_empty()
            || !self.commands.control.is_empty()
            || chat.queue_paused
            || self.held()
            // A Stop marked but not yet processed here.
            || self.stop_not_yet_processed()
            || self.unattended.is_some()
            || self.shutting_down
            || self.active.is_some()
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some()
            || self.sub_agents.wake_sent.is_some()
            || self.problem.is_some()
            || self.stop.is_some()
            || !self.direct.is_empty()
            || self.resend.is_some()
            || !self.wakes_main_agent_for_sub_agents()
        {
            return;
        }
        let Some(runtime) = &self.runtime else {
            return;
        };
        let (handle, generation) = (runtime.handle.clone(), runtime.generation);
        // Checked again at the write. It starts no Turn of the person's, so it keeps
        // the session's Stop marks as they are.
        let Some(admission) = crate::advice::ChatPromptAdmission::register(
            &self.lifecycle,
            &self.chat_id,
            None,
            false,
            None,
            None,
        ) else {
            return;
        };
        let finished = std::mem::take(&mut self.sub_agents.unreported);
        self.sub_agents.wake_after = None;
        self.sub_agents.wakes += 1;
        let attempt = format!("wake-{}", self.sub_agents.wakes);
        let text = self.wake_text(&finished);
        self.sub_agents.wake_sent = Some(
            finished
                .first()
                .map(|finished| NativeSubAgentId::new(&finished.native)),
        );
        self.dispatching = Some(Dispatch {
            attempt: attempt.clone(),
            generation,
            starts_turn: true,
            early_rejection: None,
            preamble: None,
            finished,
        });
        let submission = Submission {
            submission: SubmissionId(attempt),
            generation,
            kind: SubmissionKind::StartTurn,
            text,
            context: Vec::new(),
            attachments: Vec::new(),
        };
        let done = self.done.clone();
        tokio::spawn(async move {
            let attempt_id = submission.submission.0.clone();
            let outcome = timeout(
                HARNESS_CALL_TIMEOUT,
                handle.submit_with_admission(submission, Some(PromptAdmission::Chat(admission))),
            )
            .await
            .ok();
            let _ = done.send(Done::Dispatched {
                attempt_id,
                outcome,
            });
        });
    }

    /// What ticketd says to wake the main agent: which sub-agents finished, and to go on.
    pub(super) fn wake_text(&self, finished: &[Finished]) -> String {
        let name = |finished: &Finished| format!("\"{}\"", self.title_of(&finished.native));
        match finished {
            [one] if one.failed => format!("Sub-agent {} failed. Please continue.", name(one)),
            [one] => format!("Sub-agent {} finished. Please continue.", name(one)),
            many => {
                let named: Vec<String> = many
                    .iter()
                    .map(|finished| {
                        if finished.failed {
                            format!("{} (failed)", name(finished))
                        } else {
                            name(finished)
                        }
                    })
                    .collect();
                format!(
                    "Sub-agents finished: {}. Please continue.",
                    named.join(", ")
                )
            }
        }
    }

    /// What goes ahead of the person's message when sub-agents finished since their last:
    /// the news and what each said last, so the message does not need ticketd's own to
    /// follow it.
    pub(super) fn finished_note(&self, finished: &[Finished]) -> Option<String> {
        if finished.is_empty() {
            return None;
        }
        let mut lines = vec!["Sub-agents finished since your last message:".to_owned()];
        for finished in finished {
            let verb = if finished.failed {
                "failed"
            } else {
                "finished"
            };
            let mut line = format!("- \"{}\" {verb}.", self.title_of(&finished.native));
            let report = self
                .sub_agents
                .sub_agent_notes
                .get(&finished.native)
                .and_then(|note| note.report.as_deref())
                .map(str::trim)
                .filter(|report| !report.is_empty());
            if let Some(report) = report {
                let cut = report.chars().count() > FINISHED_REPORT_LIMIT;
                let said: String = report.chars().take(FINISHED_REPORT_LIMIT).collect();
                line.push_str(&format!(
                    " Its last message: {said}{}",
                    if cut { "…" } else { "" }
                ));
            }
            lines.push(line);
        }
        Some(lines.join("\n"))
    }

    /// The message that wakes the main agent was not delivered. It is not the person's
    /// message: the queue is left alone, nothing is retried, and the Chat says so.
    pub(super) fn wake_failed(&mut self, detail: &str) {
        self.sub_agents.wake_sent = None;
        self.notice(format!(
            "ticketd could not wake the main agent after a sub-agent finished: {detail}"
        ));
    }

    /// The wake message's own answers from the adapter. Its turn, when it starts, is the
    /// one turn that is labelled as ticketd's.
    pub(super) fn on_wake_dispatched(
        &mut self,
        attempt: String,
        current: bool,
        outcome: DispatchOutcome,
        finished: Vec<Finished>,
    ) {
        match outcome {
            DispatchOutcome::NotSent(Refusal::Held) => {
                // Not told after all: the news goes with what comes after the hold.
                self.sub_agents.wake_sent = None;
                self.sub_agents.restore_finished(finished);
            }
            DispatchOutcome::NotSent(refusal) => self.wake_failed(refusal.reason()),
            DispatchOutcome::Rejected { reason } => self.wake_failed(&reason),
            DispatchOutcome::Written => {
                if current && self.active.is_none() && self.sub_agents.wake_sent.is_some() {
                    self.unconfirmed_start = Some(attempt);
                    self.unconfirmed_deadline =
                        Some(Instant::now() + DELIVERY_CONFIRMATION_TIMEOUT);
                }
            }
            DispatchOutcome::Acknowledged { turn } => {
                if current {
                    let mut observations = Vec::new();
                    self.turn(&turn, &mut observations);
                    self.record_if_any(observations);
                }
            }
            // The loss itself is handled as one; nothing of the person's was in flight.
            DispatchOutcome::UnknownAfterLoss => self.sub_agents.wake_sent = None,
        }
    }

    /// Every sub-agent still running was stopped by the person. With `note`, the Chat says
    /// how many were stopped (when no turn is there to say it was stopped).
    pub(super) fn end_sub_agents_stopped(
        &mut self,
        observations: &mut Vec<ChatObservation>,
        note: Option<usize>,
    ) {
        self.end_sub_agents(observations, note, ChatSubAgentStopper::Person, None);
    }

    /// ticketd is stopping the harness for `why`: every sub-agent still running ends as
    /// stopped by ticketd, with the reason. Quitting is not that: it leaves the sub-agents
    /// as contact lost, which is all anyone knows when ticketd goes away. Nor is a storage
    /// failure, after which nothing more can be written.
    pub(super) fn end_sub_agents_by_ticketd(&mut self, why: StopReason) {
        if let Some(running) = self.sub_agents.stopping_for_person.take() {
            // The person stopped the Chat, and the harness is now confirmed gone.
            self.end_sub_agents_stopped(&mut Vec::new(), Some(running));
            return;
        }
        if matches!(why, StopReason::Quit | StopReason::StorageFailed) {
            return;
        }
        self.end_sub_agents(
            &mut Vec::new(),
            None,
            ChatSubAgentStopper::Ticketd,
            Some(why.marker().to_owned()),
        );
    }

    pub(super) fn end_sub_agents(
        &mut self,
        observations: &mut Vec<ChatObservation>,
        note: Option<usize>,
        stopped_by: ChatSubAgentStopper,
        stop_reason: Option<String>,
    ) {
        let mut running: Vec<String> = self.sub_agents.running.keys().cloned().collect();
        running.sort();
        self.sub_agents.running.clear();
        observations.extend(self.withdraw_asked_by(None));
        observations.extend(
            running
                .into_iter()
                .map(|native_id| ChatObservation::SubAgentEnded {
                    native_id,
                    native_run_id: None,
                    state: ChatSubAgentState::Stopped,
                    stopped_by: Some(stopped_by),
                    stop_reason: stop_reason.clone(),
                    detail: None,
                }),
        );
        if let Some(count) = note.filter(|count| *count > 0) {
            observations.push(ChatObservation::SubAgentsStopped {
                notice_id: Uuid::new_v4().to_string(),
                count: count as i64,
            });
        }
        let batch = std::mem::take(observations);
        self.record(batch);
    }

    pub(super) fn refresh_sub_agent_direct_input(&self, sub_agent: NativeSubAgentId) {
        if self.unattended.is_none()
            && self
                .adapter
                .as_ref()
                .is_some_and(|adapter| adapter.harness().sub_agents.direct_message)
            && let Some(runtime) = &self.runtime
        {
            let handle = runtime.handle.clone();
            tokio::spawn(async move {
                let _ = timeout(
                    HARNESS_CALL_TIMEOUT,
                    handle.refresh_sub_agent_direct_input(sub_agent),
                )
                .await;
            });
        }
    }

    fn sub_agent_input_target(
        &self,
        native_id: &str,
    ) -> Result<(&Runtime, SubmissionKind), HostError> {
        let unsupported = HostError::SubAgentInputRefused(Refusal::Unsupported);
        if self.unattended.is_some()
            || self.closing
            || self.stop.is_some()
            || !self
                .adapter
                .as_ref()
                .is_some_and(|adapter| adapter.harness().sub_agents.direct_message)
        {
            return Err(unsupported);
        }
        let Some(runtime) = self
            .runtime
            .as_ref()
            .filter(|runtime| runtime.sub_agent_input.direct_input.contains(native_id))
        else {
            return Err(unsupported);
        };
        let kind = if self.sub_agents.running.contains_key(native_id) {
            let run = self
                .sub_agents
                .sub_agent_runs
                .get(native_id)
                .ok_or(HostError::SubAgentInputRefused(Refusal::StartUnconfirmed))?;
            SubmissionKind::Steer {
                expected_turn: NativeTurnId::new(run),
            }
        } else if runtime.sub_agent_input.starts.contains_key(native_id) {
            return Err(HostError::SubAgentInputRefused(Refusal::StartUnconfirmed));
        } else {
            SubmissionKind::StartTurn
        };
        Ok((runtime, kind))
    }

    /// Saves the input before handing it to the Harness. Events are drained while
    /// storage is pending, so the saved request needs its route checked again.
    pub(super) async fn prepare_sub_agent_input(
        &mut self,
        native_id: String,
        text: String,
    ) -> Result<PreparedSubAgentInput, HostError> {
        let shared_failure = {
            let report = self.journal.confirmation();
            report
                .failure
                .clone()
                .or_else(|| report.admission_failure.clone())
        };
        if let Some(detail) = shared_failure {
            return Err(HostError::StorageFailed(detail));
        }
        let epoch = self.lifecycle.advice_stops().epoch(&self.chat_id);
        self.recover_storage().await?;
        let (runtime, kind) = self.sub_agent_input_target(&native_id)?;
        let handle = runtime.handle.clone();
        let admission = match &self.chat_admission {
            Some(active) => Some(active.clone()),
            None => crate::advice::ChatPromptAdmission::register(
                &self.lifecycle,
                &self.chat_id,
                None,
                matches!(kind, SubmissionKind::StartTurn),
                runtime.session.as_ref().map(|session| session.secret),
                Some(epoch),
            ),
        }
        .ok_or(HostError::SubAgentInputRefused(Refusal::UnknownRequest))?;
        admission
            .before_prepare()
            .map_err(HostError::SubAgentInputRefused)?;
        let intent = match &kind {
            SubmissionKind::StartTurn => ChatSubmissionIntent::NewTurn,
            SubmissionKind::Steer { .. } => ChatSubmissionIntent::Steer,
        };
        let request = SendSubAgentRequest {
            generation: runtime.generation,
            sub_agent: NativeSubAgentId(native_id),
            submission: SubmissionId(Uuid::new_v4().to_string()),
            kind,
            text,
        };
        let chat = self.chat_id.clone();
        let stop_revision = self.stop_revision;
        let request = self
            .write_user_input(move |core| {
                core.begin_chat_sub_agent_input(
                    &chat,
                    &request.sub_agent.0,
                    &request.submission.0,
                    &request.text,
                    intent,
                )?;
                Ok(request)
            })
            .await?;
        let storage_failure = self.journal.failure().cloned().or_else(|| {
            let report = self.journal.confirmation();
            report
                .failure
                .clone()
                .or_else(|| report.admission_failure.clone())
        });
        let refusal = if let Some(error) = storage_failure {
            Some(HostError::StorageFailed(error))
        } else if self.stop_revision != stop_revision
            || !self
                .lifecycle
                .serves_workspace_generation(self.workspace_generation)
        {
            Some(HostError::SubAgentInputRefused(Refusal::RuntimeClosed))
        } else {
            match self.sub_agent_input_target(&request.sub_agent.0) {
                Ok((runtime, _)) if runtime.generation != request.generation => {
                    Some(HostError::SubAgentInputRefused(Refusal::StaleGeneration {
                        current: runtime.generation,
                    }))
                }
                Ok((_, kind)) if kind != request.kind => {
                    let active = match kind {
                        SubmissionKind::StartTurn => None,
                        SubmissionKind::Steer { expected_turn } => Some(expected_turn),
                    };
                    Some(HostError::SubAgentInputRefused(Refusal::TurnMismatch {
                        active,
                    }))
                }
                Ok(_) => None,
                Err(error) => Some(error),
            }
        };
        if let Some(error) = refusal {
            return Ok(PreparedSubAgentInput::Stale { request, error });
        }
        if matches!(request.kind, SubmissionKind::StartTurn)
            && let Some(runtime) = &mut self.runtime
        {
            runtime
                .sub_agent_input
                .starts
                .insert(request.sub_agent.0.clone(), request.submission.clone());
        }
        Ok(PreparedSubAgentInput::Ready {
            handle,
            request,
            admission: PromptAdmission::Chat(admission),
        })
    }

    pub(super) fn has_pending_sub_agent_start(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|runtime| !runtime.sub_agent_input.starts.is_empty())
    }

    pub(super) fn clear_sub_agent_start(
        &mut self,
        sub_agent: &NativeSubAgentId,
        submission: &SubmissionId,
    ) {
        if let Some(runtime) = &mut self.runtime
            && runtime.sub_agent_input.starts.get(&sub_agent.0) == Some(submission)
        {
            runtime.sub_agent_input.starts.remove(&sub_agent.0);
        }
    }

    pub(super) fn stage_sub_agent_settlement(
        &mut self,
        sub_agent: &NativeSubAgentId,
        submission: &SubmissionId,
        outcome: ChatSubAgentInputOutcome,
        reply_id: Option<String>,
    ) -> Result<(), HostError> {
        self.stage_observations(vec![ChatObservation::SubAgentInputSettled {
            native_id: sub_agent.0.clone(),
            attempt_id: submission.0.clone(),
            outcome,
            reply_id,
        }])
        .map_err(HostError::StorageFailed)
    }

    pub(super) fn reply_after_sub_agent_settlement(
        &mut self,
        sub_agent: &NativeSubAgentId,
        submission: &SubmissionId,
        evidence: ChatSubAgentInputOutcome,
        if_not_accepted: HostError,
        reply: Reply<()>,
    ) {
        let reply_id = Uuid::new_v4().to_string();
        let committed = self
            .persistence
            .sub_agent_reply(self.number, reply_id.clone());
        if let Err(error) =
            self.stage_sub_agent_settlement(sub_agent, submission, evidence, Some(reply_id.clone()))
        {
            self.persistence.discard_sub_agent_reply(&reply_id);
            let _ = reply.send(Err(error));
            return;
        }
        tokio::spawn(async move {
            let result = committed
                .await
                .unwrap_or(Err(HostError::Quitting))
                .and_then(|accepted| {
                    if accepted {
                        Ok(())
                    } else {
                        Err(if_not_accepted)
                    }
                });
            let _ = reply.send(result);
        });
    }

    /// The person stops one sub-agent. Only a background one that runs now can be stopped
    /// alone: a foreground one ends with its turn. The harness is asked, and its report of
    /// the sub-agent's end (the person's, as ticketd asked) is what changes the record, so
    /// the record never says stopped while the harness still runs it.
    pub(super) async fn stop_sub_agent(&mut self, native_id: &str) -> Result<(), HostError> {
        if self.sub_agents.running.get(native_id) != Some(&true) {
            return Err(HostError::SubAgentGone);
        }
        let Some(runtime) = &self.runtime else {
            return Err(HostError::SubAgentGone);
        };
        let (handle, generation) = (runtime.handle.clone(), runtime.generation);
        let request = StopSubAgentRequest {
            generation,
            sub_agent: NativeSubAgentId::new(native_id),
        };
        match self
            .drive_individual_stop(timeout(
                HARNESS_CALL_TIMEOUT,
                handle.stop_sub_agent(request),
            ))
            .await
            .and_then(Result::ok)
            .unwrap_or(StopSubAgentOutcome::Unconfirmed)
        {
            StopSubAgentOutcome::Asked => {
                // What it started stops with it.
                let tasks = self.stop_tasks_of_sub_agent(native_id);
                let done = self.done.clone();
                tokio::spawn(async move {
                    background_tasks::ask_task_stops(&handle, generation, &done, tasks).await;
                });
                Ok(())
            }
            StopSubAgentOutcome::NotRunning => Err(HostError::SubAgentGone),
            StopSubAgentOutcome::Unsupported => Err(HostError::SubAgentNotStopped(
                "this harness cannot stop one sub-agent alone".to_owned(),
            )),
            StopSubAgentOutcome::Refused { reason } => Err(HostError::SubAgentNotStopped(reason)),
            StopSubAgentOutcome::Unconfirmed => Err(HostError::SubAgentNotStopped(
                "it did not answer in time".to_owned(),
            )),
        }
    }

    /// Close the harness when only sub-agents are running or a direct start has no
    /// confirmed turn to interrupt yet.
    pub(super) async fn stop_sub_agents_or_pending_start(&mut self) -> Result<(), HostError> {
        let main_at_rest = self.active.is_none()
            && self.unconfirmed_start.is_none()
            && self.dispatching.is_none()
            && self.opening.is_none();
        let pending_child = self.has_pending_sub_agent_start();
        if !main_at_rest && !pending_child {
            return Ok(());
        }
        self.sub_agents.wake_until = None;
        self.sub_agents.unreported.clear();
        self.sub_agents.wake_after = None;
        if self.lifecycle.has_retired_permission_runtime(&self.chat_id) {
            return self.confirm_permission_restart_cleanup().await;
        }
        if self.sub_agents.running.is_empty() && !pending_child {
            if self.background_tasks.is_empty() {
                return Ok(());
            }
            // Only tasks run. Each is asked to stop when the harness can, and the harness
            // runs on; one it cannot stop alone ends with the harness, closed below.
            if self.tasks_all_stoppable() {
                let tasks = self.stop_requests_for(None, background_tasks::TaskStop::Person);
                if let Some(error) = self.send_task_stops(tasks).await {
                    return Err(error);
                }
                return Ok(());
            }
        }
        let running = if main_at_rest {
            self.sub_agents.running.len()
        } else {
            0
        };
        if self.runtime.is_none() {
            self.end_sub_agents_stopped(&mut Vec::new(), Some(running));
            return Ok(());
        }
        // Confirm process exit even when there is no native turn to interrupt.
        // The next message opens the session again.
        match self.close_for_person(running).await {
            Some(reason) => {
                self.notice(format!("Stopping the harness was not confirmed: {reason}"));
                Err(HostError::SubAgentNotStopped(reason))
            }
            None => Ok(()),
        }
    }

    /// Closes the harness because the person asked: what still runs is recorded as
    /// stopped by them once the exit is confirmed. `running` is how many sub-agents the
    /// Chat says were stopped, when no turn says it was.
    pub(super) async fn close_for_person(&mut self, running: usize) -> Option<String> {
        self.sub_agents.stopping_for_person = Some(running);
        let unconfirmed = self.stop_runtime(StopReason::Quit).await;
        self.sub_agents.stopping_for_person = None;
        unconfirmed
    }

    /// Records a sub-agent's reasoning or files as the tool record that keeps it, owned by
    /// it. Like its Steps, it belongs to the turn that is active, if one is, and opens none.
    pub(super) fn sub_agent_record<T: serde::Serialize>(
        &mut self,
        sub_agent: NativeSubAgentId,
        tool_id: String,
        name: &str,
        record: &T,
        state: ChatToolState,
    ) {
        let Ok(input) = serde_json::to_string(record) else {
            return;
        };
        self.record(vec![ChatObservation::Tool {
            tool_id,
            turn_id: self.active.as_ref().map(|active| active.turn_id.clone()),
            owner: ChatOwner::SubAgent {
                native_id: sub_agent.0,
            },
            name: name.to_owned(),
            input,
            state,
            output: None,
        }]);
    }

    /// Results are waiting to be told to the main agent and nothing blocks the wake. A
    /// paused queue does: they stay kept for the next input that can go, and are not work.
    pub(super) fn wake_waiting(&self) -> bool {
        self.sub_agents.finished_waiting() && !self.queue_paused
    }
}

/// What the harness and the person will both see on the next accepted message.
pub(super) fn lost_work_note(
    core: &Workspace,
    chat: &str,
    resume: bool,
) -> Result<Option<ChatMessageNote>, Error> {
    let lost = core.chat_restart_notice(chat).and_then(|lost| {
        let tasks = core.chat_background_restart_notice(chat)?;
        Ok((lost, tasks))
    });
    let (lost, lost_tasks) = match lost {
        Ok(lost) => lost,
        Err(error) if error.kind() == FailureKind::WorkspaceLocked => return Err(error),
        // History cannot say which work was lost: send without a note.
        Err(_) => return Ok(None),
    };
    if lost.is_empty() && lost_tasks.is_empty() {
        return Ok(None);
    }
    let titles: Vec<String> = lost.iter().map(ChatSubAgent::title).collect();
    let task_labels: Vec<String> = lost_tasks
        .iter()
        .map(background_tasks::task_label)
        .collect();
    // Sub-agents first; a note about both says both, one line each.
    let mut lines = Vec::new();
    if !lost.is_empty() {
        lines.push(lost_sub_agents_text(&titles, resume));
    }
    if !lost_tasks.is_empty() {
        lines.push(background_tasks::lost_background_tasks_text(&task_labels));
    }
    Ok(Some(ChatMessageNote {
        kind: if lost.is_empty() {
            ChatMessageNoteKind::LostBackgroundTasks
        } else {
            ChatMessageNoteKind::LostSubAgents
        },
        sub_agents: lost.into_iter().map(|record| record.native_id).collect(),
        background_tasks: lost_tasks.into_iter().map(|task| task.native_id).collect(),
        text: lines.join("\n"),
    }))
}
