//! Authority for app commands is issued and revoked with the Harness process.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use thiserror::Error;
use ticketd_core::app_channel::{AppCaller, CallerClaims, SessionSecret};
use tokio::sync::Notify;

use crate::advice::DispatchMarks;
use crate::host::HostLifecycle;

/// How long a command waits for the agent app to say that it took up the person's message.
const TAKE_UP_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallerIdentity {
    pub chat_id: String,
    pub participant_id: Option<String>,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CallerError {
    #[error(
        "A live ticketd session proof (TICKETD_SESSION) is required. Run the command inside a ticketd Chat or Automation."
    )]
    MissingProof,
    #[error("This ticketd session has ended or is no longer serving commands.")]
    Inactive,
    #[error("The claimed caller does not match this ticketd session.")]
    IdentityMismatch,
    #[error("The Turn is over.")]
    TurnOver,
    #[error("Only a Turn that a person started can use a browser.")]
    NotPersonTurn,
}

impl CallerError {
    pub fn code(self) -> &'static str {
        match self {
            Self::MissingProof => "missing_session_proof",
            Self::Inactive => "inactive_session",
            Self::IdentityMismatch => "caller_mismatch",
            Self::TurnOver => "turn_over",
            Self::NotPersonTurn => "not_person_turn",
        }
    }
}

/// A Turn that began with a person's message and is still running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonTurn {
    /// Goes up with every input that opens a Turn.
    pub number: u64,
    /// The message that opened it. `None` for the person's "Continue" after an
    /// interruption, which saves no message.
    pub message_id: Option<String>,
}

/// The opening input a person released, under the name the agent app reports it by.
#[derive(Clone)]
pub(crate) struct PersonInput {
    pub(crate) submission: String,
    pub(crate) message_id: Option<String>,
}

/// What the agent app is doing now.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Running {
    #[default]
    Nothing,
    /// A Turn the agent app or ticketd's wake-up started.
    ByItself,
    Turn,
}

/// How far the person's opening input got.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Note {
    /// The last opening input was not a person's.
    #[default]
    None,
    /// Written, and the agent app has not yet said that it took it up.
    Waiting,
    TakenUp,
    /// Its Turn ended.
    Spent,
}

struct Session {
    identity: CallerIdentity,
    workspace_generation: u64,
    marks: Option<DispatchMarks>,
    turn_id: Option<String>,
    /// The number of the last opening input.
    opening: u64,
    note: Note,
    running: Running,
}

#[derive(Default)]
pub(crate) struct SessionCalls {
    sessions: Mutex<HashMap<SessionSecret, Session>>,
    openings: AtomicU64,
    /// Wakes every waiter whenever an answer about a person's Turn may have changed.
    pub(crate) changed: Notify,
}

impl SessionCalls {
    fn entries(&self) -> MutexGuard<'_, HashMap<SessionSecret, Session>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn register(
        &self,
        lifecycle: &Arc<HostLifecycle>,
        workspace_generation: u64,
        identity: CallerIdentity,
    ) -> Option<SessionGuard> {
        let mut entries = self.entries();
        if !lifecycle.serves_workspace_generation(workspace_generation) {
            return None;
        }
        let secret = loop {
            let candidate = SessionSecret::generate();
            if let std::collections::hash_map::Entry::Vacant(entry) = entries.entry(candidate) {
                entry.insert(Session {
                    identity,
                    workspace_generation,
                    marks: None,
                    turn_id: None,
                    opening: 0,
                    note: Note::None,
                    running: Running::Nothing,
                });
                break candidate;
            }
        };
        Some(SessionGuard {
            lifecycle: Arc::downgrade(lifecycle),
            secret,
        })
    }

    pub(crate) fn suspend(&self, flag: &AtomicBool) {
        let mut entries = self.entries();
        flag.store(true, Ordering::SeqCst);
        entries.clear();
        self.changed.notify_waiters();
    }

    /// A normal dispatch supplies both original Stop marks under the Stop lock.
    pub(crate) fn dispatched(&self, secret: SessionSecret, marks: DispatchMarks) {
        if let Some(entry) = self.entries().get_mut(&secret) {
            entry.opening = self.openings.fetch_add(1, Ordering::Relaxed) + 1;
            entry.note = match marks.person {
                Some(_) => Note::Waiting,
                None => Note::None,
            };
            entry.marks = Some(marks);
            // A command arriving while the next prompt starts must not inherit
            // the prior Turn while we await the Harness's first observation.
            entry.turn_id = None;
        }
        self.changed.notify_waiters();
    }

    pub(crate) fn turn_started(&self, secret: SessionSecret, turn_id: String, by_itself: bool) {
        if let Some(entry) = self.entries().get_mut(&secret) {
            entry.turn_id = Some(turn_id);
            entry.running = if by_itself {
                Running::ByItself
            } else {
                Running::Turn
            };
        }
        self.changed.notify_waiters();
    }

    /// The agent app says that the running Turn processes `submission`.
    pub(crate) fn taken_up(&self, secret: SessionSecret, submission: &str) {
        if let Some(entry) = self.entries().get_mut(&secret)
            && entry.running == Running::Turn
            && entry.note == Note::Waiting
            && entry
                .marks
                .as_ref()
                .and_then(|marks| marks.person.as_ref())
                .is_some_and(|input| input.submission == submission)
        {
            entry.note = Note::TakenUp;
        }
        self.changed.notify_waiters();
    }

    pub(crate) fn turn_ended(&self, secret: SessionSecret) {
        if let Some(entry) = self.entries().get_mut(&secret) {
            entry.running = Running::Nothing;
            if entry.note == Note::TakenUp {
                entry.note = Note::Spent;
            }
        }
        self.changed.notify_waiters();
    }

    pub(crate) fn revoke_chat(&self, chat_id: &str) {
        self.entries()
            .retain(|_, session| session.identity.chat_id != chat_id);
        self.changed.notify_waiters();
    }

    pub(crate) fn admit(
        &self,
        lifecycle: &Arc<HostLifecycle>,
        proof: Option<SessionSecret>,
        claims: &CallerClaims,
    ) -> Result<CallerAdmission, CallerError> {
        let secret = proof.ok_or(CallerError::MissingProof)?;
        let stops = lifecycle.advice_stops();
        let entries = self.entries();
        let session = entries.get(&secret).ok_or(CallerError::Inactive)?;
        let identity = &session.identity;
        if claims
            .chat_id
            .as_ref()
            .is_some_and(|id| id != &identity.chat_id)
            || !matches_claim(&claims.participant_id, &identity.participant_id)
            || !matches_claim(&claims.run_id, &identity.run_id)
            || !matches_claim(&claims.agent_id, &identity.agent_id)
        {
            return Err(CallerError::IdentityMismatch);
        }
        let marks = session.marks.as_ref().ok_or(CallerError::Inactive)?;
        if !lifecycle.serves_workspace_generation(session.workspace_generation)
            || !marks.allow_command(&stops, &identity.chat_id)
        {
            return Err(CallerError::Inactive);
        }
        Ok(CallerAdmission {
            lifecycle: lifecycle.clone(),
            secret,
            identity: identity.clone(),
            turn_id: session.turn_id.clone(),
            workspace_generation: session.workspace_generation,
            marks: marks.clone(),
            opening: session.opening,
        })
    }
}

fn matches_claim(claim: &Option<String>, actual: &Option<String>) -> bool {
    claim.is_none() || claim == actual
}

/// The authenticated caller and the original Stop marks for one admitted command.
#[derive(Clone)]
pub struct CallerAdmission {
    lifecycle: Arc<HostLifecycle>,
    secret: SessionSecret,
    identity: CallerIdentity,
    turn_id: Option<String>,
    workspace_generation: u64,
    marks: DispatchMarks,
    opening: u64,
}

impl CallerAdmission {
    pub fn identity(&self) -> &CallerIdentity {
        &self.identity
    }

    /// The Chat this adviser is answering for on the admitted input.
    pub fn advice_lead_chat_id(&self) -> Option<&str> {
        self.marks.advice_lead_chat_id()
    }

    pub fn caller(&self) -> AppCaller {
        AppCaller {
            chat_id: self.identity.chat_id.clone(),
            participant_id: self.identity.participant_id.clone(),
            run_id: self.identity.run_id.clone(),
            agent_id: self.identity.agent_id.clone(),
            advice_lead_chat_id: self.advice_lead_chat_id().map(str::to_owned),
            turn_id: self.turn_id.clone(),
        }
    }

    pub fn check(&self) -> Result<(), CallerError> {
        self.with_admission(|| ())
    }

    /// Once admitted to a connector change, the original Stop marks outlive the
    /// process. A later session cannot start another command with the old proof.
    pub fn with_original_stops<T>(&self, effect: impl FnOnce() -> T) -> Result<T, CallerError> {
        let stops = self.lifecycle.advice_stops();
        if self
            .lifecycle
            .serves_workspace_generation(self.workspace_generation)
            && self.marks.allow_command(&stops, &self.identity.chat_id)
        {
            Ok(effect())
        } else {
            Err(CallerError::Inactive)
        }
    }

    /// Serialize an immediate effect (such as a nonblocking transport write) with Stop.
    /// The effect must not block, await, or call back into the host.
    pub fn with_admission<T>(&self, effect: impl FnOnce() -> T) -> Result<T, CallerError> {
        let stops = self.lifecycle.advice_stops();
        let entries = self.lifecycle.sessions.entries();
        if self
            .lifecycle
            .serves_workspace_generation(self.workspace_generation)
            && self.marks.allow_command(&stops, &self.identity.chat_id)
            && entries.contains_key(&self.secret)
        {
            Ok(effect())
        } else {
            Err(CallerError::Inactive)
        }
    }

    /// The running Turn, when a person started it. Waits a moment for the agent app to
    /// say that it took up their message.
    pub async fn person_turn(&self) -> Result<PersonTurn, CallerError> {
        let stops = self.lifecycle.advice_stops().changed.clone();
        let deadline = tokio::time::Instant::now() + TAKE_UP_WAIT;
        loop {
            // Both are created before the check, so no change falls between them.
            let stopped = stops.notified();
            let changed = self.lifecycle.sessions.changed.notified();
            if let Some(turn) = self.in_person_turn(|turn| turn)? {
                return Ok(turn);
            }
            tokio::select! {
                () = stopped => {}
                () = changed => {}
                () = tokio::time::sleep_until(deadline) => return Err(CallerError::NotPersonTurn),
            }
        }
    }

    /// As [`Self::with_admission`], and the same person's Turn is still running.
    pub fn with_person_turn<T>(&self, effect: impl FnOnce() -> T) -> Result<T, CallerError> {
        self.in_person_turn(|_| effect())?
            .ok_or(CallerError::NotPersonTurn)
    }

    /// Finishes as soon as [`Self::with_person_turn`] would refuse.
    pub async fn ended(&self) {
        let stops = self.lifecycle.advice_stops().changed.clone();
        loop {
            let stopped = stops.notified();
            let changed = self.lifecycle.sessions.changed.notified();
            if self.with_person_turn(|| ()).is_err() {
                return;
            }
            tokio::select! {
                () = stopped => {}
                () = changed => {}
            }
        }
    }

    /// `None` while the agent app has not yet said that it took up the person's message.
    fn in_person_turn<T>(
        &self,
        effect: impl FnOnce(PersonTurn) -> T,
    ) -> Result<Option<T>, CallerError> {
        let stops = self.lifecycle.advice_stops();
        let entries = self.lifecycle.sessions.entries();
        let session = entries
            .get(&self.secret)
            .filter(|_| {
                self.lifecycle
                    .serves_workspace_generation(self.workspace_generation)
                    && self.marks.allow_command(&stops, &self.identity.chat_id)
            })
            .ok_or(CallerError::Inactive)?;
        if session.opening != self.opening {
            return Err(CallerError::TurnOver);
        }
        if session.running == Running::ByItself {
            return Err(CallerError::NotPersonTurn);
        }
        let input = self.marks.person.as_ref();
        match (session.note, input) {
            (Note::Waiting, Some(_)) => Ok(None),
            (Note::TakenUp, Some(input)) => Ok(Some(effect(PersonTurn {
                number: self.opening,
                message_id: input.message_id.clone(),
            }))),
            (Note::Spent, _) => Err(CallerError::TurnOver),
            (Note::None, _) | (_, None) => Err(CallerError::NotPersonTurn),
        }
    }
}

pub(crate) struct SessionGuard {
    lifecycle: Weak<HostLifecycle>,
    pub(crate) secret: SessionSecret,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        if let Some(lifecycle) = self.lifecycle.upgrade() {
            lifecycle.sessions.entries().remove(&self.secret);
            lifecycle.sessions.changed.notify_waiters();
        }
    }
}
