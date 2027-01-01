//! A handoff's destination login. Verified logins also have a single-use
//! comparison proof, so reopening can distinguish the original account.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use ticketd_core::{
    Chat, HandoverAccountBinding, HandoverPhase, HandoverWait, handover_has_broader_permission,
};
use uuid::Uuid;

use super::{Reason, SIGN_IN_CHECK_LIMIT};
use crate::{ChatHost, HandoverAccountProbe, HostError, LoginState};

pub(crate) const ACCOUNT_CHANGED: &str = "The system Codex login changed or could not be verified. Review the destination and start again.";

pub(crate) const CLAUDE_ACCOUNT_CHANGED: &str = "The Claude Code login in this Chat's folder changed or could not be verified. Check Claude Code's sign-in and local settings, then start again.";

#[derive(Clone)]
pub(crate) enum OpeningAccount {
    SystemCodex(String),
    ClaudeCode { identity: Option<String> },
}

tokio::task_local! {
    pub(crate) static OPENING_ACCOUNT: Option<OpeningAccount>;
}

#[derive(Default)]
pub(super) struct AccountApprovals(Mutex<HashMap<String, (String, Observation)>>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AccountTarget {
    SystemCodex,
    ClaudeCode,
}

impl AccountTarget {
    /// A same-Harness move keeps its named Codex profile unless another is picked.
    pub(super) fn for_destination(
        chat: &Chat,
        harness: &str,
        account: Option<&str>,
    ) -> Option<Self> {
        match harness {
            "codex"
                if account.is_none()
                    && (chat.harness != harness || chat.codex_account.is_none()) =>
            {
                Some(Self::SystemCodex)
            }
            "claude-code" => Some(Self::ClaudeCode),
            _ => None,
        }
    }

    fn harness(self) -> &'static str {
        match self {
            Self::SystemCodex => "codex",
            Self::ClaudeCode => "claude-code",
        }
    }

    pub(super) fn changed_reason(self) -> &'static str {
        match self {
            Self::SystemCodex => ACCOUNT_CHANGED,
            Self::ClaudeCode => {
                "The Claude Code login changed or could not be verified. Review the destination and start again."
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Observation {
    login: LoginState,
    identity: Option<String>,
    pub(super) binding: Option<HandoverAccountBinding>,
}

impl PartialEq for Observation {
    fn eq(&self, other: &Self) -> bool {
        self.login == other.login && self.identity == other.identity
    }
}

impl Eq for Observation {}

impl Observation {
    fn matches_binding(&self, saved: &HandoverAccountBinding) -> bool {
        self.binding
            .as_ref()
            .is_some_and(|current| current.nonce == saved.nonce && current.proof == saved.proof)
    }

    pub(super) fn matches_preview(&self, identity: &str) -> bool {
        self.login == LoginState::SignedIn && self.identity.as_deref() == Some(identity)
    }

    pub(super) fn may_confirm(&self, target: AccountTarget, needs_identity: bool) -> bool {
        match (target, self.login) {
            (_, LoginState::SignedOut) => false,
            (AccountTarget::SystemCodex, LoginState::SignedIn) => self.identity.is_some(),
            // System API-key and cloud-provider modes have no subscription identity.
            (AccountTarget::SystemCodex, LoginState::NonSubscription) => true,
            (AccountTarget::SystemCodex, LoginState::Unknown) => false,
            // Claude Code versions without account information may continue if
            // we never had a verified identity for this handover.
            (AccountTarget::ClaudeCode, _) => !needs_identity || self.identity.is_some(),
        }
    }

    pub(super) fn login(&self) -> LoginState {
        self.login
    }
}

impl AccountApprovals {
    pub(super) fn remember(&self, chat: &str, handover: &str, account: Observation) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(chat.to_owned(), (handover.to_owned(), account));
    }

    pub(super) fn contains(&self, chat: &str, handover: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(chat)
            .is_some_and(|(id, _)| id == handover)
    }

    pub(super) fn has_identity(&self, chat: &str, handover: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(chat)
            .is_some_and(|(id, observed)| id == handover && observed.identity.is_some())
    }

    pub(super) fn retain(&self, chat: &str, handover: Option<&str>) {
        let mut approvals = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if approvals
            .get(chat)
            .is_some_and(|(old, _)| Some(old.as_str()) != handover)
        {
            approvals.remove(chat);
        }
    }

    pub(super) fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub(super) fn check(
        &self,
        chat: &str,
        handover: &str,
        target: AccountTarget,
        current: &Observation,
        binding: Option<&HandoverAccountBinding>,
    ) -> Result<Option<OpeningAccount>, Reason> {
        if current.login == LoginState::SignedOut {
            return Err((HandoverWait::SignIn, None));
        }
        let approvals = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let approved = approvals
            .get(chat)
            .filter(|(id, _)| id == handover)
            .map(|(_, approved)| approved);
        if target == AccountTarget::ClaudeCode && approved.is_none() && binding.is_none() {
            // Legacy holds and reopened handovers may predate this process's account
            // approval. Start can record an observation, even when Claude Code does
            // not report a personal identity.
            return Err((
                HandoverWait::Changed,
                Some("Review the Claude Code sign-in and start again.".to_owned()),
            ));
        }
        let matches = binding.map_or_else(
            || approved == Some(current),
            |saved| current.matches_binding(saved),
        );
        if current.may_confirm(target, false) && matches {
            Ok(match (target, current.login) {
                (AccountTarget::SystemCodex, LoginState::SignedIn) => {
                    current.identity.clone().map(OpeningAccount::SystemCodex)
                }
                (AccountTarget::SystemCodex, _) => None,
                (AccountTarget::ClaudeCode, _) => Some(OpeningAccount::ClaudeCode {
                    identity: current.identity.clone(),
                }),
            })
        } else {
            Err((
                HandoverWait::Changed,
                Some(target.changed_reason().to_owned()),
            ))
        }
    }
}

impl ChatHost {
    pub(super) async fn require_account_review(
        &self,
        handover: &ticketd_core::ChatHandover,
        target: AccountTarget,
    ) -> Result<(), HostError> {
        let handover = handover.clone();
        let provider = match target {
            AccountTarget::SystemCodex => "system Codex",
            AccountTarget::ClaudeCode => "Claude Code",
        };
        let sentence = format!(
            "Ticketd could not confirm the approved {provider} login. Edit the message to review the account and choose access again."
        );
        self.route_io(move |host| {
            Ok(host
                .workspace()?
                .require_chat_handover_account_review(&handover, &sentence)?)
        })
        .await
    }

    pub(super) async fn check_account_for_start(&self, id: &str) -> Result<(), HostError> {
        let lookup = id.to_owned();
        let (row, target, binding) = self
            .route_io(move |host| {
                let workspace = host.workspace()?;
                let row = workspace.chat_handover(&lookup)?;
                let chat = workspace.chat(&row.chat_id)?;
                let target = if row.draft.trim().is_empty()
                    && workspace.chat_handover_files(&row.id)?.is_empty()
                {
                    None
                } else {
                    AccountTarget::for_destination(
                        &chat,
                        &row.to.harness,
                        row.to.account_id.as_deref(),
                    )
                };
                let binding = workspace.chat_handover_account_binding(&lookup)?;
                Ok((row, target, binding))
            })
            .await?;
        let Some(target) = target else {
            return Ok(());
        };
        if !matches!(row.phase, HandoverPhase::Waiting | HandoverPhase::Review)
            || row.waits.is_none()
            || row.waits == Some(HandoverWait::AccountReview)
        {
            return Ok(());
        }
        let approvals = &self.inner_lifecycle().handovers.accounts;
        let in_process = approvals.contains(&row.chat_id, id);
        if in_process && !handover_has_broader_permission(&row.to) {
            return Ok(());
        }
        let confirmed = if let Some(binding) = binding {
            self.observe_handover_account(target, binding.nonce)
                .await
                .matches_binding(&binding)
        } else {
            false
        };
        if !confirmed {
            self.require_account_review(&row, target).await?;
        }
        Ok(())
    }

    pub(super) async fn observe_handover_account(
        &self,
        target: AccountTarget,
        nonce: Uuid,
    ) -> Observation {
        let observed = if let Some(adapter) = self.adapter(target.harness()) {
            tokio::time::timeout(SIGN_IN_CHECK_LIMIT, adapter.probe_handover_account(nonce))
                .await
                .ok()
        } else {
            None
        };
        let observed = observed
            .unwrap_or_else(|| HandoverAccountProbe::without_binding(LoginState::Unknown, None));
        Observation {
            login: observed.login,
            identity: observed
                .identity
                .filter(|identity| !identity.trim().is_empty()),
            binding: observed.binding,
        }
    }
}
