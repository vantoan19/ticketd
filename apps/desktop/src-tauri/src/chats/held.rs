//! The messages a handoff left waiting, as the window shows and sends them. Core
//! decides which they are and whether one may be sent.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ticketd_chat_host::ChatLive;
use ticketd_core::{ChatAttachment, Error, HeldMessageKind, Workspace};

use super::{Chats, Outcome};
use crate::handover_view::HandoverParty;

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;

/// A message that never goes out by itself, under the name of whom it was written for.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeldMessage {
    pub id: String,
    pub text: String,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ChatAttachment>,
    pub editing: bool,
    pub to: HandoverParty,
    /// `message`, `review` or `reply`.
    #[cfg_attr(test, ts(type = "string"))]
    pub kind: HeldMessageKind,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_design: Option<bool>,
    /// Why it cannot be sent as it is.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cannot_send: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendHeldInput {
    pub chat_id: String,
    pub message_id: String,
    /// One per click: repeating it never sends twice.
    pub command_id: String,
    /// An Agent's ID; absent for whoever is responsible now.
    #[cfg_attr(test, ts(optional))]
    pub to: Option<String>,
}

/// The Chat's held messages in the order they waited in. One on its way is hidden, as
/// a queued one is.
pub(super) fn held_messages(
    workspace: &Workspace,
    chat_id: &str,
    live: &ChatLive,
) -> Result<Vec<HeldMessage>, Error> {
    Ok(workspace
        .chat_held_messages(chat_id)?
        .into_iter()
        .filter(|held| !live.sending.contains(&held.message.id))
        .map(|held| HeldMessage {
            to: HandoverParty::of_side(&held.to),
            id: held.message.id,
            text: held.message.text,
            attachments: held.message.attachments,
            editing: held.message.editing,
            kind: held.kind,
            from_design: held.from_design.then_some(true),
            cannot_send: held.cannot_send,
        })
        .collect())
}

/// The waiting messages, queued or held, that are still set aside for an edit.
pub(super) fn still_editing(
    workspace: &Workspace,
    chat_id: &str,
) -> Result<HashSet<String>, Error> {
    let held = workspace.chat_held_messages(chat_id)?;
    Ok(workspace
        .chat_queue(chat_id)?
        .into_iter()
        .chain(held.into_iter().map(|held| held.message))
        .filter(|message| message.editing)
        .map(|message| message.id)
        .collect())
}

impl Chats {
    pub(crate) async fn send_held(self: &Arc<Self>, input: SendHeldInput) -> Outcome<()> {
        uuid::Uuid::parse_str(&input.command_id)
            .map_err(|_| super::failed("the command id must be a UUID"))?;
        self.host_async()
            .await?
            .send_held(
                &input.chat_id,
                &input.message_id,
                &input.command_id,
                input.to.as_deref(),
            )
            .await?;
        Ok(())
    }
}
