//! Authority for app commands is issued and revoked with the Harness process.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use thiserror::Error;
use ticketd_core::app_channel::{AppCaller, CallerClaims, SessionSecret};

use crate::advice::DispatchMarks;
use crate::host::HostLifecycle;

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
}

impl CallerError {
    pub fn code(self) -> &'static str {
        match self {
            Self::MissingProof => "missing_session_proof",
            Self::Inactive => "inactive_session",
            Self::IdentityMismatch => "caller_mismatch",
        }
    }
}

struct Session {
    identity: CallerIdentity,
    workspace_generation: u64,
    marks: Option<DispatchMarks>,
    turn_id: Option<String>,
}

#[derive(Default)]
pub(crate) struct SessionCalls(Mutex<HashMap<SessionSecret, Session>>);

impl SessionCalls {
    fn entries(&self) -> MutexGuard<'_, HashMap<SessionSecret, Session>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
    }

    /// A normal dispatch supplies both original Stop marks under the Stop lock.
    pub(crate) fn dispatched(&self, secret: SessionSecret, marks: DispatchMarks) {
        if let Some(entry) = self.entries().get_mut(&secret) {
            entry.marks = Some(marks);
            // A command arriving while the next prompt starts must not inherit
            // the prior Turn while we await the Harness's first observation.
            entry.turn_id = None;
        }
    }

    pub(crate) fn turn_started(&self, secret: SessionSecret, turn_id: String) {
        if let Some(entry) = self.entries().get_mut(&secret) {
            entry.turn_id = Some(turn_id);
        }
    }

    pub(crate) fn revoke_chat(&self, chat_id: &str) {
        self.entries()
            .retain(|_, session| session.identity.chat_id != chat_id);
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
}

pub(crate) struct SessionGuard {
    lifecycle: Weak<HostLifecycle>,
    pub(crate) secret: SessionSecret,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        if let Some(lifecycle) = self.lifecycle.upgrade() {
            lifecycle.sessions.entries().remove(&self.secret);
        }
    }
}
