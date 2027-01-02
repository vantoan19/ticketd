//! A handover whose message may or may not have arrived: reading again what is saved
//! about it, and the person giving up on it.

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    ChatHandover, Evidence, HandoverPhase, claim, draft,
    held::{self, Holding},
    open, read_one, settle_opening,
};
use crate::chats::{journal::workspace_generation, log, name, named, trim};
use crate::{ChatDelivery, Error, Workspace};

const CLOSED_MESSAGE: &str = "This message was part of a handoff that was not confirmed, so it \
     cannot be sent again. Write a new message instead.";

/// Holds for message `m` once a handover gave up on it: it stays as it was written and
/// nothing sends it again. A cancelled handover keeps its message only if it may have
/// been sent.
pub(crate) const CLOSED_OPENING: &str = "EXISTS (SELECT 1 FROM chat_handovers h
     WHERE h.message_id = m.id AND (h.set_aside_at IS NOT NULL OR h.phase = 'cancelled'))";

/// Refuses to send or resend a message a handover gave up on.
pub(crate) fn require_not_closed_opening(
    connection: &Connection,
    message_id: &str,
) -> Result<(), Error> {
    let closed: bool = connection
        .prepare_cached(&format!(
            "SELECT EXISTS(SELECT 1 FROM chat_messages m WHERE m.id = ?1 AND {CLOSED_OPENING})"
        ))?
        .query_row([message_id], |row| row.get(0))?;
    if closed {
        return Err(Error::Chat(CLOSED_MESSAGE.to_owned()));
    }
    Ok(())
}

/// Holds for message `m` that opened a handover, accepted or not. What came before it
/// is another's session, and its words were reviewed for whoever took over, so no new
/// Chat is branched from it.
pub(crate) const OPENING: &str =
    "EXISTS (SELECT 1 FROM chat_handovers h WHERE h.message_id = m.id)";

pub(crate) fn require_not_opening(connection: &Connection, message_id: &str) -> Result<(), Error> {
    let opening: bool = connection
        .prepare_cached(&format!(
            "SELECT EXISTS(SELECT 1 FROM chat_messages m WHERE m.id = ?1 AND {OPENING})"
        ))?
        .query_row([message_id], |row| row.get(0))?;
    if opening {
        return Err(Error::Chat(
            "This message was written for a handoff, so it cannot be sent again or edited \
             into a new Chat. Write a new message instead."
                .to_owned(),
        ));
    }
    Ok(())
}

/// Settles the Chat's handover by what is saved of its attempt, for evidence whose own
/// write could not move it.
fn reconcile(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let Some(handover) = open(connection, chat_id)? else {
        return Ok(());
    };
    let saved = connection
        .query_row(
            "SELECT a.id, a.delivery, a.turn_id, a.detail FROM chat_handovers h
             JOIN chat_submission_attempts a ON a.id = h.attempt_id WHERE h.id = ?1",
            [&handover.id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    named::<ChatDelivery>(row, 1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((attempt, delivery, turn, detail)) = saved else {
        return Ok(());
    };
    let attempt = attempt.as_str();
    let evidence = match delivery {
        _ if turn.is_some() => Evidence::Accepted {
            attempt,
            turn: turn.as_deref(),
        },
        ChatDelivery::Acknowledged => Evidence::Accepted {
            attempt,
            turn: None,
        },
        ChatDelivery::NotDelivered | ChatDelivery::Rejected => Evidence::NotSent {
            attempt,
            reason: detail.as_deref(),
        },
        // Said once: saying it again would only be another change to look at.
        ChatDelivery::Uncertain if handover.phase == HandoverPhase::Sending => {
            Evidence::Uncertain { attempt }
        }
        ChatDelivery::Uncertain | ChatDelivery::Possible => return Ok(()),
    };
    settle_opening(connection, chat_id, evidence);
    Ok(())
}

fn row(connection: &Connection, handover_id: &str) -> Result<ChatHandover, Error> {
    read_one(connection, "id = ?1", [handover_id])?
        .ok_or_else(|| Error::Chat("that handoff was not found".to_owned()))
}

fn require_current(connection: &Connection, handover: &ChatHandover) -> Result<(), Error> {
    if handover.generation != workspace_generation(connection)? {
        return Err(Error::Chat("This handoff is no longer waiting.".to_owned()));
    }
    Ok(())
}

impl Workspace {
    /// The handover as the saved delivery evidence has it now. It sends nothing.
    pub fn reconcile_chat_handover(&mut self, handover_id: &str) -> Result<ChatHandover, Error> {
        self.chat_write(|connection| {
            let chat_id = row(connection, handover_id)?.chat_id;
            reconcile(connection, &chat_id)?;
            row(connection, handover_id)
        })
    }

    /// The person gives up on a message nobody can say arrived. From this write on it
    /// can no longer make the destination responsible, and it is never sent again. The
    /// Chat stays held until the destination's program is proven gone. A receipt saved
    /// first wins, and the accepted handover is the answer.
    pub fn set_aside_chat_handover(&mut self, handover_id: &str) -> Result<ChatHandover, Error> {
        self.chat_write(|connection| {
            let chat_id = row(connection, handover_id)?.chat_id;
            reconcile(connection, &chat_id)?;
            let handover = row(connection, handover_id)?;
            if handover.set_aside_at.is_some() {
                return Ok(handover);
            }
            let refused = |message: &str| Err(Error::Chat(message.to_owned()));
            match handover.phase {
                HandoverPhase::Unknown => {}
                HandoverPhase::Accepted | HandoverPhase::SetAside => return Ok(handover),
                HandoverPhase::Sending => {
                    return refused("The message is still being sent. Check again in a moment.");
                }
                HandoverPhase::Starting => {
                    return refused(
                        "The message did not arrive, so there is nothing to set aside.",
                    );
                }
                HandoverPhase::Waiting | HandoverPhase::Review => {
                    return refused("Nothing was sent yet. Cancel the handoff instead.");
                }
                HandoverPhase::Cancelled => return refused("This handoff was cancelled."),
            }
            require_current(connection, &handover)?;
            connection.execute(
                // Only a release that follows the decision proves the program gone.
                "UPDATE chat_handovers
                 SET set_aside_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'), released_at = NULL
                 WHERE id = ?1",
                [handover_id],
            )?;
            if let Some(message) = &handover.message_id {
                connection.execute(
                    "UPDATE chat_submission_attempts SET decision = 'discarded'
                     WHERE message_id = ?1 AND delivery IN ('possible', 'uncertain')
                       AND turn_id IS NULL",
                    [message],
                )?;
                log(connection, &chat_id, "message", message)?;
            }
            log(connection, &chat_id, "chat", &chat_id)?;
            trim(connection, &chat_id)?;
            row(connection, handover_id)
        })
    }

    /// Ends a set-aside handover once the release that followed the decision is saved:
    /// the source has the Chat again and the Queue stays paused.
    pub fn finish_set_aside_chat_handover(
        &mut self,
        handover_id: &str,
    ) -> Result<ChatHandover, Error> {
        self.chat_write(|connection| {
            let handover = row(connection, handover_id)?;
            if handover.phase == HandoverPhase::SetAside {
                return Ok(handover);
            }
            require_current(connection, &handover)?;
            let released = handover.settled_at.is_none()
                && handover.set_aside_at.is_some()
                && handover.released_at.is_some();
            if !released {
                return Err(Error::Chat(
                    "Work is still running in this Chat.".to_owned(),
                ));
            }
            let chat_id = handover.chat_id.as_str();
            claim::give_back(connection, &handover)?;
            held::hold(connection, &handover, Holding::ForDestination)?;
            // Nothing is written after this one, so its files go now.
            draft::discard_files(connection, handover_id)?;
            connection.execute(
                "UPDATE chat_handovers
                 SET phase = ?2, settled_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
                 WHERE id = ?1",
                params![handover_id, name(HandoverPhase::SetAside)?],
            )?;
            connection.execute("UPDATE chats SET queue_paused = 1 WHERE id = ?1", [chat_id])?;
            if let Some(message) = &handover.message_id {
                log(connection, chat_id, "message", message)?;
            }
            log(connection, chat_id, "chat", chat_id)?;
            trim(connection, chat_id)?;
            row(connection, handover_id)
        })
    }
}

/// The last time the one who would take over now was sent a request that may or may
/// not have reached them, since they last took the Chat over: the handover, and when.
pub(super) fn unconfirmed_request(
    connection: &Connection,
    next: &ChatHandover,
) -> Result<Option<(String, String)>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT h.id, COALESCE(h.set_aside_at, h.settled_at) FROM chat_handovers h
             JOIN chat_messages m ON m.id = h.message_id
             WHERE h.chat_id = ?1 AND (h.set_aside_at IS NOT NULL OR h.phase = 'cancelled')
               AND h.to_agent_id IS ?2 AND (?2 IS NOT NULL OR h.to_harness = ?3)
               AND h.rowid > COALESCE((
                   SELECT MAX(a.rowid) FROM chat_handovers a
                   WHERE a.chat_id = ?1 AND a.phase = 'accepted' AND a.to_agent_id IS ?2
                     AND (?2 IS NOT NULL OR a.to_harness = ?3)), 0)
             ORDER BY h.rowid DESC LIMIT 1",
        )?
        .query_row(
            params![next.chat_id, next.to.agent_id, next.to.harness],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}
