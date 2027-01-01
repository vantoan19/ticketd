//! Running one turn of a Chat with nobody there: what an Automation run's agent step
//! needs from the host. The harness is opened with the agent's settings and never
//! asks; this module sends the first message, waits for the turn to end or the time
//! limit to pass, says how it ended, and stops the harness process.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ticketd_core::{ChatItem, ChatMessage, ChatObservation, Error, Workspace};
use tokio::sync::{Mutex, oneshot, watch};
use tokio::time::{Instant, sleep, timeout_at};

use crate::host::{Activity, ChatHost, ChatLive, ChatProblem, HostError};
use crate::supervisor::{Command, CommandSender};
use crate::{ProblemKind, StopReason, TurnEnding, Unattended};

type ShutdownSave = Option<Result<u64, String>>;
pub(crate) type ShutdownSaveSender = watch::Sender<ShutdownSave>;

/// The registration shared by the Automation waiter and its supervisor.
pub(crate) struct UnattendedChat {
    pub(crate) settings: Unattended,
    pub(crate) workspace_generation: u64,
    pub(crate) first_message: OnceLock<String>,
    pub(crate) prompt_fence: Arc<Mutex<()>>,
    pub(crate) turned_off: watch::Sender<bool>,
    pub(crate) turn_id: OnceLock<String>,
    pub(crate) start_position: OnceLock<u64>,
    pub(crate) ending: OnceLock<ObservedEnd>,
    connector_denial: watch::Sender<Option<String>>,
    connector_work: watch::Sender<ConnectorWork>,
    shutdown_save: OnceLock<watch::Receiver<ShutdownSave>>,
}

#[derive(Default)]
struct ConnectorWork {
    active: usize,
    closing: bool,
    last_finished: Option<Instant>,
}

/// Keeps an Automation step open until this command and its detached work settle.
#[must_use]
pub struct UnattendedConnector(watch::Sender<ConnectorWork>);

impl Drop for UnattendedConnector {
    fn drop(&mut self) {
        self.0.send_modify(|work| {
            work.active -= 1;
            work.last_finished = Some(Instant::now());
        });
    }
}

/// The first terminal observation of this registration's Turn, fenced by its
/// supervisor and runtime generation. The journal confirms its exact batch.
pub(crate) struct ObservedEnd {
    pub(crate) turn_id: String,
    pub(crate) at: Instant,
    pub(crate) ending: TurnEnding,
    pub(crate) position: OnceLock<u64>,
}

impl UnattendedChat {
    pub(crate) fn new(
        settings: Unattended,
        prompt_fence: Arc<Mutex<()>>,
        workspace_generation: u64,
    ) -> Arc<Self> {
        Arc::new(Self {
            settings,
            workspace_generation,
            first_message: OnceLock::new(),
            prompt_fence,
            turned_off: watch::channel(false).0,
            turn_id: OnceLock::new(),
            start_position: OnceLock::new(),
            ending: OnceLock::new(),
            connector_denial: watch::channel(None).0,
            connector_work: watch::channel(ConnectorWork::default()).0,
            shutdown_save: OnceLock::new(),
        })
    }

    fn close_connector_admission(&self) {
        self.connector_work.send_if_modified(|work| {
            let changed = !work.closing;
            work.closing = true;
            changed
        });
    }

    pub(crate) fn begin_shutdown_save(&self) -> ShutdownSaveSender {
        let (finish, saved) = watch::channel(None);
        let _ = self.shutdown_save.set(saved);
        finish
    }

    pub(crate) async fn shutdown_position(&self) -> Result<Option<u64>, HostError> {
        let Some(mut saved) = self.shutdown_save.get().cloned() else {
            return Ok(None);
        };
        let position = saved
            .wait_for(Option::is_some)
            .await
            .map_err(|_| HostError::StorageFailed("Chat journal admission did not finish.".into()))?
            .clone();
        position.transpose().map_err(HostError::StorageFailed)
    }
}

/// How an unattended turn ended. Only `Finished` is the agent ending its turn itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    Finished,
    TurnLimitReached,
    /// The turn was still going when its time was up, and was stopped.
    TimeLimitReached,
    /// The agent tried something outside its allowed tools, or asked for an approval
    /// nobody is there to give.
    ToolDenied {
        detail: String,
    },
    /// ticketd refused a connector call. The detail follows the agent's name:
    /// "tried to create an issue in Linear. This agent can only read Linear, …".
    ConnectorRefused {
        detail: String,
    },
    /// The harness could not start the agent's commands, so none ran. A command
    /// that ran and failed is not this: the agent saw its result.
    CommandsUnavailable {
        detail: String,
    },
    /// The harness process went away mid-turn.
    Crashed {
        detail: String,
    },
    /// Anything else that kept the turn from finishing: the harness did not start, is
    /// signed out or out of quota, or reported an error.
    Failed {
        detail: String,
    },
    /// The person replied in or stopped the Chat (or another Chat of the same run):
    /// the run is theirs, and so is this Chat from here on.
    TakenOver,
    /// ticketd closed the Chat's harness. The reason is `None` when the supervisor went
    /// away while the host was still serving, and none is known.
    Stopped(Option<StopReason>),
}

impl ChatHost {
    pub fn track_unattended_connector(
        &self,
        admission: &crate::CallerAdmission,
    ) -> Result<Option<UnattendedConnector>, crate::CallerError> {
        use crate::CallerError::Inactive;

        let identity = admission.identity();
        let Some(run) = identity.run_id.as_deref() else {
            return Ok(None);
        };
        let current = self.settings(&identity.chat_id).ok_or(Inactive)?;
        if current.settings.run_id != run
            || current.settings.agent.is_none()
            || current.settings.agent != identity.agent_id
        {
            return Err(Inactive);
        }
        let tracked = admission.with_admission(|| {
            current.connector_work.send_if_modified(|work| {
                if work.closing {
                    return false;
                }
                work.active += 1;
                true
            })
        })?;
        if !tracked {
            return Err(Inactive);
        }
        Ok(Some(UnattendedConnector(current.connector_work.clone())))
    }

    /// A connector refusal ends the step even when a Harness treats a failed
    /// ticketd command as an ordinary command result.
    pub fn refuse_unattended_connector(&self, admission: &crate::CallerAdmission, detail: String) {
        let identity = admission.identity();
        let (Some(run), Some(agent), Some(current)) = (
            identity.run_id.as_deref(),
            identity.agent_id.as_deref(),
            self.settings(&identity.chat_id),
        ) else {
            return;
        };
        if current.settings.run_id == run && current.settings.agent.as_deref() == Some(agent) {
            let _ = admission.with_original_stops(|| {
                current.connector_denial.send_if_modified(|denial| {
                    if denial.is_some() {
                        return false;
                    }
                    *denial = Some(detail);
                    true
                });
            });
        }
    }

    /// Sends `text` as the first message of a Chat nobody watches and returns how its
    /// turn ended. The harness runs with `unattended`'s settings; a turn still active
    /// after `time_limit` is stopped. The unattended harness process is closed before
    /// this returns, whatever happened. When the person took the Chat over meanwhile,
    /// `take_over` closed it and this returns `TakenOver` without touching the
    /// session that is now theirs: neither the turn's end nor the time limit ends it.
    /// When the run was taken over or stopped before the agent could start, even
    /// just after its Chat was created, no agent starts and this returns `TakenOver`.
    pub async fn run_unattended(
        &self,
        chat_id: &str,
        text: &str,
        unattended: Unattended,
        time_limit: Duration,
    ) -> Result<TurnEnd, HostError> {
        self.run_unattended_turn(chat_id, (None, text), unattended, time_limit, None)
            .await
    }

    /// Deliver the run's numbered Prompt and wait for its turn to end. The start
    /// signal carries the stored Turn ID once the harness has begun its turn and
    /// that observation is durable. A replay of a finished Prompt returns its
    /// recorded ending without starting another turn.
    pub async fn run_unattended_prompt(
        &self,
        chat_id: &str,
        number: u32,
        text: &str,
        unattended: Unattended,
        time_limit: Duration,
        began: Option<oneshot::Sender<String>>,
    ) -> Result<TurnEnd, HostError> {
        self.run_unattended_turn(chat_id, (Some(number), text), unattended, time_limit, began)
            .await
    }

    async fn run_unattended_turn(
        &self,
        chat_id: &str,
        prompt: (Option<u32>, &str),
        unattended: Unattended,
        time_limit: Duration,
        began: Option<oneshot::Sender<String>>,
    ) -> Result<TurnEnd, HostError> {
        self.route_io(|host| host.refresh_journal_workspace())
            .await?;
        let generation = self.workspace_generation();
        let prompt_fence = self.prompt_fence(&unattended.run_id, generation);
        let unattended = UnattendedChat::new(unattended, prompt_fence, generation);
        let registration = unattended.clone();
        let registering = chat_id.to_owned();
        if !self
            .route_io(move |host| host.register_unattended(&registering, registration))
            .await?
        {
            return Ok(TurnEnd::TakenOver);
        }
        let ended = self
            .first_turn(chat_id, &unattended, prompt, time_limit, began)
            .await;
        self.stop_listening(chat_id);
        self.wait_for_takeover(chat_id, generation).await;
        let why = match ended {
            Ok(TurnEnd::TimeLimitReached) => StopReason::TimeLimit,
            _ => StopReason::RunEnded,
        };
        if !self
            .end_owned_unattended(chat_id, &unattended, why)
            .await
            .started
        {
            return Ok(TurnEnd::TakenOver);
        }
        if matches!(ended, Ok(ref end) if !matches!(end, TurnEnd::TakenOver | TurnEnd::Stopped(_)))
            && let Some(position) = unattended.shutdown_position().await?
        {
            self.wait_for_unattended_save(position, generation).await?;
        }
        self.wait_for_takeover(chat_id, generation).await;
        ended
    }

    async fn first_turn(
        &self,
        chat_id: &str,
        unattended: &Arc<UnattendedChat>,
        (number, text): (Option<u32>, &str),
        time_limit: Duration,
        mut began: Option<oneshot::Sender<String>>,
    ) -> Result<TurnEnd, HostError> {
        // Subscribed before the send, so no step of the turn is missed.
        let mut changed = self.listen(chat_id);
        let mut turned_off = unattended.turned_off.subscribe();
        let mut connector_denial = unattended.connector_denial.subscribe();
        let mut connector_work = unattended.connector_work.subscribe();
        let routing = chat_id.to_owned();
        let owner = unattended.clone();
        let Some(agent) = self
            .route_io(move |host| host.unattended_sender(&routing, &owner))
            .await?
        else {
            return Ok(TurnEnd::TakenOver);
        };
        let (reply, sent) = oneshot::channel();
        let first = Command::SendUnattended {
            owner: unattended.clone(),
            number,
            text: text.to_owned(),
            reply,
        };
        let not_sent = || {
            if *turned_off.borrow() {
                HostError::TurnedOff
            } else {
                HostError::Quitting
            }
        };
        agent.send(first).await.map_err(|_| not_sent())?;
        let saved_at = match sent.await.map_err(|_| not_sent())?? {
            SavedPrompt::Queued(at) => at,
            SavedPrompt::PreviouslySent(end) => return Ok(end),
        };
        let deadline = saved_at + time_limit;
        let mut confirmations = self.save_confirmations();
        let waiting = async {
            loop {
                if *turned_off.borrow() {
                    return Ok(TurnEnd::Stopped(Some(StopReason::TurnedOff)));
                }
                if !self.owns_unattended(chat_id, unattended) {
                    return Ok(TurnEnd::TakenOver);
                }
                let committed = confirmations.borrow_and_update().committed;
                if began.is_some()
                    && let Some(turn_id) = unattended.turn_id.get()
                    && unattended
                        .start_position
                        .get()
                        .is_some_and(|position| committed >= *position)
                    && let Some(signal) = began.take()
                {
                    let _ = signal.send(turn_id.clone());
                }
                if let Some(detail) = connector_denial.borrow().clone() {
                    return Ok(TurnEnd::ConnectorRefused { detail });
                }
                let observed = unattended.ending.get();
                let mut settling_connectors = false;
                if let Some(observed) = observed {
                    if observed.at > deadline {
                        return Ok(TurnEnd::TimeLimitReached);
                    }
                    if observed
                        .position
                        .get()
                        .is_some_and(|position| committed >= *position)
                    {
                        let end = recorded_end(observed.ending.clone());
                        if end != TurnEnd::Finished {
                            return Ok(end);
                        }
                        // Checking outstanding work and closing admission share
                        // one lock, so a new command cannot race a successful step.
                        unattended.close_connector_admission();
                        let work = connector_work.borrow_and_update();
                        if work.active == 0 {
                            if let Some(detail) = connector_denial.borrow().clone() {
                                return Ok(TurnEnd::ConnectorRefused { detail });
                            }
                            return Ok(if work.last_finished.is_some_and(|at| at > deadline) {
                                TurnEnd::TimeLimitReached
                            } else {
                                end
                            });
                        }
                        if Instant::now() >= deadline {
                            return Ok(TurnEnd::TimeLimitReached);
                        }
                        settling_connectors = true;
                    }
                }
                if agent.is_closed() && !settling_connectors {
                    let reason = self.serving().err();
                    return Ok(TurnEnd::Stopped(reason.as_ref().and_then(StopReason::of)));
                }
                if let Some(live) = self.live().get(chat_id)
                    && (observed.is_none()
                        || matches!(live.problem, Some(ChatProblem::StorageFailed { .. })))
                    && let Some(end) = live_end(live)?
                {
                    return Ok(end);
                }
                tokio::select! {
                    () = agent.closed(), if !settling_connectors => {}
                    result = connector_work.changed() => result.map_err(|_| HostError::Quitting)?,
                    result = connector_denial.changed() => result.map_err(|_| HostError::Quitting)?,
                    result = turned_off.changed() => result.map_err(|_| HostError::Quitting)?,
                    result = changed.changed() => result.map_err(|_| HostError::Quitting)?,
                    result = confirmations.changed(), if began.is_some() => result.map_err(|_| HostError::Quitting)?,
                }
            }
        };
        let mut waiting = std::pin::pin!(waiting);
        match timeout_at(deadline, waiting.as_mut()).await {
            Ok(ended) => ended,
            Err(_) => {
                unattended.close_connector_admission();
                if unattended
                    .ending
                    .get()
                    .is_some_and(|end| end.at <= deadline)
                    && unattended.connector_work.borrow().active == 0
                {
                    // A Turn observed in time can still need its journal save.
                    waiting.await
                } else {
                    Ok(TurnEnd::TimeLimitReached)
                }
            }
        }
    }

    pub(crate) async fn wait_for_unattended_save(
        &self,
        position: u64,
        generation: u64,
    ) -> Result<(), HostError> {
        let mut confirmations = self.save_confirmations();
        loop {
            self.check_route_workspace(generation)?;
            {
                let report = confirmations.borrow_and_update();
                if report.committed >= position {
                    return Ok(());
                }
                if let Some(detail) = &report.failure {
                    return Err(HostError::StorageFailed(detail.clone()));
                }
            }
            tokio::select! {
                changed = confirmations.changed() => changed.map_err(|_| HostError::Quitting)?,
                // Shutdown and restore also need to release a takeover gate when
                // a competing writer is still keeping Chat history from saving.
                () = sleep(Duration::from_secs(1)) => {}
            }
        }
    }

    /// Shuts down the Chat's unattended harness with bounded cleanup.
    /// A reply carries the reason the harness exit could not be confirmed, if any.
    pub(crate) async fn close_unattended(
        commands: &CommandSender,
        why: StopReason,
    ) -> Option<Option<String>> {
        let (reply, done) = oneshot::channel();
        commands.send(Command::Shutdown(why, reply)).await.ok()?;
        done.await.ok()
    }
}

pub(crate) enum SavedPrompt {
    Queued(Instant),
    PreviouslySent(TurnEnd),
}

pub(crate) fn replay_prompt_end(
    workspace: &Workspace,
    chat_id: &str,
    prompt: &ChatMessage,
) -> Result<Option<TurnEnd>, Error> {
    let Some(attempt) = prompt.attempts.last() else {
        return Ok(None);
    };
    if let Some(turn_id) = attempt.turn_id.as_deref()
        && let Some(ChatItem::Turn(turn)) = workspace.chat_history_item(chat_id, turn_id)?
        && let Some(ending) = TurnEnding::of(&turn)
    {
        return Ok(Some(recorded_end(ending)));
    }
    Ok(Some(TurnEnd::Failed {
        detail: "This Prompt was already submitted, and its turn's ending is unknown.".to_owned(),
    }))
}

/// Keep the Automation's first Prompt in history without offering to send it as
/// the person's input. The exact ID also protects input saved during a takeover.
pub(crate) fn set_aside_first_message(
    workspace: &mut Workspace,
    chat_id: &str,
    message_id: &str,
    why: StopReason,
) -> Result<(), Error> {
    // An already delivered Prompt needs no write. In particular, do not wait
    // for a competing writer merely to find that there is nothing to set aside.
    let Some(ChatItem::Message(message)) = workspace.chat_history_item(chat_id, message_id)? else {
        return Ok(());
    };
    if message.queued && !message.editing {
        workspace.set_aside_queued_chat_input(chat_id, message_id)?;
    } else if message.awaits_decision() {
        workspace.discard_uncertain_chat_submission(chat_id, message_id)?;
    } else {
        return Ok(());
    }
    let notice = ChatObservation::Notice {
        notice_id: uuid::Uuid::new_v4().to_string(),
        text: format!("{}.", why.words()),
        from_harness: false,
    };
    let _ = workspace.record_chat_observations(chat_id, vec![notice]);
    Ok(())
}

/// What the supervisor's live state says ended the turn, if it does. Chat storage
/// failing is not the turn ending: what happened to the agent is unknown and nothing
/// more can be recorded. It is the error the runner treats as storage failing, as when
/// the Workspace cannot be read, and never a failure of the step.
fn live_end(live: &ChatLive) -> Result<Option<TurnEnd>, HostError> {
    match &live.problem {
        Some(ChatProblem::RuntimeLost { detail }) => {
            return Ok(Some(TurnEnd::Crashed {
                detail: detail.clone(),
            }));
        }
        Some(ChatProblem::OpenFailed { problem, .. }) => {
            return Ok(Some(TurnEnd::Failed {
                detail: problem.message.clone(),
            }));
        }
        Some(ChatProblem::StorageFailed { detail }) => {
            return Err(HostError::StorageFailed(detail.clone()));
        }
        Some(
            ChatProblem::DispatchRefused { detail }
            | ChatProblem::CleanupUnconfirmed { reason: detail },
        ) => {
            return Ok(Some(TurnEnd::Failed {
                detail: detail.clone(),
            }));
        }
        None => {}
    }
    // An unattended harness is told never to ask. One that asks anyway would wait
    // for ever, so the question itself ends the turn.
    Ok(
        (live.activity == Activity::WaitingForYou).then(|| TurnEnd::ToolDenied {
            detail: "The agent asked for an approval, and nobody is there to give one.".to_owned(),
        }),
    )
}

/// What a recorded turn says about how it ended, if it has.
fn recorded_end(ending: TurnEnding) -> TurnEnd {
    match ending {
        TurnEnding::Completed => TurnEnd::Finished,
        TurnEnding::Failed { kind, message, .. } => {
            let detail = message.unwrap_or_default();
            match kind {
                ProblemKind::TurnLimitReached => TurnEnd::TurnLimitReached,
                ProblemKind::ToolDenied => TurnEnd::ToolDenied { detail },
                ProblemKind::PermissionUnavailable => TurnEnd::CommandsUnavailable { detail },
                ProblemKind::NotInstalled
                | ProblemKind::IncompatibleVersion
                | ProblemKind::LoginRequired
                | ProblemKind::QuotaExhausted
                | ProblemKind::NativeHistoryUnavailable
                | ProblemKind::SessionInUse
                | ProblemKind::Other => TurnEnd::Failed { detail },
            }
        }
        // Nothing here stops an unattended turn except the time limit, which does
        // not come through this path; a turn the person stopped did not finish.
        TurnEnding::StoppedByPerson => TurnEnd::Failed {
            detail: "The turn was stopped.".to_owned(),
        },
        TurnEnding::StoppedByTicketd(StopReason::TakenOver) => TurnEnd::TakenOver,
        // The Chat was trashed, or the person's resume replaced its harness, while the
        // agent worked: the agent's turn was cut off, which is the step failing.
        TurnEnding::StoppedByTicketd(
            reason @ (StopReason::Trashed | StopReason::ExplicitResume),
        ) => TurnEnd::Failed {
            detail: reason.words().to_owned(),
        },
        TurnEnding::StoppedByTicketd(reason) => TurnEnd::Stopped(Some(reason)),
        TurnEnding::ContactLost(detail) => TurnEnd::Crashed {
            detail: detail.unwrap_or_default(),
        },
    }
}
