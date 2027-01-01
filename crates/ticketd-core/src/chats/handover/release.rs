//! Whether a held Chat's last work has ended, as the saved records and the program marks
//! tell it. The Chat host asks the same of its running program; release needs both.

use rusqlite::{Connection, params};

use super::{ChatHandover, HandoverPhase, read_one};
use crate::chats::{
    ChatBackgroundTask, background_tasks, journal::workspace_generation, log, name, trim,
};
use crate::{Error, Workspace};

/// What is saved of the work a Chat has not finished.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatReleaseRecords {
    pub active_turn: Option<String>,
    /// Native ID and title.
    pub sub_agents: Vec<(String, String)>,
    pub background_tasks: Vec<ChatBackgroundTask>,
    /// Message ID and the start of its text, for input nothing says was received or not.
    pub messages: Vec<(String, String)>,
    /// Call ID and target of a change that is being sent to a service.
    pub changes: Vec<(String, String)>,
    /// The outgoing planning Turn still has results or actions to settle.
    pub planning: bool,
    /// A program marked for the Chat may still be running.
    pub program: bool,
    /// The newest Turn, if it ended without a recorded result. It blocks nothing.
    pub lost_turn: Option<String>,
}

impl ChatReleaseRecords {
    /// Whether nothing here still runs or waits to be settled.
    pub fn settled(&self) -> bool {
        self.active_turn.is_none()
            && self.sub_agents.is_empty()
            && self.background_tasks.is_empty()
            && self.messages.is_empty()
            && self.changes.is_empty()
            && !self.planning
            && !self.program
    }
}

fn pairs(
    connection: &Connection,
    sql: &str,
    chat_id: &str,
) -> Result<Vec<(String, String)>, Error> {
    let mut query = connection.prepare(sql)?;
    Ok(query
        .query_map([chat_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

impl Workspace {
    pub fn chat_release_records(&self, chat_id: &str) -> Result<ChatReleaseRecords, Error> {
        // Read before the records: a program that exits in between only makes the
        // answer cautious.
        let program = self.chat_program_marks(chat_id)?.may_be_live()?;
        let mut records =
            crate::read_scope::run(&self.connection, |connection| saved(connection, chat_id))?;
        records.program = program;
        Ok(records)
    }

    /// Records that the Chat's last program is gone and nothing of its work is left.
    /// Approvals nobody answered close as not sent in the same write.
    pub fn record_chat_release(&mut self, handover_id: &str) -> Result<ChatHandover, Error> {
        let missing = || Error::Chat("that handoff was not found".into());
        let chat_id = self.chat_handover(handover_id)?.chat_id;
        let program = self.chat_program_marks(&chat_id)?.may_be_live()?;
        self.chat_write(|connection| {
            let pending = read_one(
                connection,
                "id = ?1 AND settled_at IS NULL AND generation = ?2",
                params![handover_id, workspace_generation(connection)?],
            )?
            .ok_or_else(missing)?;
            let chat_id = pending.chat_id.as_str();
            let mut records = saved(connection, chat_id)?;
            records.program = program;
            if !records.settled() {
                return Err(Error::Chat("Work is still running in this Chat.".into()));
            }
            crate::connector_calls::changes::close_waiting(connection, chat_id)?;
            // A handover already being sent is settled by whoever sent it.
            let phase = match pending.phase {
                HandoverPhase::Waiting => HandoverPhase::Review,
                phase => phase,
            };
            connection.execute(
                "UPDATE chat_handovers
                 SET released_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'), phase = ?2
                 WHERE id = ?1",
                params![handover_id, name(phase)?],
            )?;
            // Nothing runs now, so how it ended can be judged.
            if pending.phase == HandoverPhase::Waiting
                && let Some(why) = super::send::end_wait(connection, &pending)?
            {
                // A Stop drops the planned restart the hold kept.
                if why == super::HandoverWait::Stopped {
                    super::drop_restart(connection, chat_id)?;
                }
                super::send::hold(connection, handover_id, why, None)?;
            }
            log(connection, chat_id, "chat", chat_id)?;
            trim(connection, chat_id)?;
            read_one(connection, "id = ?1", [handover_id])?.ok_or_else(missing)
        })
    }
}

fn saved(connection: &Connection, chat_id: &str) -> Result<ChatReleaseRecords, Error> {
    let turns = pairs(
        connection,
        "SELECT id, state FROM chat_turns WHERE chat_id = ?1 ORDER BY position DESC LIMIT 1",
        chat_id,
    )?;
    let active: Vec<(String, String)> = pairs(
        connection,
        "SELECT id, state FROM chat_turns WHERE chat_id = ?1 AND state = 'active'",
        chat_id,
    )?;
    let tasks = background_tasks::read_all(connection, chat_id)?;
    Ok(ChatReleaseRecords {
        active_turn: active.into_iter().next().map(|(id, _)| id),
        sub_agents: pairs(
            connection,
            "SELECT s.native_id,
                    COALESCE(json_extract(s.payload, '$.description'),
                             json_extract(s.payload, '$.subagent_type'), 'A sub-agent')
             FROM chat_sub_agent_runs r JOIN chat_sub_agents s ON s.id = r.sub_agent_id
             WHERE r.chat_id = ?1 AND r.state = 'running' ORDER BY r.position",
            chat_id,
        )?,
        background_tasks: tasks
            .into_iter()
            .filter(|task| task.state.is_live())
            .collect(),
        messages: pairs(
            connection,
            "SELECT m.id, substr(m.text, 1, 120) FROM chat_messages m
             WHERE m.chat_id = ?1 AND m.role = 'user'
               AND EXISTS (SELECT 1 FROM chat_submission_attempts a WHERE a.message_id = m.id
                           AND a.delivery IN ('possible', 'uncertain') AND a.turn_id IS NULL)
               AND NOT EXISTS (SELECT 1 FROM chat_submission_attempts a WHERE a.message_id = m.id
                               AND (a.delivery = 'acknowledged' OR a.turn_id IS NOT NULL
                                    OR a.decision = 'discarded'))
             ORDER BY m.position",
            chat_id,
        )?,
        changes: pairs(
            connection,
            "SELECT id, target FROM connector_calls
             WHERE chat_id = ?1 AND state = 'sending' ORDER BY rowid",
            chat_id,
        )?,
        planning: connection.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM today_planning_turns t JOIN chat_handovers h ON h.chat_id = t.chat_id
                WHERE t.chat_id = ?1 AND t.state = 'working'
                    AND h.settled_at IS NULL AND h.phase IN ('waiting', 'review')
            )",
            [chat_id],
            |row| row.get(0),
        )?,
        program: false,
        lost_turn: turns
            .into_iter()
            .next()
            .filter(|(_, state)| state == "unknown")
            .map(|(id, _)| id),
    })
}
