//! Holds a Chat for a change of who does its work. The saved record decides; the mark
//! in memory, under the Stop marks, is what a write checks at its own moment.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use ticketd_core::today::is_planning_claim;
use ticketd_core::{
    BeginHandover, ChatHandover, CodexAccount, ContinueHandover, Error, HandoverAccountBinding,
    HandoverDesktopAccess, HandoverPhase, HandoverTarget, HandoverTiming, HandoverWait,
    SendHandover, TakenBack, Workspace,
};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::conditions::ChatProblemKind;
use crate::host::WeakChatHost;
use crate::host::{HostLifecycle, is_refusal};
use crate::supervisor::{Command, OpeningRequest};
use crate::{ChatHost, HarnessTarget, HostError, Inspection, LoginState};

pub(crate) mod account;
mod recovery;
mod start;

use account::{AccountApprovals, AccountTarget, Observation};
use start::{AccountStartNotices, StartConfirmation};

/// How long a destination has to report whether it is signed in.
const SIGN_IN_CHECK_LIMIT: Duration = Duration::from_secs(10);

/// The longest pause before a step that failed is tried again.
const LONGEST_RETRY_PAUSE: Duration = Duration::from_secs(30);

/// What a person calls the one who takes over.
pub(crate) fn destination_name(to: &HandoverTarget) -> String {
    to.agent_name.clone().unwrap_or_else(|| {
        ticketd_core::harnesses::descriptor(&to.harness)
            .map_or_else(|| to.harness.clone(), |harness| harness.name.to_owned())
    })
}

/// The answer to whether a held Chat's last work has ended. Nothing outstanding is the
/// proof, and it is then saved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    pub outstanding: Vec<OutstandingWork>,
    /// A Turn that ended without a recorded result, for the review to say so.
    pub lost_turn: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutstandingKind {
    Turn,
    SubAgent,
    BackgroundTask,
    /// A message nothing says was received or not.
    Message,
    /// A change being sent to a service.
    ServiceChange,
    /// What was observed is still being saved.
    Saving,
    /// The program's exit is not confirmed.
    Program,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutstandingWork {
    pub id: String,
    pub kind: OutstandingKind,
    /// What the person already sees for it.
    pub title: String,
    /// The Harness can be asked to stop this one.
    pub stoppable: bool,
    pub stopping: bool,
}

pub(crate) fn planning_outstanding() -> OutstandingWork {
    OutstandingWork {
        id: "planning".to_owned(),
        kind: OutstandingKind::Saving,
        title: "Today planning is still finishing".to_owned(),
        stoppable: false,
        stopping: false,
    }
}

/// Why a message waits, and the words for it where the window has none.
type Reason = (HandoverWait, Option<String>);

/// One change of the hold at a time per Chat.
#[derive(Default)]
pub(crate) struct HandoverTurns(Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>);

impl HandoverTurns {
    pub(crate) async fn take(&self, chat_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(chat_id.to_owned())
            .or_default()
            .clone();
        turn.lock_owned().await
    }
}

type TerminalAccessSource = dyn Fn() -> HandoverDesktopAccess + Send + Sync;

/// Chats whose handover may be able to take its next step. A supervisor can't release
/// or replace itself, so it says so here and the host looks. The saved record decides
/// what happens, so a signal too many or too few in order never matters.
pub(crate) struct HandoverSignals {
    send: mpsc::UnboundedSender<String>,
    receive: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
    /// Why a destination's message was never tried, by handover, until it is saved.
    reasons: Mutex<HashMap<String, Reason>>,
    accounts: AccountApprovals,
    account_notices: AccountStartNotices,
    terminal_access: OnceLock<Box<TerminalAccessSource>>,
    /// Chats given back whose supervisor still belongs to the destination.
    stale: Mutex<HashSet<String>>,
    /// The handover, by Chat, that a Stop of the person found waiting.
    stopped: Mutex<HashMap<String, Arc<str>>>,
}

impl Default for HandoverSignals {
    fn default() -> Self {
        let (send, receive) = mpsc::unbounded_channel();
        Self {
            send,
            receive: Mutex::new(Some(receive)),
            reasons: Mutex::default(),
            accounts: AccountApprovals::default(),
            account_notices: AccountStartNotices::default(),
            terminal_access: OnceLock::new(),
            stale: Mutex::default(),
            stopped: Mutex::default(),
        }
    }
}

impl HandoverSignals {
    pub(crate) fn look_at(&self, chat_id: &str) {
        // The loop only ends with the host, and then nothing is left to move.
        let _ = self.send.send(chat_id.to_owned());
    }

    /// The destination's message will not be tried. The first reason stands.
    pub(crate) fn never_sent(
        &self,
        chat_id: &str,
        handover_id: &str,
        why: HandoverWait,
        sentence: Option<String>,
    ) {
        self.reasons
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(handover_id.to_owned())
            .or_insert((why, sentence));
        self.look_at(chat_id);
    }

    fn reason(&self, handover_id: &str) -> Option<Reason> {
        self.reasons
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(handover_id)
            .cloned()
    }

    fn forget_reason(&self, handover_id: &str) {
        self.reasons
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(handover_id);
    }

    /// The person stopped the Chat while this handover waited to be sent.
    pub(crate) fn person_stopped(&self, chat_id: &str, handover_id: &str) {
        self.stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(chat_id.to_owned(), Arc::from(handover_id));
    }

    fn noted_stop(&self, chat_id: &str) -> Option<Arc<str>> {
        self.stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(chat_id)
            .cloned()
    }

    fn forget_stop(&self, chat_id: &str, marked: &Arc<str>) {
        let mut stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        // A Stop pressed during a save is a different decision, even for the same row.
        if stopped
            .get(chat_id)
            .is_some_and(|current| Arc::ptr_eq(current, marked))
        {
            stopped.remove(chat_id);
        }
    }

    pub(crate) fn discard_stop(&self, chat_id: &str) {
        self.stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(chat_id);
    }

    pub(crate) fn stale(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.stale.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HostLifecycle {
    /// Replaces every mark with what this Workspace has saved.
    pub(crate) fn load_holds(&self, workspace: &mut Workspace) -> Result<(), Error> {
        // What was still waiting when ticketd closed needs the person's click.
        workspace.reopen_chat_handovers()?;
        let open = workspace.open_chat_handovers()?;
        // No supervisor outlives what made the marks be read again.
        self.handovers.stale().clear();
        self.handovers.accounts.clear();
        self.handovers.account_notices.clear();
        for handover in &open {
            self.handovers.look_at(&handover.chat_id);
        }
        self.advice_stops().replace_holds(
            open.into_iter()
                .map(|handover| (handover.chat_id, handover.id)),
        );
        Ok(())
    }
}

/// A process-local identity shown in the destination preview.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct HandoverAccountReview {
    pub harness: String,
    pub identity: String,
}

impl std::fmt::Debug for HandoverAccountReview {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HandoverAccountReview")
            .finish_non_exhaustive()
    }
}

struct SendDestination {
    harness: String,
    account: Option<Observation>,
}

impl ChatHost {
    /// Saves the message with the hold: from here nothing starts or feeds a Turn in
    /// the Chat, and the host sends it once the work there has ended. The caller going
    /// away does not stop it half way.
    pub async fn send_handover(&self, request: SendHandover) -> Result<ChatHandover, HostError> {
        self.send_handover_with_account_review(request, None).await
    }

    pub async fn send_handover_with_account_review(
        &self,
        request: SendHandover,
        account_review: Option<HandoverAccountReview>,
    ) -> Result<ChatHandover, HostError> {
        self.serving()?;
        let host = self.clone();
        tokio::spawn(async move {
            let chat = request.begin.chat_id.clone();
            let _turn = host.handover_turns().take(&chat).await;
            if host
                .settings(&chat)
                .is_some_and(|owner| !is_planning_claim(&owner.settings.run_id))
            {
                let (id, to) = (chat.clone(), request.begin.to.clone());
                let refusal = host
                    .route_io(move |host| Ok(host.workspace()?.chat_handover_blocker(&id, &to)?))
                    .await?;
                return Err(Error::Chat(refusal.map_or_else(
                    || "An Automation is running this Chat. Stop it before you hand off.".into(),
                    |refusal| refusal.message,
                ))
                .into());
            }
            // Before the save, so nothing slips out while it is on its way.
            host.advice_stops()
                .hold_unless_held(&chat, &request.begin.request_id);
            let saved = match host
                .destination_before_send(&request.begin, account_review)
                .await
            {
                Ok(destination) => {
                    let (harness, account) = destination.map_or((None, None), |destination| {
                        (Some(destination.harness), destination.account)
                    });
                    let binding = account
                        .as_ref()
                        .and_then(|observed| observed.binding.clone());
                    let saved = host
                        .route_io(move |host| {
                            let mut workspace = host.workspace()?;
                            match workspace.send_chat_handover_with_account_binding(
                                &request,
                                harness.as_deref(),
                                binding.as_ref(),
                            ) {
                                Err(Error::HandoverWaits {
                                    why: HandoverWait::Changed,
                                    ..
                                }) => Err(HostError::HandoverAccountChanged),
                                saved => Ok(saved?),
                            }
                        })
                        .await;
                    if let (Ok((saved, true)), Some(account)) = (&saved, account) {
                        host.inner_lifecycle()
                            .handovers
                            .accounts
                            .remember(&chat, &saved.id, account);
                    }
                    saved.map(|(saved, _)| saved)
                }
                Err(error) => Err(error),
            };
            host.sync_hold(&chat).await;
            host.tell_supervisor(&chat).await;
            if let Ok(saved) = &saved
                && saved.timing == HandoverTiming::Stop
                && saved.phase == HandoverPhase::Waiting
            {
                host.stop_to_hand_over(&chat).await;
            }
            // The row is answered at once; its first step follows.
            host.start_handover_loop();
            host.inner_lifecycle().handovers.look_at(&chat);
            saved
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    async fn destination_before_send(
        &self,
        begin: &BeginHandover,
        account_review: Option<HandoverAccountReview>,
    ) -> Result<Option<SendDestination>, HostError> {
        let begin = begin.clone();
        let destination = self
            .route_io(move |host| {
                let workspace = host.workspace()?;
                if workspace.chat_handover_requested(&begin.request_id)? {
                    return Ok(None);
                }
                let chat = workspace.chat(&begin.chat_id)?;
                let harness = workspace.chat_handover_destination_harness(&chat, &begin.to)?;
                let target = if begin.to.agent_id.is_none() && chat.harness == harness {
                    None
                } else {
                    AccountTarget::for_destination(&chat, &harness, begin.to.account_id.as_deref())
                };
                Ok(Some((harness, target)))
            })
            .await?;
        let Some((harness, target)) = destination else {
            return Ok(None);
        };
        let account = match target {
            Some(target) => Some(
                self.observe_handover_account(target, uuid::Uuid::new_v4())
                    .await,
            ),
            None => None,
        };
        if let Some(review) = account_review
            && (review.harness != harness
                || !account
                    .as_ref()
                    .is_some_and(|account| account.matches_preview(&review.identity)))
        {
            return Err(HostError::HandoverAccountChanged);
        }
        Ok(Some(SendDestination { harness, account }))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) async fn approve_handover_fixture_account(
        &self,
        handover: &ChatHandover,
    ) -> Result<Option<HandoverAccountBinding>, HostError> {
        let row = handover.clone();
        let target = self
            .route_io(move |host| {
                let workspace = host.workspace()?;
                let chat = workspace.chat(&row.chat_id)?;
                Ok(AccountTarget::for_destination(
                    &chat,
                    &row.to.harness,
                    row.to.account_id.as_deref(),
                ))
            })
            .await?;
        let Some(target) = target else {
            return Ok(None);
        };
        let account = self
            .observe_handover_account(target, uuid::Uuid::new_v4())
            .await;
        let binding = account.binding.clone();
        self.inner_lifecycle().handovers.accounts.remember(
            &handover.chat_id,
            &handover.id,
            account,
        );
        Ok(binding)
    }

    /// Runs a change to one handover in its Chat's turn, in a task the caller can't
    /// drop, and has the step look again.
    async fn change_handover<T: Send + 'static>(
        &self,
        id: &str,
        reapprove_sign_in: Option<StartConfirmation<T>>,
        change: impl FnOnce(&mut Workspace, &str, Option<&HandoverAccountBinding>) -> Result<T, Error>
        + Send
        + 'static,
    ) -> Result<T, HostError> {
        self.serving()?;
        self.start_handover_loop();
        let host = self.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            let lookup = id.clone();
            let chat = host
                .route_io(move |host| Ok(host.workspace()?.chat_handover(&lookup)?.chat_id))
                .await?;
            let _turn = host.handover_turns().take(&chat).await;
            host.replace_stale(&chat).await?;
            if reapprove_sign_in.is_some() {
                host.check_account_for_start(&id).await?;
            }
            let account = if let Some(start) = &reapprove_sign_in
                && let Some((target, needs_identity)) = host.account_to_reapprove(&id).await?
            {
                let account = host
                    .observe_handover_account(target, uuid::Uuid::new_v4())
                    .await;
                (host
                    .confirm_account_notice(&chat, &id, target, start.revision.as_deref(), &account)
                    .await?
                    && account.may_confirm(target, needs_identity))
                .then_some(account)
            } else {
                None
            };
            let lookup = id.clone();
            let binding = account.as_ref().and_then(|account| account.binding.clone());
            let changed = host
                .route_io(move |host| {
                    Ok(change(&mut *host.workspace()?, &lookup, binding.as_ref())?)
                })
                .await;
            if let (Ok(outcome), Some(account), Some(start)) =
                (&changed, account, reapprove_sign_in)
                && (start.did_start)(outcome)
            {
                host.inner_lifecycle()
                    .handovers
                    .accounts
                    .remember(&chat, &id, account);
            }
            host.sync_hold(&chat).await;
            host.tell_supervisor(&chat).await;
            // A row that could not be read back is read again.
            host.inner_lifecycle().handovers.look_at(&chat);
            changed
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    async fn account_to_reapprove(
        &self,
        id: &str,
    ) -> Result<Option<(AccountTarget, bool)>, HostError> {
        let id = id.to_owned();
        self.route_io(move |host| {
            let workspace = host.workspace()?;
            let handover = workspace.chat_handover(&id)?;
            if !matches!(
                handover.phase,
                HandoverPhase::Waiting | HandoverPhase::Review
            ) {
                return Ok(None);
            }
            let chat = workspace.chat(&handover.chat_id)?;
            let Some(target) = AccountTarget::for_destination(
                &chat,
                &handover.to.harness,
                handover.to.account_id.as_deref(),
            ) else {
                return Ok(None);
            };
            if handover.waits == Some(HandoverWait::AccountReview) {
                return Ok(None);
            }
            let changed = handover.refusal.as_deref().is_some_and(|reason| {
                reason == target.changed_reason()
                    || (target == AccountTarget::ClaudeCode
                        && reason == account::CLAUDE_ACCOUNT_CHANGED)
            });
            let accounts = &host.inner_lifecycle().handovers.accounts;
            if ticketd_core::handover_has_broader_permission(&handover.to)
                || !accounts.contains(&handover.chat_id, &id)
            {
                // The preflight checked the original approval. A second probe
                // may disagree; keep the saved proof for the dispatch check.
                return Ok(None);
            }
            if !changed && handover.waits != Some(HandoverWait::SignIn) {
                // A Start for a stopped Turn or moved folder agrees to that remedy.
                // A different login must be disclosed before it can be approved.
                return Ok(None);
            }
            Ok(Some((
                target,
                changed || accounts.has_identity(&handover.chat_id, &id),
            )))
        })
        .await
    }

    /// The person's click on a waiting message. Clicking twice sends once.
    pub async fn start_handover(&self, id: &str) -> Result<ChatHandover, HostError> {
        self.start_handover_with_access(id, None, HandoverDesktopAccess::default())
            .await
    }

    pub async fn start_handover_with_access(
        &self,
        id: &str,
        expected_revision: Option<String>,
        desktop_access: HandoverDesktopAccess,
    ) -> Result<ChatHandover, HostError> {
        let host = self.clone();
        let confirmation = StartConfirmation {
            revision: expected_revision.clone(),
            did_start: |(_, started): &(ChatHandover, bool)| *started,
        };
        self.change_handover(id, Some(confirmation), move |workspace, id, binding| {
            let chat = workspace.chat_handover(id)?.chat_id;
            let signals = &host.inner_lifecycle().handovers;
            let stopped = signals.noted_stop(&chat);
            let (handover, started) = workspace.start_chat_handover_with_binding(
                id,
                expected_revision.as_deref(),
                desktop_access,
                binding,
            )?;
            if started {
                signals.account_notices.forget(&chat);
                if let Some(stopped) = stopped.filter(|stop| {
                    stop.as_ref() == handover.id || stop.as_ref() == handover.request_id
                }) {
                    signals.forget_stop(&chat, &stopped);
                }
            }
            Ok((handover, started))
        })
        .await
        .map(|(handover, _)| handover)
    }

    /// Cancels a handover that has not been sent and returns its message.
    pub async fn take_back_handover(&self, id: &str) -> Result<TakenBack, HostError> {
        self.change_handover(id, None, |workspace, id, _| {
            workspace.take_back_chat_handover(id)
        })
        .await
    }

    /// Stops the outgoing Turn instead of waiting for it to end.
    pub async fn take_over_now(&self, id: &str) -> Result<ChatHandover, HostError> {
        self.serving()?;
        self.start_handover_loop();
        let host = self.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            let lookup = id.clone();
            let chat = host
                .route_io(move |host| Ok(host.workspace()?.chat_handover(&lookup)?.chat_id))
                .await?;
            let _turn = host.handover_turns().take(&chat).await;
            let signals = &host.inner_lifecycle().handovers;
            let stopped = signals.noted_stop(&chat);
            let taken = host
                .route_io(move |host| Ok(host.workspace()?.take_over_chat_now(&id)?))
                .await;
            host.tell_supervisor(&chat).await;
            if let Ok(taken) = &taken
                && taken.phase == HandoverPhase::Waiting
            {
                if let Some(stopped) = stopped
                    .filter(|stop| stop.as_ref() == taken.id || stop.as_ref() == taken.request_id)
                {
                    signals.forget_stop(&chat, &stopped);
                }
                host.stop_to_hand_over(&chat).await;
            }
            host.inner_lifecycle().handovers.look_at(&chat);
            taken
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    /// Stop and review: what the person's Stop does, advisers and withdrawn questions
    /// included, without closing a program that has more to end. What it could not
    /// stop is what the handover then waits for.
    async fn stop_to_hand_over(&self, chat_id: &str) {
        let stop = self.ask(chat_id, Command::StopForHandover);
        if self.stop_marked(chat_id, stop, true).await.is_err() {
            tracing::warn!("a handoff could not stop everything it asked to");
        }
    }

    /// Asks whether the held Chat's program and everything it started have ended, and
    /// closes the program when nothing is left for it to do. It works on whichever
    /// program the Chat names now, and can be asked again.
    pub async fn release(&self, chat_id: &str) -> Result<Release, HostError> {
        self.serving()?;
        let _turn = self.handover_turns().take(chat_id).await;
        self.release_handover_source(chat_id).await
    }

    async fn release_handover_source(&self, chat_id: &str) -> Result<Release, HostError> {
        // Today owns the unattended supervisor until its planning Turn and cleanup
        // finish. A command sent to that supervisor could race its shutdown.
        if self
            .settings(chat_id)
            .is_some_and(|owner| is_planning_claim(&owner.settings.run_id))
        {
            return Ok(Release {
                outstanding: vec![planning_outstanding()],
                lost_turn: None,
            });
        }
        self.ask(chat_id, Command::Release).await
    }

    /// The last step, once the work has ended and nothing says to wait: checks that the
    /// destination can take the message, claims it and opens the destination. The
    /// caller holds the Chat's handover turn; `stop_epoch` is from before its step.
    async fn send_saved(&self, handover: &ChatHandover, stop_epoch: u64) -> Result<(), HostError> {
        let chat_id = handover.chat_id.as_str();
        let id = handover.id.clone();
        let (request, chat, binding, has_message) = {
            let (id, chat_id) = (id.clone(), chat_id.to_owned());
            self.route_io(move |host| {
                let core = host.workspace()?;
                let request = core.chat_handover_to_claim(&id)?;
                let has_message = if let Some(request) = &request {
                    !request.text.trim().is_empty() || !core.chat_handover_files(&id)?.is_empty()
                } else {
                    false
                };
                Ok((
                    request,
                    core.chat(&chat_id)?,
                    core.chat_handover_account_binding(&id)?,
                    has_message,
                ))
            })
            .await?
        };
        let Some(mut request) = request else {
            return Ok(());
        };
        if self.is_unattended(chat_id) {
            return self
                .wait_for_person(
                    chat_id,
                    &id,
                    HandoverWait::Refused,
                    Some("An Automation is running this Chat. Stop it before you hand off."),
                )
                .await;
        }
        let checked = chat.clone();
        if !self
            .route_io(move |host| {
                Ok(host
                    .workspace()?
                    .chat_execution_folder_available(&checked)?)
            })
            .await?
        {
            return self
                .wait_for_person(chat_id, &id, HandoverWait::Folder, None)
                .await;
        }
        let approved_account = if !has_message {
            None
        } else if let Some(target) = AccountTarget::for_destination(
            &chat,
            &handover.to.harness,
            handover.to.account_id.as_deref(),
        ) {
            let nonce = binding
                .as_ref()
                .map_or_else(uuid::Uuid::new_v4, |saved| saved.nonce);
            let current = self.observe_handover_account(target, nonce).await;
            if target == AccountTarget::ClaudeCode
                && current.login() == LoginState::Unknown
                && let Some(problem) = self
                    .destination_problem(&chat, handover, request.account.as_ref())
                    .await
            {
                return self
                    .wait_for_person(chat_id, &id, HandoverWait::SignIn, Some(&problem))
                    .await;
            }
            match self.inner_lifecycle().handovers.accounts.check(
                chat_id,
                &id,
                target,
                &current,
                binding.as_ref(),
            ) {
                Ok(approved) => approved,
                Err((why, sentence)) => {
                    if ticketd_core::handover_has_broader_permission(&handover.to) {
                        return self.require_account_review(handover, target).await;
                    }
                    return self
                        .wait_for_account(chat_id, &id, why, sentence.as_deref(), current)
                        .await;
                }
            }
        } else {
            if let Some(problem) = self
                .destination_problem(&chat, handover, request.account.as_ref())
                .await
            {
                return self
                    .wait_for_person(chat_id, &id, HandoverWait::SignIn, Some(&problem))
                    .await;
            }
            None
        };
        // Refused before anything is written, when the source's can't be replaced.
        match self.ask(chat_id, Command::Replaceable).await {
            // Nothing would look again by itself once what stands in the way is gone.
            Err(HostError::Core(error)) if is_refusal(&error) => {
                let message = error.to_string();
                return self
                    .wait_for_person(chat_id, &id, HandoverWait::Refused, Some(&message))
                    .await;
            }
            replaceable => replaceable?,
        }
        request.request_id = uuid::Uuid::new_v4().to_string();
        match self
            .claim_and_open(chat_id, request, stop_epoch, approved_account)
            .await
        {
            Err(HostError::Core(Error::HandoverWaits { why, message })) => {
                let sentence = matches!(
                    why,
                    HandoverWait::Changed | HandoverWait::Gone | HandoverWait::Refused
                )
                .then_some(message.as_str());
                self.wait_for_person(chat_id, &id, why, sentence).await
            }
            Err(HostError::Core(error)) if is_refusal(&error) => {
                let message = error.to_string();
                self.wait_for_person(chat_id, &id, HandoverWait::Refused, Some(&message))
                    .await
            }
            claimed => claimed,
        }
    }

    /// Saves why the message waits.
    async fn wait_for_person(
        &self,
        chat_id: &str,
        handover_id: &str,
        why: HandoverWait,
        sentence: Option<&str>,
    ) -> Result<(), HostError> {
        let (id, sentence) = (handover_id.to_owned(), sentence.map(str::to_owned));
        self.route_io(move |host| {
            Ok(host
                .workspace()?
                .hold_chat_handover(&id, why, sentence.as_deref())?)
        })
        .await?;
        self.tell_supervisor(chat_id).await;
        Ok(())
    }

    /// Why the destination can't take a message, when it says so itself. Programs
    /// accept a message while signed out and fail only afterwards, so they are asked
    /// first. The Chat's own Harness and sign-in are already at work.
    async fn destination_problem(
        &self,
        chat: &ticketd_core::Chat,
        handover: &ChatHandover,
        account: Option<&CodexAccount>,
    ) -> Option<String> {
        let own = chat.codex_account.as_ref().map(|account| account.id);
        let wanted = account.map(|account| account.id).or_else(|| {
            let picked = handover.to.account_id.as_deref()?;
            uuid::Uuid::parse_str(picked).ok()
        });
        if handover.to.harness == handover.from.harness && (wanted.is_none() || wanted == own) {
            return None;
        }
        let adapter = self.adapter(&handover.to.harness)?;
        let target = HarnessTarget {
            harness_id: adapter.harness().key.as_str(),
            profile_id: wanted,
        };
        let found = tokio::time::timeout(SIGN_IN_CHECK_LIMIT, adapter.inspect_target(target))
            .await
            .ok()?;
        let problem = match found {
            Inspection::Installed {
                login: LoginState::SignedOut,
                ..
            } => ChatProblemKind::NotSignedIn,
            Inspection::NotInstalled => ChatProblemKind::NotInstalled,
            _ => return None,
        };
        Some(problem.title(adapter.harness().name, false))
    }

    /// Installs the desktop's live metadata reader before any handoffs are sent.
    pub fn set_handover_terminal_source(
        &self,
        source: impl Fn() -> HandoverDesktopAccess + Send + Sync + 'static,
    ) {
        let _ = self
            .inner_lifecycle()
            .handovers
            .terminal_access
            .set(Box::new(source));
    }

    async fn claim_and_open(
        &self,
        chat_id: &str,
        request: ContinueHandover,
        stop_epoch: u64,
        approved_account: Option<account::OpeningAccount>,
    ) -> Result<(), HostError> {
        let chat = chat_id.to_owned();
        let claimed = self
            .route_io(move |host| {
                let access = host
                    .inner_lifecycle()
                    .handovers
                    .terminal_access
                    .get()
                    .map(|source| source());
                // A Stop since the step began wins over the claim.
                if host.advice_stops().epoch(&chat) != stop_epoch
                    || host.inner_lifecycle().handovers.noted_stop(&chat).is_some()
                {
                    return Err(Error::HandoverWaits {
                        why: HandoverWait::Stopped,
                        message: String::new(),
                    }
                    .into());
                }
                let mut workspace = host.workspace()?;
                match workspace.claim_chat_handover_with_access(&request, access.as_ref()) {
                    Err(Error::HandoverWaits {
                        why: HandoverWait::Changed,
                        message,
                    }) if access.is_some() => {
                        // Bind the notice to what this claim actually observed.
                        workspace.hold_chat_handover_with_access(
                            &request.handover_id,
                            HandoverWait::Changed,
                            Some(&message),
                            access.as_ref(),
                        )?;
                        Ok(None)
                    }
                    result => Ok(Some(result?)),
                }
            })
            .await?;
        let Some(claimed) = claimed else {
            self.tell_supervisor(chat_id).await;
            return Ok(());
        };
        let Some(message_id) = claimed.message_id.clone() else {
            return Ok(());
        };
        if claimed.phase != HandoverPhase::Starting {
            return Ok(());
        }
        // A reason left from an earlier try is not this one's.
        self.inner_lifecycle().handovers.forget_reason(&claimed.id);
        let opening = OpeningRequest {
            handover_id: claimed.id.clone(),
            message_id,
            to: claimed.to.clone(),
            stop_epoch,
            approved_account,
        };
        let started = match self.replace_supervisor(chat_id).await {
            Ok(fresh) => {
                Self::ask_sender(fresh, |reply| {
                    Command::SendOpening(Box::new(opening), reply)
                })
                .await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = started {
            // The row says it, and the next step gives the Chat back. A Stop that
            // overtook the request is why it failed.
            let (why, sentence) = if self.advice_stops().epoch(chat_id) == stop_epoch {
                let name = destination_name(&claimed.to);
                (
                    HandoverWait::Refused,
                    Some(format!("{name} couldn't start: {error}")),
                )
            } else {
                (HandoverWait::Stopped, None)
            };
            self.inner_lifecycle()
                .handovers
                .never_sent(chat_id, &claimed.id, why, sentence);
        }
        Ok(())
    }

    /// Looks again at what the Chat's handover waits for and takes the next step once
    /// nothing is left. It is the only thing that moves a handover forward, and it is
    /// safe to repeat at any time.
    pub async fn check_handover(&self, chat_id: &str) -> Result<Release, HostError> {
        self.serving()?;
        let host = self.clone();
        let chat = chat_id.to_owned();
        tokio::spawn(async move {
            let _turn = host.handover_turns().take(&chat).await;
            host.step_handover(&chat).await
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    /// One step from the saved row. The caller holds the Chat's handover turn.
    async fn step_handover(&self, chat_id: &str) -> Result<Release, HostError> {
        // Any Stop from here on keeps the message unsent.
        let stop_epoch = self.advice_stops().epoch(chat_id);
        self.replace_stale(chat_id).await?;
        self.mark_stopped(chat_id).await?;
        let chat = chat_id.to_owned();
        let open = self
            .route_io(move |host| Ok(host.workspace()?.open_chat_handover(&chat)?))
            .await?;
        // The mark follows the row just read, whatever an earlier read left.
        self.advice_stops()
            .set_hold(chat_id, open.as_ref().map(|handover| handover.id.clone()));
        let Some(handover) = open else {
            self.tell_supervisor(chat_id).await;
            return Ok(Release::default());
        };
        match handover.phase {
            // A message that already waits for the person in review is left alone.
            HandoverPhase::Review if handover.waits.is_some() => Ok(Release::default()),
            HandoverPhase::Waiting | HandoverPhase::Review => {
                let found = self.release_handover_source(chat_id).await?;
                if found.outstanding.is_empty() {
                    self.send_saved(&handover, stop_epoch).await?;
                }
                Ok(found)
            }
            // An opening still under way is listed, and then nothing is closed.
            HandoverPhase::Starting => {
                self.keep_reason(&handover.id).await?;
                let found = self.ask(chat_id, Command::Release).await?;
                if found.outstanding.is_empty() {
                    self.give_chat_back(&handover).await?;
                }
                Ok(found)
            }
            HandoverPhase::Sending | HandoverPhase::Unknown => {
                self.step_unconfirmed(&handover).await
            }
            _ => Ok(Release::default()),
        }
    }

    async fn keep_reason(&self, handover_id: &str) -> Result<(), HostError> {
        let Some((why, sentence)) = self.inner_lifecycle().handovers.reason(handover_id) else {
            return Ok(());
        };
        let id = handover_id.to_owned();
        self.route_io(move |host| {
            Ok(host
                .workspace()?
                .hold_chat_handover(&id, why, sentence.as_deref())?)
        })
        .await?;
        self.inner_lifecycle().handovers.forget_reason(handover_id);
        Ok(())
    }

    /// The destination has no program left and was never given the message: the source
    /// has the Chat again, under a supervisor of its own, and the message waits.
    async fn give_chat_back(&self, handover: &ChatHandover) -> Result<(), HostError> {
        let id = handover.id.clone();
        // Read again: the opening may have ended since the step began.
        let (why, sentence) = self
            .inner_lifecycle()
            .handovers
            .reason(&handover.id)
            .unwrap_or((HandoverWait::Reopened, None));
        self.route_io(move |host| {
            Ok(host
                .workspace()?
                .return_chat_handover(&id, why, sentence.as_deref())?)
        })
        .await?;
        self.inner_lifecycle().handovers.forget_reason(&handover.id);
        self.inner_lifecycle()
            .handovers
            .stale()
            .insert(handover.chat_id.clone());
        self.replace_given_back(&handover.chat_id).await?;
        self.sync_hold(&handover.chat_id).await;
        self.tell_supervisor(&handover.chat_id).await;
        Ok(())
    }

    /// The Chat's supervisor still belongs to the other side: replaces it, and has the
    /// step try again when that fails.
    pub(crate) async fn replace_after_give_back(&self, chat_id: &str) {
        self.inner_lifecycle()
            .handovers
            .stale()
            .insert(chat_id.to_owned());
        if self.replace_given_back(chat_id).await.is_err() {
            tracing::warn!("a Chat's supervisor could not be replaced yet");
            self.inner_lifecycle().handovers.look_at(chat_id);
        }
    }

    /// Nothing moves a Chat whose supervisor may still belong to the other side.
    async fn replace_stale(&self, chat_id: &str) -> Result<(), HostError> {
        if self.inner_lifecycle().handovers.stale().contains(chat_id) {
            self.replace_given_back(chat_id).await?;
        }
        Ok(())
    }

    async fn replace_given_back(&self, chat_id: &str) -> Result<(), HostError> {
        // Not a refusal: a supervisor that is busy now is asked again.
        self.replace_supervisor(chat_id)
            .await
            .map_err(|_| HostError::Working)?;
        Ok(())
    }

    /// Looks at every pending handover, as after a start.
    pub(crate) fn check_open_handovers(&self) {
        let open = self
            .workspace()
            .and_then(|core| Ok(core.open_chat_handovers()?));
        match open {
            Ok(open) => {
                for handover in open {
                    self.inner_lifecycle().handovers.look_at(&handover.chat_id);
                }
            }
            Err(_) => tracing::warn!("could not read pending handoffs"),
        }
    }

    /// Starts, once, the task that acts on signals. It needs a runtime, so whoever
    /// first has one starts it; what was signalled before waits in the channel.
    pub(crate) fn start_handover_loop(&self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let receive = self
            .inner_lifecycle()
            .handovers
            .receive
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(mut receive) = receive else {
            return;
        };
        let host = self.downgrade();
        runtime.spawn(async move {
            // One loop per Chat: newer news replaces an older one that only waits. A
            // step runs in a task of its own, so this cuts nothing in half.
            let mut looking = HashMap::<String, AbortHandle>::new();
            while let Some(chat) = receive.recv().await {
                if host.upgrade().is_none() {
                    return;
                }
                let task = tokio::spawn(step_until_answered(host.clone(), chat.clone()));
                if let Some(older) = looking.insert(chat, task.abort_handle()) {
                    older.abort();
                }
            }
        });
    }

    /// Stops one thing the outgoing side has not finished, named by the ID its
    /// release listed, and answers with what is left. The handover goes on; something
    /// already gone is no error.
    pub async fn stop_handover_work(
        &self,
        chat_id: &str,
        work_id: &str,
    ) -> Result<Release, HostError> {
        self.serving()?;
        let _turn = self.handover_turns().take(chat_id).await;
        let work_id = work_id.to_owned();
        let left = self
            .ask(chat_id, |reply| Command::StopHandoverWork {
                work_id,
                reply,
            })
            .await;
        self.inner_lifecycle().handovers.look_at(chat_id);
        left
    }

    /// The person's Stop of a Chat whose message waits: it now waits for their click,
    /// the Queue stays paused and no restart comes back.
    pub(crate) async fn cancel_stopped_handover(&self, chat_id: &str) {
        if self
            .inner_lifecycle()
            .handovers
            .noted_stop(chat_id)
            .is_none()
        {
            return;
        }
        let _turn = self.handover_turns().take(chat_id).await;
        // On a storage error the step retries with the same mark still in memory.
        let _ = self.mark_stopped(chat_id).await;
        self.sync_hold(chat_id).await;
        self.tell_supervisor(chat_id).await;
        self.inner_lifecycle().handovers.look_at(chat_id);
    }

    /// Saves a noted Stop on the row. The caller holds the Chat's handover turn.
    async fn mark_stopped(&self, chat_id: &str) -> Result<(), HostError> {
        let signals = &self.inner_lifecycle().handovers;
        let Some(marked) = signals.noted_stop(chat_id) else {
            return Ok(());
        };
        let chat = chat_id.to_owned();
        let found = Arc::clone(&marked);
        self.route_io(move |host| {
            let mut workspace = host.workspace()?;
            if let Some(row) = workspace.open_chat_handover(&chat)?
                && (found.as_ref() == row.id || found.as_ref() == row.request_id)
            {
                // A Stop can see the request ID of a hold that was still being saved.
                workspace.hold_chat_handover(&row.id, HandoverWait::Stopped, None)?;
            }
            Ok(())
        })
        .await?;
        signals.forget_stop(chat_id, &marked);
        Ok(())
    }

    /// Releases the hold. The Queue stays paused.
    pub async fn cancel_handover(&self, id: &str) -> Result<ChatHandover, HostError> {
        self.change_handover(id, None, |workspace, id, _| {
            workspace.cancel_chat_handover(id)
        })
        .await
    }

    /// Whether a handover holds this Chat, by its saved row. A read that fails says it
    /// does, as the mark would.
    pub(crate) async fn has_open_handover(&self, chat_id: &str) -> bool {
        let chat = chat_id.to_owned();
        let open = self
            .route_io(move |host| Ok(host.workspace()?.open_chat_handover(&chat)?))
            .await;
        match open {
            Ok(open) => open.is_some(),
            Err(_) => self.advice_stops().held(chat_id).is_some(),
        }
    }

    /// Sets the Chat's mark from its saved row, and says whether that changed it. A
    /// row that can't be read keeps the mark.
    pub(crate) async fn sync_hold(&self, chat_id: &str) -> bool {
        let chat = chat_id.to_owned();
        self.route_io(move |host| {
            let open = host.workspace()?.open_chat_handover(&chat)?;
            let signals = &host.inner_lifecycle().handovers;
            signals
                .accounts
                .retain(&chat, open.as_ref().map(|handover| handover.id.as_str()));
            if open.is_none() {
                signals.account_notices.forget(&chat);
            }
            Ok(host
                .advice_stops()
                .set_hold(&chat, open.map(|handover| handover.id)))
        })
        .await
        .unwrap_or_else(|_| {
            tracing::warn!("could not read a Chat's handoff; keeping its hold");
            false
        })
    }
}

/// Takes the Chat's next step, and takes it again after a failure that may pass, or
/// while all it waits for can end without any news. The pauses keep no host alive.
async fn step_until_answered(host: WeakChatHost, chat_id: String) {
    let mut pause = Duration::from_secs(1);
    loop {
        let Some(strong) = host.upgrade() else {
            return;
        };
        let step = strong.check_handover(&chat_id).await;
        drop(strong);
        match step {
            Ok(left) if ends_unsaid(&left) => {}
            Ok(_) | Err(HostError::Quitting | HostError::Restoring) => return,
            Err(HostError::Core(error)) if is_refusal(&error) => return,
            Err(_) => tracing::debug!("a handoff could not take its next step"),
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(LONGEST_RETRY_PAUSE);
    }
}

/// Whether everything still waited for can end elsewhere: a message set aside, a
/// service change, a late start, a program closed later. The end of a Turn, a
/// sub-agent or a background task is news by itself.
fn ends_unsaid(left: &Release) -> bool {
    !left.outstanding.is_empty()
        && left.outstanding.iter().all(|work| {
            matches!(
                work.kind,
                OutstandingKind::Message
                    | OutstandingKind::ServiceChange
                    | OutstandingKind::Saving
                    | OutstandingKind::Program
            )
        })
}
