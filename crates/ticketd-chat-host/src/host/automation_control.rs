//! Coordinates a person's takeover of an Automation conversation and its agents.

use std::sync::Weak;

use ticketd_core::{AutomationRun, PreparedChatInput};
use tokio::sync::OwnedMutexGuard;

use super::*;

const TAKEOVER_RETRY: Duration = Duration::from_millis(125);
// Stop can finish runtime cleanup while an admitted Prompt still has part of
// its transport write window left.
const STOP_PROMPT_TIMEOUT: Duration = WRITE_TIMEOUT.saturating_add(CLOSE_TIMEOUT);

/// In-flight Prompt write fences by Workspace generation and Automation run ID.
type PromptFences = HashMap<(u64, String), Weak<AsyncMutex<()>>>;

type TakeoverGates = HashMap<String, Vec<watch::Receiver<TakeoverStage>>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TakeoverStage {
    Pending,
    HarnessesClosed,
    Finished,
}

#[derive(Default)]
pub(super) struct Control {
    prompt_fences: Mutex<PromptFences>,
    taking_over: Mutex<TakeoverGates>,
    #[cfg(test)]
    pub(super) ownership_checks: AtomicU64,
}

impl Control {
    fn gates(&self) -> MutexGuard<'_, TakeoverGates> {
        self.taking_over
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn pending(&self, chat_id: &str) -> bool {
        self.gates().contains_key(chat_id)
    }

    pub(super) fn snapshot(&self) -> TakeoverGates {
        self.gates().clone()
    }

    pub(super) fn clear(&self) {
        self.gates().clear();
    }
}

pub(super) struct TakeOver {
    host: ChatHost,
    pub(super) chat_id: String,
    siblings: Mutex<Vec<String>>,
    finished: watch::Sender<TakeoverStage>,
}

impl TakeOver {
    /// The gate becomes visible before ownership changes. No routing lock or
    /// SQLite operation is needed to extend it to the run's other Chats.
    pub(super) fn cover_steps(&self, run: &AutomationRun) {
        let mut taking_over = self.host.taking_over();
        let mut siblings = self.siblings.lock().unwrap_or_else(PoisonError::into_inner);
        for chat_id in run.steps.iter().filter_map(|step| step.chat_id.as_ref()) {
            if *chat_id != self.chat_id && !siblings.contains(chat_id) {
                taking_over
                    .entry(chat_id.clone())
                    .or_default()
                    .push(self.finished.subscribe());
                siblings.push(chat_id.clone());
            }
        }
    }
}

impl Drop for TakeOver {
    fn drop(&mut self) {
        let mut taking_over = self.host.taking_over();
        let done = self.finished.subscribe();
        for chat_id in std::iter::once(&self.chat_id).chain(
            self.siblings
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .iter(),
        ) {
            if let Some(gates) = taking_over.get_mut(chat_id) {
                gates.retain(|gate| !gate.same_channel(&done));
                if gates.is_empty() {
                    taking_over.remove(chat_id);
                }
            }
        }
        self.finished.send_replace(TakeoverStage::Finished);
    }
}

pub(super) struct ReplyPayload {
    pub(super) attachments: Vec<ChatAttachmentContent>,
    pub(super) change: Option<ChatInputChange>,
}

pub(super) enum ReplyRoute {
    Saved(Box<ChatInputReceipt>),
    Ordinary(ReplyPayload),
}

impl ChatHost {
    pub(super) async fn try_automation_reply(
        &self,
        chat_id: &str,
        command_id: Option<&str>,
        text: &str,
        mode: SendMode,
        generation: u64,
        payload: ReplyPayload,
    ) -> Result<ReplyRoute, HostError> {
        let run_id = match self.settings(chat_id) {
            Some(owner) => Some(owner.settings.run_id.clone()),
            None => self.automation_run_for_chat(chat_id, generation).await?,
        };
        let Some(run_id) = run_id else {
            return Ok(ReplyRoute::Ordinary(payload));
        };
        let gate = self.begin_take_over(chat_id, &run_id, generation)?;
        let command_id = command_id.map(str::to_owned);
        let host = self.clone();
        let chat_id = chat_id.to_owned();
        let text = text.to_owned();
        let payload = Arc::new(payload);
        let gate = Arc::new(gate);
        let (requester, mut caller) = watch::channel(());
        let (saved_after_close, saved) = oneshot::channel();
        // A committed reply must finish taking control even if the caller leaves.
        let task = tokio::spawn(async move {
            let saved = {
                let _prompt = tokio::select! {
                    _ = caller.changed() => return Err(HostError::Quitting),
                    prompt = host.wait_for_prompt_write(&run_id, generation, CLOSE_TIMEOUT) => prompt?,
                };
                let chat = chat_id.clone();
                let checking = host.clone();
                let fence = gate.clone();
                let input = payload.clone();
                host.commit_automation_control(generation, Some(caller), move |workspace| {
                    let ReplyPayload {
                        attachments,
                        change,
                    } = input.as_ref();
                    let Some(harness) = workspace.automation_chat_harness(&chat)? else {
                        return Ok(None);
                    };
                    if let Err(refusal) = checking.check_attachment_input(&harness, attachments) {
                        if let Some(command_id) = &command_id
                            && let Some(receipt) = workspace
                                .replay_automation_chat_reply_with_change(
                                    command_id,
                                    &chat,
                                    &text,
                                    attachments,
                                    change.as_ref(),
                                )?
                        {
                            return Ok(Some((receipt, None)));
                        }
                        return Err(refusal);
                    }
                    let reply = PreparedChatInput::new(
                        command_id.as_deref(),
                        &chat,
                        &text,
                        attachments,
                        change.as_ref(),
                    )?;
                    Ok(Some(
                        workspace.save_guarded_automation_chat_reply(reply, |run| {
                            fence.cover_steps(run)
                        })?,
                    ))
                })
                .await?
            };
            let Some((receipt, run)) = saved else {
                let payload = Arc::into_inner(payload).ok_or(HostError::Working)?;
                return Ok(ReplyRoute::Ordinary(payload));
            };
            if let Some(run) = run {
                let (_, unconfirmed) = host
                    .finish_take_over(&chat_id, run, generation, |unconfirmed, settling| {
                        if !unconfirmed {
                            gate.finished.send_replace(TakeoverStage::HarnessesClosed);
                        }
                        if settling {
                            let _ = saved_after_close.send(receipt.clone());
                        }
                    })
                    .await;
                if mode != SendMode::Queue
                    && !unconfirmed
                    && let Ok(commands) = host.routed_sender(&chat_id, Some(generation), true).await
                {
                    // Keep later sends behind the saved reply while waiting for mailbox space.
                    let (reply, scheduled) = oneshot::channel();
                    let sent = commands
                        .send(Command::ScheduleSaved {
                            message_id: receipt.id.clone(),
                            reply,
                        })
                        .await;
                    drop(gate);
                    if sent.is_ok() {
                        let _ = scheduled.await;
                    }
                }
            }
            Ok(ReplyRoute::Saved(Box::new(receipt)))
        });
        let result = tokio::select! {
            result = task => result.map_err(|_| HostError::Quitting)?,
            Ok(receipt) = saved => Ok(ReplyRoute::Saved(Box::new(receipt))),
        };
        drop(requester);
        result
    }

    /// Stops all agents of the run before allowing a new ordinary session.
    async fn finish_take_over(
        &self,
        chat_id: &str,
        run: AutomationRun,
        generation: u64,
        on_close: impl FnOnce(bool, bool),
    ) -> (bool, bool) {
        let mut closures = Vec::new();
        for step in run.steps.iter().filter_map(|step| step.chat_id.as_deref()) {
            let (_, done) =
                self.start_agent_close(step, StopReason::TakenOver, None, Some(generation));
            if let Some(done) = done {
                closures.push((step, done));
            }
        }
        let mut closed = false;
        let mut unconfirmed = false;
        let mut settling = false;
        for (step, done) in &mut closures {
            match done.wait_for(Option::is_some).await {
                Ok(result) => {
                    if let Some(result) = result.as_ref() {
                        closed |= *step == chat_id;
                        unconfirmed |= result.unconfirmed.is_some();
                        settling |= !result.settled;
                    }
                }
                Err(_) => unconfirmed = true,
            }
        }
        on_close(unconfirmed, settling);
        for (_, mut done) in closures {
            let _ = done
                .wait_for(|closed| closed.as_ref().is_some_and(|closed| closed.settled))
                .await;
        }
        (closed, unconfirmed)
    }

    pub(super) fn begin_take_over(
        &self,
        chat_id: &str,
        run_id: &str,
        generation: u64,
    ) -> Result<TakeOver, HostError> {
        // Admission and supervisor routing use the same lock.
        let _chats = self.chats();
        self.check_route_workspace(generation)?;
        let siblings: Vec<_> = self
            .unattended()
            .iter()
            .filter(|(id, owner)| {
                owner.workspace_generation == generation
                    && id.as_str() != chat_id
                    && owner.settings.run_id == run_id
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut taking_over = self.taking_over();
        if taking_over.contains_key(chat_id)
            || siblings.iter().any(|id| taking_over.contains_key(id))
        {
            return Err(HostError::Working);
        }
        let (finished, done) = watch::channel(TakeoverStage::Pending);
        let chat_id = chat_id.to_owned();
        for id in std::iter::once(&chat_id).chain(&siblings) {
            taking_over.insert(id.clone(), vec![done.clone()]);
        }
        Ok(TakeOver {
            host: self.clone(),
            chat_id,
            siblings: Mutex::new(siblings),
            finished,
        })
    }

    pub(crate) fn prompt_fence(&self, run_id: &str, generation: u64) -> Arc<AsyncMutex<()>> {
        let mut fences = self
            .inner
            .automation_control
            .prompt_fences
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        fences.retain(|_, fence| fence.strong_count() > 0);
        let key = (generation, run_id.to_owned());
        if let Some(fence) = fences.get(&key).and_then(Weak::upgrade) {
            return fence;
        }
        let fence = Arc::new(AsyncMutex::new(()));
        fences.insert(key, Arc::downgrade(&fence));
        fence
    }

    async fn wait_for_prompt_write(
        &self,
        run_id: &str,
        generation: u64,
        limit: Duration,
    ) -> Result<OwnedMutexGuard<()>, HostError> {
        timeout(limit, self.prompt_fence(run_id, generation).lock_owned())
            .await
            .map_err(|_| HostError::Working)
    }

    async fn automation_run_for_chat(
        &self,
        chat_id: &str,
        generation: u64,
    ) -> Result<Option<String>, HostError> {
        #[cfg(test)]
        self.inner
            .automation_control
            .ownership_checks
            .fetch_add(1, Ordering::Relaxed);
        let open = self.inner.persistence.workspace_opener(generation);
        let chat_id = chat_id.to_owned();
        let mut read =
            tokio::task::spawn_blocking(move || open()?.automation_chat_run_id(&chat_id));
        let result = match timeout(CLOSE_TIMEOUT, &mut read).await {
            Ok(result) => result,
            Err(_) => {
                read.abort();
                return Err(HostError::Working);
            }
        };
        self.check_route_workspace(generation)?;
        Ok(result.map_err(|_| HostError::Quitting)??)
    }

    /// The person's Stop: pauses queue dispatch and asks the harness to interrupt the
    /// active turn. In the Chat of an Automation run that is going, it takes the run
    /// over, which stops the agent by closing its unattended harness. It means the
    /// person's Stop and nothing else: when ticketd closes an agent because its run
    /// ended, it uses `end_run_agents`.
    pub(crate) async fn stop_one(&self, chat_id: &str) -> Result<(), HostError> {
        loop {
            if let Some(stopped) = self.stop_attempt(chat_id).await.transpose() {
                return stopped;
            }
        }
    }

    /// One pass of Stop. `None` asks for another pass after a takeover holder
    /// settled without taking the run over.
    async fn stop_attempt(&self, chat_id: &str) -> Result<Option<()>, HostError> {
        // An ordinary running Chat already has a supervisor that owns its
        // generation. Its Stop must not require a Workspace checkout.
        let ordinary = {
            let chats = self.chats();
            self.serving()?;
            chats
                .get(chat_id)
                .filter(|commands| !commands.is_closed())
                .cloned()
        };
        if self.settings(chat_id).is_none()
            && self.live().get(chat_id).is_some_and(|live| live.running)
            && let Some(commands) = ordinary
        {
            let (reply, stopped) = oneshot::channel();
            commands
                .send(Command::StopOrdinary(reply))
                .await
                .map_err(|_| HostError::Quitting)?;
            if stopped.await.map_err(|_| HostError::Quitting)?? {
                return Ok(Some(()));
            }
        }
        if let Some(owner) = self.settings(chat_id) {
            return self.stop_live_automation(chat_id, chat_id, owner).await;
        }
        let mut sibling_cleanup_unconfirmed = false;
        let generation = self.workspace_generation();
        let run_id = self.automation_run_for_chat(chat_id, generation).await?;
        if let Some(run_id) = run_id {
            let sibling = self.unattended().iter().find_map(|(id, owner)| {
                (owner.workspace_generation == generation
                    && owner.settings.run_id == run_id
                    && !*owner.turned_off.borrow())
                .then(|| (id.clone(), owner.clone()))
            });
            if let Some((id, owner)) = sibling {
                return self.stop_live_automation(chat_id, &id, owner).await;
            }
            let gate = self.begin_take_over(chat_id, &run_id, generation)?;
            let run = {
                let _prompt = self
                    .wait_for_prompt_write(&run_id, generation, STOP_PROMPT_TIMEOUT)
                    .await?;
                let run = self.commit_live_stop(chat_id, generation).await?;
                if let Some(run) = &run {
                    let _chats = self.chats();
                    self.check_route_workspace(generation)?;
                    gate.cover_steps(run);
                }
                run
            };
            if let Some(run) = run {
                let host = self.clone();
                let chat_id = chat_id.to_owned();
                // The committed takeover must close all run agents even if Stop's caller leaves.
                let (closed, unconfirmed) = tokio::spawn(async move {
                    let _gate = gate;
                    host.finish_take_over(&chat_id, run, generation, |_, _| {})
                        .await
                })
                .await
                .map_err(|_| HostError::Quitting)?;
                if closed {
                    return if unconfirmed {
                        Err(HostError::PermissionRestartCleanupUnconfirmed)
                    } else {
                        Ok(Some(()))
                    };
                }
                sibling_cleanup_unconfirmed = unconfirmed;
            }
        }
        self.ask(chat_id, Command::Stop).await?;
        if sibling_cleanup_unconfirmed
            || (self.closing_agents().contains_key(chat_id)
                && self.inner.lifecycle.has_runtime_cleanup(chat_id))
        {
            return Err(HostError::PermissionRestartCleanupUnconfirmed);
        }
        Ok(Some(()))
    }

    /// Stop has a live owner, so its generation can be closed before storage is
    /// writable. The gate keeps the Chat fenced until both halves settle.
    async fn stop_live_automation(
        &self,
        chat_id: &str,
        agent_chat: &str,
        owner: Arc<UnattendedChat>,
    ) -> Result<Option<()>, HostError> {
        let generation = owner.workspace_generation;
        let gate = match self.begin_take_over(chat_id, &owner.settings.run_id, generation) {
            Err(HostError::Working) => {
                return self.stop_behind_takeover(chat_id, agent_chat, owner).await;
            }
            gate => gate?,
        };
        let prompt = self
            .wait_for_prompt_write(&owner.settings.run_id, generation, STOP_PROMPT_TIMEOUT)
            .await?;
        self.check_route_workspace(generation)?;
        let host = self.clone();
        let chat_id = chat_id.to_owned();
        let agent_chat = agent_chat.to_owned();
        tokio::spawn(async move {
            let closing = host.end_owned_unattended(&agent_chat, &owner, StopReason::TakenOver);
            let committing = host.commit_live_stop(&chat_id, generation);
            // Poll the close first: it detaches exactly this owner before the
            // run's waiter can report another outcome.
            let (close, run) = tokio::join!(biased; closing, committing);
            drop(prompt);
            let run = run?;
            let sibling_unconfirmed = if let Some(run) = run {
                {
                    let _routes = host.chats();
                    host.check_route_workspace(generation)?;
                    gate.cover_steps(&run);
                }
                host.finish_take_over(&chat_id, run, generation, |_, _| {})
                    .await
                    .1
            } else {
                false
            };
            if let Some(position) = owner.shutdown_position().await? {
                host.wait_for_unattended_save(position, generation).await?;
            }
            if agent_chat != chat_id
                && let Some(message_id) = owner.first_message.get()
            {
                host.set_aside_first_prompt(
                    &agent_chat,
                    message_id,
                    StopReason::TakenOver,
                    generation,
                )
                .await;
            }
            if sibling_unconfirmed
                || close
                    .closed
                    .is_some_and(|closed| closed.unconfirmed.is_some())
            {
                return Err(HostError::PermissionRestartCleanupUnconfirmed);
            }
            Ok(Some(()))
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    /// A reply or another Stop holds the takeover gate, perhaps while it waits
    /// for a locked Workspace. Stop still interrupts the live Harness now, then
    /// lets the holder settle the run and finishes whatever it left.
    async fn stop_behind_takeover(
        &self,
        chat_id: &str,
        agent_chat: &str,
        owner: Arc<UnattendedChat>,
    ) -> Result<Option<()>, HostError> {
        let generation = owner.workspace_generation;
        let host = self.clone();
        let chat_id = chat_id.to_owned();
        let agent_chat = agent_chat.to_owned();
        tokio::spawn(async move {
            let close = host
                .end_owned_unattended(&agent_chat, &owner, StopReason::TakenOver)
                .await;
            timeout(CLOSE_TIMEOUT, async {
                host.wait_for_takeover(&chat_id, generation).await;
                if agent_chat != chat_id {
                    host.wait_for_takeover(&agent_chat, generation).await;
                }
            })
            .await
            .map_err(|_| HostError::Working)?;
            host.check_route_workspace(generation)?;
            if host
                .automation_run_for_chat(&chat_id, generation)
                .await?
                .is_some()
            {
                // The holder ended without taking the run over.
                return Ok(None);
            }
            if agent_chat != chat_id
                && let Some(message_id) = owner.first_message.get()
            {
                host.set_aside_first_prompt(
                    &agent_chat,
                    message_id,
                    StopReason::TakenOver,
                    generation,
                )
                .await;
            }
            if close
                .closed
                .is_some_and(|closed| closed.unconfirmed.is_some())
            {
                return Err(HostError::PermissionRestartCleanupUnconfirmed);
            }
            Ok(Some(()))
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    async fn commit_live_stop(
        &self,
        chat_id: &str,
        generation: u64,
    ) -> Result<Option<AutomationRun>, HostError> {
        let chat_id = chat_id.to_owned();
        self.commit_automation_control(generation, None, move |workspace| {
            Ok(workspace
                .try_chat_write(|workspace| workspace.take_over_automation_run(&chat_id, false))?)
        })
        .await
    }

    async fn commit_automation_control<T: Send + 'static>(
        &self,
        generation: u64,
        caller: Option<watch::Receiver<()>>,
        apply: impl Fn(&mut ticketd_core::Workspace) -> Result<T, HostError> + Send + Sync + 'static,
    ) -> Result<T, HostError> {
        let open = self.inner.persistence.workspace_opener(generation);
        let apply = Arc::new(apply);
        // A reply that cannot commit is refused and the person sends it again. Stop
        // has already closed the agent, so giving up would leave a run that says it
        // is going with no agent: it waits while this Workspace is still served.
        let deadline = caller.as_ref().map(|_| Instant::now() + CLOSE_TIMEOUT);
        let mut previous_lock = None;
        loop {
            self.check_route_workspace(generation)?;
            let (host, open, apply, caller) = (
                self.clone(),
                open.clone(),
                Arc::downgrade(&apply),
                caller.clone(),
            );
            let lease = Arc::new(AtomicBool::new(false));
            let worker_lease = lease.clone();
            let mut write = tokio::task::spawn_blocking(move || {
                if caller
                    .as_ref()
                    .is_some_and(|caller| caller.has_changed().is_err())
                {
                    return Err(HostError::Quitting);
                }
                let mut workspace = open().map_err(HostError::Core)?;
                host.check_route_workspace(generation)?;
                if caller
                    .as_ref()
                    .is_some_and(|caller| caller.has_changed().is_err())
                {
                    return Err(HostError::Quitting);
                }
                if deadline.is_some_and(|deadline| Instant::now() >= deadline)
                    || worker_lease.swap(true, Ordering::AcqRel)
                {
                    return Err(HostError::Working);
                }
                // A checkout canceled before the write cannot keep takeover
                // ownership or request data alive while its opener unwinds.
                let apply = apply.upgrade().ok_or(HostError::Quitting)?;
                apply(&mut workspace)
            });
            let result = match deadline {
                Some(deadline) => timeout_at(deadline, &mut write).await,
                None => Ok((&mut write).await),
            };
            let result = match result {
                Ok(result) => result,
                Err(_) if !lease.swap(true, Ordering::AcqRel) => {
                    write.abort();
                    return Err(previous_lock.unwrap_or(HostError::Working));
                }
                // A started write may commit. Keep its result as the caller's outcome.
                Err(_) => write.await,
            }
            .map_err(|_| HostError::Quitting)?;
            match result {
                Err(HostError::Core(error)) if error.kind() == FailureKind::WorkspaceLocked => {
                    if deadline.is_some_and(|deadline| Instant::now() + TAKEOVER_RETRY > deadline) {
                        return Err(error.into());
                    }
                    previous_lock = Some(error.into());
                    sleep(TAKEOVER_RETRY).await;
                }
                Err(HostError::Working)
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline) =>
                {
                    return Err(previous_lock.unwrap_or(HostError::Working));
                }
                other => return other,
            }
        }
    }

    /// Stop a run with a registered agent before waiting on its Workspace save.
    /// The caller handles runs without a live owner through the usual workflow.
    pub async fn stop_live_automation_run(
        &self,
        run_id: &str,
    ) -> Result<Option<AutomationRun>, HostError> {
        let generation = self.workspace_generation();
        let live = self.unattended().iter().find_map(|(id, owner)| {
            (owner.workspace_generation == generation
                && owner.settings.run_id == run_id
                && !*owner.turned_off.borrow())
            .then(|| (id.clone(), owner.clone()))
        });
        let Some((chat_id, owner)) = live else {
            return Ok(None);
        };
        let gate = match self.begin_take_over(&chat_id, run_id, generation) {
            Err(HostError::Working) => {
                // A reply or Stop holds the run's gate, perhaps behind a locked
                // Workspace. Interrupt the Harness now and leave the run to the
                // caller's usual workflow once the holder settles.
                let close = self
                    .end_owned_unattended(&chat_id, &owner, StopReason::RunEnded)
                    .await;
                if close
                    .closed
                    .is_some_and(|closed| closed.unconfirmed.is_some())
                {
                    tracing::warn!(chat_id, "the agent in a Chat may still be running");
                }
                timeout(CLOSE_TIMEOUT, self.wait_for_takeover(&chat_id, generation))
                    .await
                    .map_err(|_| HostError::Working)?;
                self.check_route_workspace(generation)?;
                return Ok(None);
            }
            gate => gate?,
        };
        let host = self.clone();
        let run_id = run_id.to_owned();
        tokio::spawn(async move {
            let closing = host.end_owned_unattended(&chat_id, &owner, StopReason::RunEnded);
            let committing = async {
                let _prompt = host
                    .wait_for_prompt_write(&run_id, generation, STOP_PROMPT_TIMEOUT)
                    .await?;
                host.commit_automation_control(generation, None, move |workspace| {
                    Ok(workspace
                        .try_chat_write(|workspace| workspace.stop_automation_run(&run_id))?)
                })
                .await
            };
            let (close, stopped) = tokio::join!(biased; closing, committing);
            let (run, chats) = stopped?;
            {
                let _routes = host.chats();
                host.check_route_workspace(generation)?;
                gate.cover_steps(&run);
            }
            if close
                .closed
                .is_some_and(|closed| closed.unconfirmed.is_some())
            {
                tracing::warn!(chat_id, "the agent in a Chat may still be running");
            }
            for unconfirmed in host.end_run_agents_for(&chats, Some(generation)).await {
                tracing::warn!(
                    chat_id = unconfirmed.chat_id,
                    "the agent in a Chat may still be running"
                );
            }
            Ok(Some(run))
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    pub(crate) async fn wait_for_takeover(&self, chat_id: &str, generation: u64) {
        loop {
            let gate = {
                let taking_over = self.taking_over();
                if self.workspace_generation() != generation {
                    return;
                }
                taking_over
                    .get(chat_id)
                    .and_then(|gates| gates.first().cloned())
            };
            let Some(mut gate) = gate else {
                return;
            };
            let _ = gate
                .wait_for(|stage| *stage == TakeoverStage::Finished)
                .await;
        }
    }

    pub(super) fn taking_over(&self) -> MutexGuard<'_, TakeoverGates> {
        self.inner
            .automation_control
            .taking_over
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
