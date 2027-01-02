//! Private replies nobody was given yet, as the window shows them. Core decides which
//! they are and whom they are for. Their text is told to the window only when the
//! person asks to read one.

use std::sync::Arc;

use serde::Serialize;
use ticketd_core::{Error, ReplyStanding, WaitingReply, Workspace};

use super::{ChatFailure, Chats, Outcome, blocking, failed};
use crate::chat_view::Surroundings;

/// A private reply that waits, without its text.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WaitingReplyView {
    pub advice_id: String,
    pub adviser_name: String,
    /// The Agent that asked.
    pub asked_by: String,
    pub standing: ReplyStandingView,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplyStandingView {
    Held,
    NextMessage {
        agent_id: String,
        agent_name: String,
    },
    Withheld {
        reason: String,
    },
}

impl From<WaitingReply> for WaitingReplyView {
    fn from(reply: WaitingReply) -> Self {
        Self {
            advice_id: reply.advice_id,
            adviser_name: reply.adviser_name,
            asked_by: reply.asked_by,
            standing: match reply.standing {
                ReplyStanding::Held => ReplyStandingView::Held,
                ReplyStanding::NextMessage {
                    agent_id,
                    agent_name,
                } => ReplyStandingView::NextMessage {
                    agent_id,
                    agent_name,
                },
                ReplyStanding::Withheld { reason } => ReplyStandingView::Withheld { reason },
            },
        }
    }
}

/// Puts a Chat's waiting replies with its open handoff, or on their own without one.
pub(super) fn place(
    workspace: &Workspace,
    chat_id: &str,
    around: &mut Surroundings,
) -> Result<(), Error> {
    let replies = workspace
        .chat_waiting_replies(chat_id)?
        .into_iter()
        .map(WaitingReplyView::from)
        .collect();
    match &mut around.handover {
        Some(handover) => handover.replies = replies,
        None => around.waiting_replies = replies,
    }
    Ok(())
}

impl Chats {
    /// The one way the text of a waiting reply reaches the window.
    pub(crate) async fn read_waiting_reply(
        self: &Arc<Self>,
        chat_id: String,
        advice_id: String,
    ) -> Outcome<String> {
        let chats = Arc::clone(self);
        let chat = chat_id.clone();
        let text = blocking(move || {
            chats
                .workspace()?
                .read_waiting_reply(&chat, &advice_id)
                .map_err(ChatFailure::from)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        // The list no longer has it. The text is already the person's, so a view that
        // can't be told now reads it at its next change.
        if let Some(host) = self.started_host() {
            let _ = host.notify_changed(&chat_id).await;
        }
        Ok(text)
    }
}
