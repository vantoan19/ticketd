//! The core transaction for observations accepted by the Chat host.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    ChatObservation, ChatTurnReceipt, Workspace, ensure_chat_exists, head, log, lose_contact,
    observe, trim,
};
use crate::Error;

/// The owned record of a group of observations in one Chat, in observed order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatObservationBatch {
    pub chat_id: String,
    pub observations: Vec<ChatObservation>,
    pub turn_start: Option<ChatTurnReceipt>,
    pub turn_end: Option<ChatTurnReceipt>,
    pub pause_queue: bool,
    pub runtime_loss: Option<ChatRuntimeLoss>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRuntimeLoss {
    pub detail: String,
    pub ending: String,
}

impl ChatObservationBatch {
    pub fn new(chat_id: String, observations: Vec<ChatObservation>) -> Self {
        Self {
            chat_id,
            observations,
            turn_start: None,
            turn_end: None,
            pause_queue: false,
            runtime_loss: None,
        }
    }

    pub fn sub_agent_reply_ids(&self) -> impl Iterator<Item = &str> {
        self.observations
            .iter()
            .filter_map(|observation| match observation {
                ChatObservation::SubAgentInputSettled { reply_id, .. } => reply_id.as_deref(),
                _ => None,
            })
    }
}

/// The committed change position and original replies requested by this batch.
pub struct AppliedChatObservations {
    pub position: i64,
    pub sub_agent_replies: Vec<(String, bool)>,
}

pub(super) fn applied(
    connection: &Connection,
    batch: &ChatObservationBatch,
    position: i64,
) -> Result<AppliedChatObservations, Error> {
    let sub_agent_replies = batch
        .sub_agent_reply_ids()
        .map(|id| {
            let accepted =
                super::sub_agent_settlement_outcome(connection, id)?.ok_or_else(|| {
                    Error::ChatJournal("The sub-agent input settlement result is missing.".into())
                })?;
            Ok((id.to_owned(), accepted))
        })
        .collect::<Result<_, Error>>()?;
    Ok(AppliedChatObservations {
        position,
        sub_agent_replies,
    })
}

impl Workspace {
    /// Applies an accepted batch in one Workspace transaction, returning the committed
    /// Chat change position. A refused individual observation leaves a notice.
    pub fn apply_chat_observation_batch(
        &mut self,
        batch: &ChatObservationBatch,
    ) -> Result<i64, Error> {
        self.apply_chat_observation_batch_with_replies(batch)
            .map(|result| result.position)
    }

    /// Applies a batch and returns any requested settlement replies with the commit.
    pub fn apply_chat_observation_batch_with_replies(
        &mut self,
        batch: &ChatObservationBatch,
    ) -> Result<AppliedChatObservations, Error> {
        // The background drain retries, so give other Workspace uses a chance
        // between attempts instead of incurring the ordinary 10-second busy wait.
        self.with_chat_busy_timeout(std::time::Duration::from_millis(100), |workspace| {
            workspace.chat_write(|connection| {
                let position = apply(connection, batch)?;
                applied(connection, batch, position)
            })
        })
    }
}

pub(crate) fn apply(connection: &Connection, batch: &ChatObservationBatch) -> Result<i64, Error> {
    let chat_id = &batch.chat_id;
    ensure_chat_exists(connection, chat_id)?;
    if batch.pause_queue {
        super::set_queue_paused(connection, chat_id, true)?;
        log(connection, chat_id, "chat", chat_id)?;
    }
    let mut start = batch.turn_start.clone();
    let mut end = batch.turn_end.clone();
    for observation in &batch.observations {
        crate::write_scope::run_savepoint(connection, || {
            let receipt = match observation {
                ChatObservation::TurnStarted { .. } => start.as_mut(),
                ChatObservation::TurnEnded { .. } | ChatObservation::CaptureAgentChanges { .. } => {
                    end.as_mut()
                }
                _ => None,
            };
            if let Err(error) = observe(connection, chat_id, observation, receipt) {
                let Error::Chat(reason) = error else {
                    return Err(error);
                };
                crate::write_scope::rewind_savepoint(connection)?;
                observe(
                    connection,
                    chat_id,
                    &ChatObservation::Notice {
                        notice_id: uuid::Uuid::new_v4().to_string(),
                        text: format!("An observation was not recorded: {reason}"),
                        from_harness: false,
                    },
                    None,
                )?;
            }
            Ok(())
        })?;
    }
    if let Some(loss) = &batch.runtime_loss {
        // Connector approvals belong to the desktop and survive Harness contact loss.
        lose_contact(
            connection,
            chat_id,
            &loss.detail,
            &loss.ending,
            end.as_mut(),
            false,
        )?;
    }
    trim(connection, chat_id)?;
    head(connection)
}
