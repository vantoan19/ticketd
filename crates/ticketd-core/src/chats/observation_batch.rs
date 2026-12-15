//! The core transaction for observations accepted by the Chat host.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    ChatObservation, ChatTurnReceipt, Workspace, head, log, lose_contact, observe, read_chat, trim,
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
}

impl Workspace {
    /// Applies an accepted batch in one Workspace transaction, returning the committed
    /// Chat change position. A refused individual observation leaves a notice.
    pub fn apply_chat_observation_batch(
        &mut self,
        batch: &ChatObservationBatch,
    ) -> Result<i64, Error> {
        // The background drain retries, so give other Workspace uses a chance
        // between attempts instead of incurring the ordinary 10-second busy wait.
        self.with_chat_busy_timeout(std::time::Duration::from_millis(100), |workspace| {
            workspace.chat_write(|connection| apply(connection, batch))
        })
    }
}

pub(crate) fn apply(connection: &Connection, batch: &ChatObservationBatch) -> Result<i64, Error> {
    let chat_id = &batch.chat_id;
    read_chat(connection, chat_id)?;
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
            if let Err(error) = observe(connection, chat_id, observation.clone(), receipt) {
                let Error::Chat(reason) = error else {
                    return Err(error);
                };
                crate::write_scope::rewind_savepoint(connection)?;
                observe(
                    connection,
                    chat_id,
                    ChatObservation::Notice {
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
        lose_contact(
            connection,
            chat_id,
            &loss.detail,
            &loss.ending,
            end.as_mut(),
        )?;
    }
    trim(connection, chat_id)?;
    head(connection)
}
