//! Carries advice between Agents over the one Chat Host: sends each saved attempt in the
//! adviser's own Chat, records what came of it, and stops what the lead no longer waits
//! for. The rules live in the core; this only connects them to the host.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use ticketd_core::{ADVICE_TIMEOUT_MS, Addressing, Workspace};

use crate::host::HostLifecycle;
use crate::{AddressSource, ChatHost, HostError, SendMode, WorkspaceOpener};

/// The time now, in milliseconds. The desktop passes the system clock.
pub type AdviceClock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// What `base` answers about an input, with advice added: an adviser's Chat is addressed
/// here, and a lead's Chat learns its advisers and reuses saved advice.
pub fn with_advice(base: AddressSource) -> AddressSource {
    Arc::new(move |workspace, chat, message| {
        if let Some(advice) = workspace
            .address_advice_input(chat, message)
            .map_err(|error| error.to_string())?
        {
            return Ok(advice);
        }
        let addressing: Addressing = base(workspace, chat, message)?;
        workspace
            .extend_lead_addressing(chat, addressing)
            .map_err(|error| error.to_string())
    })
}

/// One mark closes a Chat and all of its outstanding questions. An old writer
/// must still see the Stop after a later message has reopened the Chat.
#[derive(Default)]
struct ChatStop {
    epoch: u64,
    stopped: bool,
    advisers: Vec<Weak<ChatPromptAdmission>>,
    /// The pending handover that holds the Chat. Its own opening request will be the
    /// one admission let past it.
    hold: Option<String>,
}

#[derive(Default)]
pub(crate) struct AdviceStops {
    pending: HashMap<String, u64>,
    /// Pending Stops that are a handover's own: the Chat's discussion requests wait
    /// for the handover's end to decide what becomes of them.
    for_handover: HashSet<String>,
    chats: HashMap<String, ChatStop>,
    pub(crate) changed: Arc<tokio::sync::Notify>,
}

impl AdviceStops {
    pub(crate) fn pending(&self, chat: &str) -> bool {
        self.pending.contains_key(chat)
    }

    pub(crate) fn unsaved(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn stopped(&self, chat: &str) -> bool {
        self.chats.get(chat).is_some_and(|state| state.stopped)
    }

    pub(crate) fn epoch(&self, chat: &str) -> u64 {
        self.chats.get(chat).map_or(0, |state| state.epoch)
    }

    pub(crate) fn held(&self, chat: &str) -> Option<&str> {
        self.chats.get(chat)?.hold.as_deref()
    }

    pub(crate) fn hold_unless_held(&mut self, chat: &str, handover: &str) {
        let state = self.chats.entry(chat.to_owned()).or_default();
        state.hold.get_or_insert_with(|| handover.to_owned());
    }

    /// Returns whether the mark changed.
    pub(crate) fn set_hold(&mut self, chat: &str, handover: Option<String>) -> bool {
        if handover.is_none() && !self.chats.contains_key(chat) {
            return false;
        }
        let state = self.chats.entry(chat.to_owned()).or_default();
        let changed = state.hold != handover;
        state.hold = handover;
        changed
    }

    pub(crate) fn replace_holds(&mut self, holds: impl Iterator<Item = (String, String)>) {
        for state in self.chats.values_mut() {
            state.hold = None;
        }
        for (chat, handover) in holds {
            self.chats.entry(chat).or_default().hold = Some(handover);
        }
    }

    fn mark(&mut self, lead: &str, persist: bool, for_handover: bool) -> (u64, Vec<String>) {
        let state = self.chats.entry(lead.to_owned()).or_default();
        state.epoch += 1;
        state.stopped = true;
        self.changed.notify_waiters();
        if persist {
            if !for_handover {
                self.for_handover.remove(lead);
            } else if !self.pending.contains_key(lead) {
                self.for_handover.insert(lead.to_owned());
            }
            self.pending.insert(lead.to_owned(), state.epoch);
        }
        let chats = state
            .advisers
            .iter()
            .filter_map(Weak::upgrade)
            .map(|adviser| adviser.chat.clone())
            .collect();
        (state.epoch, chats)
    }
}

#[derive(Clone)]
pub(crate) struct DispatchMarks {
    epoch: u64,
    lead: Option<(String, u64)>,
}

impl DispatchMarks {
    pub(crate) fn advice_lead_chat_id(&self) -> Option<&str> {
        self.lead.as_ref().map(|(lead, _)| lead.as_str())
    }

    fn still_current(&self, stops: &AdviceStops, chat: &str) -> bool {
        stops.epoch(chat) == self.epoch
            && self
                .lead
                .as_ref()
                .is_none_or(|(lead, epoch)| stops.epoch(lead) == *epoch && !stops.stopped(lead))
    }

    pub(crate) fn allow_command(&self, stops: &AdviceStops, chat: &str) -> bool {
        self.still_current(stops, chat) && !stops.stopped(chat)
    }
}

/// The supervisor owns this through the Turn. Only the input carrying the
/// question belongs to the lead, even if the person later uses the same Chat.
pub struct ChatPromptAdmission {
    lifecycle: Arc<HostLifecycle>,
    chat: String,
    marks: DispatchMarks,
    session: Option<ticketd_core::app_channel::SessionSecret>,
    start_pending: AtomicBool,
    /// The handover whose own message this is, so its first write passes the hold.
    handover: OnceLock<String>,
    handover_context: OnceLock<HandoverContext>,
}

struct HandoverContext {
    workspace: WorkspaceOpener,
    message: String,
}

impl ChatPromptAdmission {
    pub(crate) fn register(
        lifecycle: &Arc<HostLifecycle>,
        chat: &str,
        lead: Option<String>,
        starts_turn: bool,
        session: Option<ticketd_core::app_channel::SessionSecret>,
        expected_epoch: Option<u64>,
    ) -> Option<Arc<Self>> {
        let mut stops = lifecycle.advice_stops();
        let epoch = stops.epoch(chat);
        if expected_epoch.is_some_and(|expected| expected != epoch)
            || lead.as_ref().is_some_and(|lead| stops.stopped(lead))
        {
            return None;
        }
        let input = Arc::new(Self {
            lifecycle: lifecycle.clone(),
            chat: chat.to_owned(),
            marks: DispatchMarks {
                epoch,
                lead: lead.map(|lead| {
                    let epoch = stops.epoch(&lead);
                    (lead, epoch)
                }),
            },
            session,
            start_pending: AtomicBool::new(starts_turn),
            handover: OnceLock::new(),
            handover_context: OnceLock::new(),
        });
        if let Some((lead, _)) = &input.marks.lead {
            let advisers = &mut stops.chats.entry(lead.clone()).or_default().advisers;
            advisers.retain(|entry| entry.strong_count() > 0);
            advisers.push(Arc::downgrade(&input));
        }
        Some(input)
    }

    /// Call it on an admission just registered. A lead's Stop may already watch it,
    /// as it does an adviser's.
    pub(crate) fn for_handover(self: Arc<Self>, handover: &str) -> Arc<Self> {
        let _ = self.handover.set(handover.to_owned());
        self
    }

    pub(crate) fn with_handover_context(
        self: Arc<Self>,
        workspace: WorkspaceOpener,
        message: String,
    ) -> Arc<Self> {
        let _ = self
            .handover_context
            .set(HandoverContext { workspace, message });
        self
    }

    fn require_handover_context(&self) -> Result<(), crate::Refusal> {
        // A later Steer has its own context checks. This guard covers just the opening.
        if self.start_pending.load(Ordering::Relaxed)
            && let Some(context) = self.handover_context.get()
        {
            let workspace =
                (context.workspace)().map_err(|_| crate::Refusal::HandoverContextUnavailable)?;
            workspace
                .require_chat_handover_context(&self.chat, &context.message)
                .map_err(|error| match error {
                    ticketd_core::Error::HandoverWaits {
                        why: ticketd_core::HandoverWait::Gone,
                        ..
                    } => crate::Refusal::HandoverDestinationGone,
                    ticketd_core::Error::HandoverWaits { .. } => {
                        crate::Refusal::HandoverContextChanged
                    }
                    _ => crate::Refusal::HandoverContextUnavailable,
                })?;
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<(), crate::Refusal> {
        self.require_handover_context()?;
        let mut stops = self.lifecycle.advice_stops();
        self.validate(&stops)?;
        self.unheld(&stops)?;
        self.started(&mut stops);
        Ok(())
    }

    /// A hold is checked here and not at the first byte: once a Harness's protocol
    /// state holds a message, it goes out and its real delivery is recorded.
    pub(crate) fn before_prepare(&self) -> Result<(), crate::Refusal> {
        self.require_handover_context()?;
        let stops = self.lifecycle.advice_stops();
        self.validate(&stops)?;
        self.unheld(&stops)
    }

    fn unheld(&self, stops: &AdviceStops) -> Result<(), crate::Refusal> {
        match stops.held(&self.chat) {
            // Only until its own first write: a later Steer in the same Turn is held.
            Some(id)
                if self.handover.get().is_some_and(|own| own == id)
                    && self.start_pending.load(Ordering::Relaxed) =>
            {
                Ok(())
            }
            Some(_) => Err(crate::Refusal::Held),
            None => Ok(()),
        }
    }

    fn validate(&self, stops: &AdviceStops) -> Result<(), crate::Refusal> {
        if !self.marks.still_current(stops, &self.chat) {
            return Err(crate::Refusal::UnknownRequest);
        }
        Ok(())
    }

    fn started(&self, stops: &mut AdviceStops) {
        // Steers and direct sub-agent input reuse the original Stop marks. Only
        // the opening input resets the session's Turn at its first write.
        if self.start_pending.swap(false, Ordering::Relaxed) {
            if let Some(state) = stops.chats.get_mut(&self.chat) {
                state.stopped = false;
            }
            if let Some(session) = self.session {
                self.lifecycle
                    .sessions
                    .dispatched(session, self.marks.clone());
            }
        }
    }

    /// Serialize Stop with the first successful nonblocking write. Never hold
    /// the mark across serialization, a wait for pipe capacity, or a flush.
    pub(crate) async fn write_first(
        &self,
        writer: &mut crate::stdio::Writer,
        bytes: &[u8],
    ) -> Result<usize, crate::connection::WriteFailure> {
        use crate::connection::WriteFailure;
        use std::task::Poll;
        use tokio::io::AsyncWrite;
        let changed = self.lifecycle.advice_stops().changed.clone();
        loop {
            let stopped = changed.notified();
            let attempt = std::future::poll_fn(|cx| {
                let mut stops = self.lifecycle.advice_stops();
                self.validate(&stops).map_err(WriteFailure::Refused)?;
                match std::pin::Pin::new(&mut *writer).poll_write(cx, bytes) {
                    Poll::Pending => Poll::Pending,
                    Poll::Ready(Ok(0) | Err(_)) => Poll::Ready(Err(WriteFailure::Lost)),
                    Poll::Ready(Ok(written)) => {
                        self.started(&mut stops);
                        Poll::Ready(Ok(written))
                    }
                }
            });
            tokio::select! {
                _ = stopped => continue,
                result = attempt => return result,
            }
        }
    }
}

#[derive(Clone)]
pub struct AdviceCoordinator {
    host: ChatHost,
    opener: WorkspaceOpener,
    clock: AdviceClock,
}

impl AdviceCoordinator {
    pub fn new(host: ChatHost, opener: WorkspaceOpener, clock: AdviceClock) -> Self {
        Self {
            host,
            opener,
            clock,
        }
    }

    async fn core<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Workspace) -> Result<T, ticketd_core::Error> + Send + 'static,
    ) -> Result<T, HostError> {
        let opener = self.opener.clone();
        tokio::task::spawn_blocking(move || {
            let mut workspace = opener()?;
            operation(&mut workspace)
        })
        .await
        .map_err(|_| HostError::Quitting)?
        .map_err(HostError::from)
    }

    /// Record what arrived or ran out of time and send what is waiting. Safe to repeat
    /// and safe to miss: every step starts from saved records.
    pub async fn tick(&self) -> Result<(), HostError> {
        self.save_stops().await?;
        let now = (self.clock)();
        let settlement = self.core(move |core| core.settle_advice(now)).await?;
        for lead in settlement.leads_with_answers {
            self.host.notify_history_changed(&lead).await;
        }
        for chat in settlement.advisers_to_stop {
            self.host.stop_one(&chat).await?;
        }
        let host = self.host.clone();
        for attempt in self
            .core(move |core| {
                core.dispatch_advice(now, ADVICE_TIMEOUT_MS, |lead| {
                    host.advice_stops().stopped(lead)
                })
            })
            .await?
        {
            self.host
                .send(
                    &attempt.chat_id,
                    Some(&attempt.command_id),
                    &attempt.question,
                    SendMode::Auto,
                )
                .await?;
        }
        Ok(())
    }

    /// Tick only when something waits for it, so an idle desktop writes nothing.
    pub async fn tend(&self) -> Result<(), HostError> {
        self.save_stops().await?;
        if self.core(|core| core.advice_outstanding()).await? {
            self.tick().await?;
        }
        Ok(())
    }

    /// Stop the Chat and its advisers together, even if revocation must wait.
    pub async fn stop(&self, lead_chat_id: &str) -> Result<(), HostError> {
        self.host.stop(lead_chat_id).await
    }

    /// Save the Stops the Workspace could not take at the time.
    pub async fn save_stops(&self) -> Result<(), HostError> {
        let stopped = self.host.advice_stops().pending.clone();
        for (lead, generation) in stopped {
            self.host.save_stop(lead, generation).await?;
        }
        Ok(())
    }

    /// A discussion Stop revokes one request, never its queued siblings.
    pub async fn stop_agent_request(
        &self,
        request_id: &str,
    ) -> Result<ticketd_core::AgentRequest, HostError> {
        let id = request_id.to_owned();
        let request = self.core(move |core| core.stop_agent_request(&id)).await?;
        if request.state == ticketd_core::AgentRequestState::Stopped
            && let Some(message) = &request.message_id
        {
            self.host.stop_input(&request.chat_id, message).await?;
            self.stop_abandoned(&request.chat_id).await?;
        }
        Ok(request)
    }

    /// Stop the advisers a lead's Chat no longer waits for.
    pub async fn stop_abandoned(&self, lead_chat_id: &str) -> Result<(), HostError> {
        let lead = lead_chat_id.to_owned();
        for chat in self
            .core(move |core| core.abandoned_advice_chats(&lead))
            .await?
        {
            self.host.stop_one(&chat).await?;
        }
        Ok(())
    }

    /// The person resumes a lead's Chat.
    pub async fn resume(&self, lead_chat_id: &str) -> Result<(), HostError> {
        self.save_stops().await?;
        if let Some(handover) = self.host.advice_stops().held(lead_chat_id) {
            return Err(ticketd_core::Error::ChatHandoverPending(handover.to_owned()).into());
        }
        let lead = lead_chat_id.to_owned();
        let inputs = self.core(move |core| core.resume_advice(&lead)).await?;
        self.host.resume_queue(lead_chat_id).await?;
        for input in inputs {
            self.host
                .send(
                    lead_chat_id,
                    Some(&input.command_id),
                    &input.text,
                    SendMode::Auto,
                )
                .await?;
        }
        self.tick().await
    }
}

impl ChatHost {
    /// The person's Stop also takes over a running Automation.
    pub async fn stop(&self, lead: &str) -> Result<(), HostError> {
        // Noted before anything is stopped, so no step sends past it.
        let held = self.advice_stops().held(lead).map(str::to_owned);
        if let Some(handover) = held {
            self.inner_lifecycle()
                .handovers
                .person_stopped(lead, &handover);
        }
        let stopped = self.stop_with_advisers(lead, self.stop_one(lead)).await;
        self.cancel_stopped_handover(lead).await;
        stopped
    }

    pub(crate) async fn stop_with_advisers(
        &self,
        lead: &str,
        stop_lead: impl Future<Output = Result<(), HostError>>,
    ) -> Result<(), HostError> {
        self.stop_marked(lead, stop_lead, false).await
    }

    /// Mark every question before routing any Stop. A busy or unresponsive Chat
    /// cannot hold up its siblings. Persist only after all interrupts are underway.
    pub(crate) async fn stop_marked(
        &self,
        lead: &str,
        stop_lead: impl Future<Output = Result<(), HostError>>,
        for_handover: bool,
    ) -> Result<(), HostError> {
        self.serving()?;
        let persist = self.has_addressing();
        let (generation, advisers) = self.advice_stops().mark(lead, persist, for_handover);
        let mut pending = tokio::task::JoinSet::new();
        for chat in advisers {
            let host = self.clone();
            pending.spawn(async move { host.stop_one(&chat).await });
        }
        let mut result = stop_lead.await;
        while let Some(stopped) = pending.join_next().await {
            result = result.and(stopped.unwrap_or(Err(HostError::Quitting)));
        }
        if persist && let Err(error) = self.save_stop(lead.to_owned(), generation).await {
            let error_kind = match error {
                HostError::Core(error) => error.kind().code(),
                _ => "chat_host",
            };
            tracing::warn!(error_kind, "could not save a Stop yet");
        }
        result
    }

    async fn save_stop(&self, lead: String, generation: u64) -> Result<(), HostError> {
        self.route_io(move |host| {
            let mut core = host.workspace()?;
            if host.advice_stops().pending.get(&lead) != Some(&generation) {
                return Ok(());
            }
            if !host.advice_stops().for_handover.contains(&lead) {
                core.stop_chat_agent_requests(&lead)?;
            }
            core.cancel_advice(&lead)?;
            let mut stops = host.advice_stops();
            if stops.pending.get(&lead) == Some(&generation) {
                stops.pending.remove(&lead);
                stops.for_handover.remove(&lead);
            }
            Ok(())
        })
        .await
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_first_byte_waits_for_capacity_keeps_the_question_unsent() {
    use crate::{PromptAdmission, RuntimeGeneration, connection::Connection};
    use tokio::io::AsyncWriteExt;

    let lifecycle = Arc::new(HostLifecycle::default());
    let admission =
        ChatPromptAdmission::register(&lifecycle, "helper", Some("lead".into()), true, None, None)
            .unwrap();
    let (mut peer, mut io) = crate::scripted::pipes_with_input_capacity(2);
    io.stdin.write_all(b"0\n").await.unwrap();
    let (connection, _) =
        Connection::new(io, RuntimeGeneration(1), &ticketd_core::harnesses::CODEX);
    let write = connection.write_checked(
        || Ok(([b"1\n".to_vec()], ())),
        Some(PromptAdmission::Chat(admission)),
    );
    tokio::pin!(write);
    tokio::select! {
        biased;
        _ = &mut write => panic!("input pipe was full"),
        () = tokio::task::yield_now() => {}
    }
    lifecycle.advice_stops().mark("lead", true, false);
    assert_eq!(peer.written().await, 0);
    let outcome = write.await;
    assert_eq!(peer.try_written().await.unwrap(), None);
    assert!(matches!(
        outcome,
        Err(crate::connection::WriteFailure::Refused(
            crate::Refusal::UnknownRequest
        ))
    ));
}

#[tokio::test(start_paused = true)]
async fn a_hold_refuses_input_before_it_is_prepared_and_lets_a_prepared_one_out() {
    use crate::{PromptAdmission, RuntimeGeneration, connection::Connection};

    let lifecycle = Arc::new(HostLifecycle::default());
    let admission = || {
        ChatPromptAdmission::register(&lifecycle, "chat", None, false, None, None)
            .map(PromptAdmission::Chat)
    };
    let (mut peer, io) = crate::scripted::pipes_with_input_capacity(64);
    let (connection, _) =
        Connection::new(io, RuntimeGeneration(1), &ticketd_core::harnesses::CODEX);
    let hold = |mark: Option<&str>| {
        lifecycle
            .advice_stops()
            .set_hold("chat", mark.map(str::to_owned));
    };

    hold(Some("handover"));
    let mut prepared = false;
    let outcome = connection
        .write_checked(
            || {
                prepared = true;
                Ok(([b"1\n".to_vec()], ()))
            },
            admission(),
        )
        .await;
    assert!(matches!(
        outcome,
        Err(crate::connection::WriteFailure::Refused(
            crate::Refusal::Held
        ))
    ));
    assert!(!prepared);

    hold(None);
    let outcome = connection
        .write_checked(
            || {
                hold(Some("handover"));
                Ok(([b"2\n".to_vec()], ()))
            },
            admission(),
        )
        .await;
    assert!(outcome.is_ok());
    assert_eq!(
        peer.try_written().await.unwrap(),
        Some(serde_json::json!(2))
    );
}

#[test]
fn only_a_handover_s_own_first_write_passes_the_hold() {
    let lifecycle = Arc::new(HostLifecycle::default());
    lifecycle
        .advice_stops()
        .set_hold("chat", Some("handover".to_owned()));
    let admission = |handover: &str| {
        ChatPromptAdmission::register(&lifecycle, "chat", None, true, None, None)
            .unwrap()
            .for_handover(handover)
    };

    let other = admission("an-earlier-handover");
    assert!(matches!(other.check(), Err(crate::Refusal::Held)));

    // An adviser's message is watched by its lead before it is marked.
    let advisers =
        ChatPromptAdmission::register(&lifecycle, "chat", Some("lead".into()), true, None, None)
            .unwrap()
            .for_handover("handover");
    assert!(advisers.before_prepare().is_ok());

    let opening = admission("handover");
    assert!(opening.before_prepare().is_ok());
    assert!(opening.check().is_ok());
    // A later Steer in the same Turn reuses it.
    assert!(matches!(
        opening.before_prepare(),
        Err(crate::Refusal::Held)
    ));
}
