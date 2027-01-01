//! Process-local approval of a system Codex login. Named profiles already have
//! their own binding. A restarted host has no account approval until Start.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use ticketd_core::{Chat, HandoverWait};

use super::{Reason, SIGN_IN_CHECK_LIMIT};
use crate::{ChatHost, LoginState};

pub(crate) const ACCOUNT_CHANGED: &str = "The system Codex login changed or could not be verified. Review the destination and start again.";

tokio::task_local! {
    pub(crate) static OPENING_CODEX_ACCOUNT: Option<String>;
}

#[derive(Default)]
pub(super) struct AccountApprovals(Mutex<HashMap<String, (String, Observation)>>);

#[derive(PartialEq, Eq)]
pub(super) struct Observation {
    login: LoginState,
    identity: Option<String>,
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
        current: Observation,
    ) -> Result<Option<String>, Reason> {
        if current.login == LoginState::SignedOut {
            return Err((HandoverWait::SignIn, None));
        }
        let approvals = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(
            current.login,
            LoginState::SignedIn | LoginState::NonSubscription
        ) && approvals
            .get(chat)
            .is_some_and(|(id, approved)| id == handover && *approved == current)
        {
            Ok(current.identity)
        } else {
            Err((HandoverWait::Changed, Some(ACCOUNT_CHANGED.to_owned())))
        }
    }
}

/// An omitted account keeps the Chat's own profile on the same Harness. A switch
/// into Codex with no picked profile uses system Codex.
pub(super) fn is_system_destination(chat: &Chat, harness: &str, account: Option<&str>) -> bool {
    harness == "codex"
        && account.is_none()
        && (chat.harness != harness || chat.codex_account.is_none())
}

impl ChatHost {
    pub(super) async fn observe_system_codex(&self) -> Observation {
        let observed = if let Some(adapter) = self.adapter("codex") {
            tokio::time::timeout(SIGN_IN_CHECK_LIMIT, adapter.probe_handover_account())
                .await
                .ok()
        } else {
            None
        };
        let (login, identity) = observed.unwrap_or((LoginState::Unknown, None));
        Observation { login, identity }
    }
}
