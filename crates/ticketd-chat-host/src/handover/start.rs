//! The account observation accompanying a waiting notice is scoped to its revision.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use ticketd_core::{ChatHandover, HandoverWait};

use super::account::{AccountTarget, CLAUDE_ACCOUNT_CHANGED, Observation};
use crate::{ChatHost, HostError};

pub(super) struct StartConfirmation<T> {
    pub(super) revision: Option<String>,
    pub(super) did_start: fn(&T) -> bool,
}

#[derive(Default)]
pub(super) struct AccountStartNotices(Mutex<HashMap<String, (String, Observation)>>);

impl AccountStartNotices {
    fn remember(&self, chat: &str, revision: String, account: Observation) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(chat.to_owned(), (revision, account));
    }

    fn matches(&self, chat: &str, revision: &str, account: &Observation) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(chat)
            .is_some_and(|(saved, disclosed)| saved == revision && disclosed == account)
    }

    pub(super) fn forget(&self, chat: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(chat);
    }

    pub(super) fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

fn is_account_notice(handover: &ChatHandover, target: AccountTarget) -> bool {
    handover.waits == Some(HandoverWait::Changed)
        && (handover.refusal.as_deref() == Some(target.changed_reason())
            || (target == AccountTarget::ClaudeCode
                && handover.refusal.as_deref().is_some_and(|reason| {
                    reason == CLAUDE_ACCOUNT_CHANGED
                        || reason == "Review the Claude Code sign-in and start again."
                })))
}

impl ChatHost {
    /// Associates the account checked by the host with the existing notice in the window.
    pub(super) async fn wait_for_account(
        &self,
        chat: &str,
        id: &str,
        why: HandoverWait,
        sentence: Option<&str>,
        account: Observation,
    ) -> Result<(), HostError> {
        self.wait_for_person(chat, id, why, sentence).await?;
        if why != HandoverWait::Changed {
            return Ok(());
        }
        let lookup = id.to_owned();
        let handover = self
            .route_io(move |host| Ok(host.workspace()?.chat_handover(&lookup)?))
            .await?;
        if handover.waits == Some(why)
            && handover.refusal.as_deref() == sentence
            && let Some(revision) = handover.wait_revision
        {
            self.inner_lifecycle()
                .handovers
                .account_notices
                .remember(chat, revision, account);
        }
        Ok(())
    }

    /// A different account seen during Start needs its own notice before it can be approved.
    /// This write also invalidates the request that detected the change.
    pub(super) async fn confirm_account_notice(
        &self,
        chat: &str,
        id: &str,
        target: AccountTarget,
        expected: Option<&str>,
        account: &Observation,
    ) -> Result<bool, HostError> {
        let Some(expected) = expected else {
            return Ok(true);
        };
        let notices = &self.inner_lifecycle().handovers.account_notices;
        if notices.matches(chat, expected, account) {
            return Ok(true);
        }
        let id = id.to_owned();
        let expected = expected.to_owned();
        let revision = self
            .route_io(move |host| {
                let mut workspace = host.workspace()?;
                let handover = workspace.chat_handover(&id)?;
                if !is_account_notice(&handover, target) {
                    return Ok(None);
                }
                Ok(workspace.renew_chat_handover_wait(&id, &expected)?)
            })
            .await?;
        if let Some(revision) = revision {
            notices.remember(chat, revision, account.clone());
            return Ok(false);
        }
        Ok(true)
    }
}
