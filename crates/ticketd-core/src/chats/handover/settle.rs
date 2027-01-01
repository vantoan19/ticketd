//! What the delivery of a handover's message says about the handover, and everything
//! that changes when it is accepted.

use rusqlite::{Connection, params};

use super::{
    ChatHandover, HandoverPhase, draft,
    held::{self, Holding},
    kinds, open,
};
use crate::chats::{background_tasks, log, name, sub_agents, trim};
use crate::{ContextSection, Error};

/// What was just learned about a delivery, or about the program it went to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Evidence<'a> {
    /// Acknowledged, or taken by the Turn named.
    Accepted {
        attempt: &'a str,
        turn: Option<&'a str>,
    },
    /// A Turn began in the Chat.
    TurnStarted {
        turn: &'a str,
        harness: &'a str,
    },
    /// Proven not to have arrived.
    NotSent {
        attempt: &'a str,
        reason: Option<&'a str>,
    },
    Uncertain {
        attempt: &'a str,
    },
    /// Contact was lost, which leaves a delivery that was open as uncertain.
    ContactLost,
}

/// Settles the Chat's handover by this evidence, if it is about the attempt the
/// handover sent. It runs inside the write that records the evidence and never fails
/// it: a handover left open is settled by the next evidence.
pub(crate) fn settle_opening(connection: &Connection, chat_id: &str, evidence: Evidence<'_>) {
    let settled =
        crate::write_scope::run_savepoint(connection, || settle(connection, chat_id, evidence));
    if let Err(error) = settled {
        tracing::warn!(chat_id, kind = ?error.kind(), "a handoff could not be settled");
    }
}

fn settle(connection: &Connection, chat_id: &str, evidence: Evidence<'_>) -> Result<(), Error> {
    let Some(handover) = open(connection, chat_id)? else {
        return Ok(());
    };
    let sent: Option<String> = connection.query_row(
        "SELECT attempt_id FROM chat_handovers WHERE id = ?1",
        [&handover.id],
        |row| row.get(0),
    )?;
    // Given up on: a receipt is still kept on the message, and moves nothing.
    let Some(sent) = sent.filter(|_| handover.set_aside_at.is_none()) else {
        return Ok(());
    };
    let ours = |attempt: &str| {
        attempt == sent
            && matches!(
                handover.phase,
                HandoverPhase::Sending | HandoverPhase::Unknown
            )
    };
    match evidence {
        Evidence::Accepted { attempt, turn } if ours(attempt) => {
            accept(connection, &handover, attempt, turn)
        }
        Evidence::TurnStarted { turn, harness }
            if ours(&sent) && harness == handover.to.harness =>
        {
            accept(connection, &handover, &sent, Some(turn))
        }
        // The destination is still to be closed before the source has the Chat again.
        Evidence::NotSent { attempt, reason } if ours(attempt) => {
            connection.execute(
                "UPDATE chat_handovers SET phase = ?2, refusal = ?3 WHERE id = ?1",
                params![
                    handover.id,
                    name(HandoverPhase::Starting)?,
                    reason.unwrap_or("The message did not arrive.")
                ],
            )?;
            log(connection, chat_id, "chat", chat_id)?;
            Ok(())
        }
        Evidence::Uncertain { attempt } if ours(attempt) => uncertain(connection, &handover),
        Evidence::ContactLost if ours(&sent) => {
            let lost: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_submission_attempts
                 WHERE id = ?1 AND delivery = 'uncertain')",
                [&sent],
                |row| row.get(0),
            )?;
            if lost {
                uncertain(connection, &handover)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn uncertain(connection: &Connection, handover: &ChatHandover) -> Result<(), Error> {
    connection.execute(
        "UPDATE chat_handovers SET phase = ?2 WHERE id = ?1",
        params![handover.id, name(HandoverPhase::Unknown)?],
    )?;
    log(connection, &handover.chat_id, "chat", &handover.chat_id)?;
    Ok(())
}

/// The destination has the message: it is responsible from here, and both Agents'
/// earlier sessions in this Chat are closed for good.
fn accept(
    connection: &Connection,
    handover: &ChatHandover,
    attempt: &str,
    turn: Option<&str>,
) -> Result<(), Error> {
    let chat_id = handover.chat_id.as_str();
    let message = handover.message_id.as_deref();
    connection.execute(
        "UPDATE chat_handovers SET
             phase = ?2, settled_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'),
             accepted_turn_id = ?3, continue_at = NULL, refusal = NULL,
             position = (SELECT position FROM chat_messages WHERE id = ?4)
         WHERE id = ?1",
        params![handover.id, name(HandoverPhase::Accepted)?, turn, message],
    )?;
    draft::discard_files(connection, &handover.id)?;
    close_sessions(connection, handover)?;
    kinds::accepted(connection, handover)?;
    // Facts told to an earlier session of this Agent are not in the new one.
    if let Some(participant) = &handover.to.participant {
        connection.execute(
            "INSERT INTO chat_session_resets (chat_id, participant, receipt_rowid)
             SELECT ?1, ?2, COALESCE(MAX(rowid), 0) FROM chat_context_receipts
             WHERE chat_id = ?1 AND participant = ?2 AND attempt_id <> ?3
             ON CONFLICT (chat_id, participant)
             DO UPDATE SET receipt_rowid = excluded.receipt_rowid",
            params![chat_id, participant, attempt],
        )?;
    }
    // What was still to be told to the outgoing side is never told to the next one.
    connection.execute(
        "DELETE FROM chat_later_notes WHERE chat_id = ?1 AND call_id IN (
             SELECT id FROM connector_calls WHERE chat_id = ?1
               AND CASE WHEN ?2 IS NULL THEN participant_id IS NULL
                   ELSE participant_id = ?2 OR substr(participant_id, 1, length(?2) + 1) = ?2 || '/'
               END)",
        params![chat_id, handover.from.agent_id],
    )?;
    sub_agents::set_notice(connection, chat_id, &[])?;
    background_tasks::set_notice(connection, chat_id, &[])?;
    connection.execute(
        "UPDATE chats SET continue_at = NULL WHERE id = ?1",
        [chat_id],
    )?;
    // Everything older now waits for the person one by one, so the Queue runs again
    // unless they pressed Stop meanwhile.
    held::hold(connection, handover, Holding::ForSource)?;
    connection.execute(
        "UPDATE chats SET queue_paused = (SELECT stopped FROM chat_handovers WHERE id = ?2)
         WHERE id = ?1",
        params![chat_id, handover.id],
    )?;
    if let Some(message) = message {
        log(connection, chat_id, "message", message)?;
    }
    log(connection, chat_id, "chat", chat_id)?;
    trim(connection, chat_id)
}

/// Closes the sessions the leaving and the arriving Agent had before the claim. The
/// destination's new session came later and stays.
fn close_sessions(connection: &Connection, handover: &ChatHandover) -> Result<(), Error> {
    let chat_id = handover.chat_id.as_str();
    if handover.from.harness != handover.to.harness
        && handover.to.harness == "codex"
        && handover.to.account_id.is_none()
    {
        // A system Codex session has no account binding to prove that it is safe
        // to resume after returning. Leave sessions under named profiles alone.
        connection.execute(
            "UPDATE chat_session_participants SET participant = participant || '#retired'
             WHERE chat_id = ?1 AND participant NOT LIKE '%#retired'
               AND session_id IN (
                   SELECT s.id FROM chat_sessions s
                   JOIN chat_handovers h ON h.id = ?2
                   WHERE s.position <= h.sessions_through
                     AND s.harness = 'codex' AND s.codex_account IS NULL)",
            params![chat_id, handover.id],
        )?;
    }
    for agent in [&handover.from.agent_id, &handover.to.agent_id] {
        // The ordinary Agent's sessions have no participant: give each a closed one.
        let Some(agent) = agent else {
            connection.execute(
                "INSERT INTO chat_session_participants (session_id, chat_id, participant)
                 SELECT s.id, s.chat_id, '#retired' FROM chat_sessions s
                 JOIN chat_handovers h ON h.id = ?2
                 WHERE s.chat_id = ?1 AND s.position <= h.sessions_through
                   AND NOT EXISTS (SELECT 1 FROM chat_session_participants p
                                   WHERE p.session_id = s.id)",
                params![chat_id, handover.id],
            )?;
            continue;
        };
        connection.execute(
            "UPDATE chat_session_participants SET participant = participant || '#retired'
             WHERE chat_id = ?1
               AND (participant = ?2 OR substr(participant, 1, length(?2) + 1) = ?2 || '/')
               AND participant NOT LIKE '%#retired'
               AND session_id IN (
                   SELECT s.id FROM chat_sessions s JOIN chat_handovers h ON h.id = ?3
                   WHERE s.position <= h.sessions_through)",
            params![chat_id, agent, handover.id],
        )?;
    }
    Ok(())
}

/// The sections the handover's own message was reviewed with.
pub(super) fn frozen(connection: &Connection, id: &str) -> Result<Vec<ContextSection>, Error> {
    let saved: Option<String> = connection.query_row(
        "SELECT sections FROM chat_handovers WHERE id = ?1",
        [id],
        |row| row.get(0),
    )?;
    Ok(match saved {
        Some(saved) => serde_json::from_str(&saved)?,
        None => Vec::new(),
    })
}
