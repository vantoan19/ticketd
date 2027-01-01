//! Who is to take over: the checks of a handover's destination, and picking another
//! one while nothing has been sent.

use rusqlite::{OptionalExtension, params};

use super::{ChatHandover, HandoverPhase, HandoverTo, kinds, read_one, review::pending};
use crate::chats::{Chat, invalid, log, trim};
use crate::{Error, Workspace};

/// What the choice comes to in this Chat.
pub(super) struct Destination {
    /// The one responsible now, who need not be the one who answered last.
    pub from_agent: Option<String>,
    pub agent_name: Option<String>,
    pub harness: String,
}

impl Workspace {
    pub(super) fn handover_destination(
        &self,
        chat: &Chat,
        to: &HandoverTo,
    ) -> Result<Destination, Error> {
        let from_agent = self.chat_owner(&chat.id)?.agent.map(|agent| agent.id);
        let changes_agent = to.agent_id.is_some() && to.agent_id != from_agent;
        let changes_harness = to
            .harness
            .as_ref()
            .is_some_and(|harness| *harness != chat.harness);
        if !changes_agent && !changes_harness {
            return Err(invalid("Choose a different Agent or Harness to take over."));
        }
        if to.agent_id.is_none()
            && let Some(refusal) = self.switch_would_drop(&chat.id)?
        {
            return Err(invalid(&refusal));
        }
        let agent = to
            .agent_id
            .as_deref()
            .map(|id| crate::agents::read_agent(&self.connection, id))
            .transpose()?;
        // An Agent runs on its own Harness unless the person picked another.
        let harness = to.harness.clone().unwrap_or_else(|| {
            agent.as_ref().map_or_else(
                || chat.harness.clone(),
                |agent| agent.runs_with.harness.as_str().to_owned(),
            )
        });
        Ok(Destination {
            from_agent,
            agent_name: agent.map(|agent| agent.name),
            harness,
        })
    }

    /// Another Agent or Harness for the same pending handover: the hold, the draft and
    /// the changes to the brief stay, and the review has to be read again. Repeating a
    /// request returns the row.
    pub fn change_chat_handover_destination(
        &mut self,
        handover_id: &str,
        request_id: &str,
        to: &HandoverTo,
    ) -> Result<ChatHandover, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        self.in_immediate_write(|workspace| {
            let handover = pending(workspace, handover_id)?;
            let connection = &workspace.connection;
            let earlier: Option<String> = connection
                .query_row(
                    "SELECT destination_request_id FROM chat_handovers WHERE id = ?1",
                    [handover_id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if earlier.as_deref() == Some(request_id) {
                let saved = &handover.to;
                let same = saved.agent_id == to.agent_id
                    && to
                        .harness
                        .as_ref()
                        .is_none_or(|harness| *harness == saved.harness)
                    && saved.account_id == to.account_id
                    && saved.model == to.model
                    && saved.effort == to.effort
                    && saved.permission == to.permission;
                return if same {
                    Ok(handover)
                } else {
                    Err(Error::RequestConflict(request_id.to_owned()))
                };
            }
            match handover.phase {
                HandoverPhase::Waiting | HandoverPhase::Review => {}
                HandoverPhase::Starting
                | HandoverPhase::Sending
                | HandoverPhase::Unknown
                | HandoverPhase::Accepted => {
                    return Err(invalid(
                        "This handoff was already continued, so its destination cannot change.",
                    ));
                }
                HandoverPhase::Cancelled | HandoverPhase::SetAside => {
                    return Err(invalid("This handoff was cancelled."));
                }
            }
            let chat_id = handover.chat_id.as_str();
            let chat = crate::chats::read_chat(connection, chat_id)?;
            if chat.trashed {
                return Err(Error::ChatTrashed(chat_id.to_owned()));
            }
            let chosen = workspace.handover_destination(&chat, to)?;
            let taker = kinds::Taker {
                agent_id: to.agent_id.as_deref(),
                agent_name: chosen.agent_name.as_deref(),
                harness: &chosen.harness,
                permission: to.permission.as_deref(),
            };
            let live = kinds::live_at_begin(connection, handover_id)?;
            if let Some(refusal) = workspace
                .kind_rule(chat_id, Some(&taker), Some(&live))?
                .refusal
            {
                return Err(invalid(&refusal.message));
            }
            connection.execute(
                "UPDATE chat_handovers SET
                     to_agent_id = ?2, to_agent_name = ?3, to_participant = NULL,
                     to_harness = ?4, to_account = ?5, to_model = ?6, to_effort = ?7,
                     to_permission = ?8, refusal = NULL, destination_request_id = ?9,
                     to_harness_picked = ?10
                 WHERE id = ?1",
                params![
                    handover_id,
                    to.agent_id,
                    chosen.agent_name,
                    chosen.harness,
                    to.account_id,
                    to.model,
                    to.effort,
                    to.permission,
                    request_id,
                    to.harness.is_some(),
                ],
            )?;
            log(connection, chat_id, "chat", chat_id)?;
            trim(connection, chat_id)?;
            read_one(connection, "id = ?1", [handover_id])?
                .ok_or_else(|| invalid("that handoff was not found"))
        })
    }
}
