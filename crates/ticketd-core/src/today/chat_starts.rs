use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{TodayAction, TodayDelegation, TodayRecordKind, TodayTarget, TodayTodo, invalid};
use crate::chats::journal::workspace_generation;
use crate::format::{ChangeToken, Table, named::Migration};
use crate::{ChatTurnState, Error, Workspace, provenance};

pub(super) const MIGRATION: Migration = Migration {
    id: "today.chat_starts",
    requires: &["today-todos"],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE today_chat_starts (
                 request_id TEXT PRIMARY KEY NOT NULL, todo_id TEXT NOT NULL,
                 plan TEXT NOT NULL, chat_id TEXT UNIQUE REFERENCES chats(id) ON DELETE CASCADE
             );
             CREATE INDEX today_chat_starts_todo ON today_chat_starts(todo_id);",
        )?;
        Ok(())
    },
    tables: &[Table::omitted(
        "today_chat_starts",
        "device-local associations between delegated to-dos and their Chats",
        ChangeToken::Moves,
    )],
};

pub(super) const REVISIONS: Migration = Migration {
    id: "today.chat_start_revisions",
    requires: &["today.chat_starts"],
    apply: |tx| {
        tx.execute(
            "ALTER TABLE today_chat_starts ADD COLUMN row_revision TEXT",
            [],
        )?;
        Ok(())
    },
    tables: &[],
};

pub(super) const PENDING_MOVES: Migration = Migration {
    id: "today.chat_start_pending_moves",
    requires: &["today.chat_start_revisions"],
    apply: |tx| {
        tx.execute(
            "ALTER TABLE today_chat_starts ADD COLUMN pending_bucket TEXT",
            [],
        )?;
        Ok(())
    },
    tables: &[],
};

pub(super) const RETRY_REQUESTS: Migration = Migration {
    id: "today.chat_start_retry_requests",
    requires: &["today.chat_start_revisions"],
    apply: |tx| {
        tx.execute(
            "ALTER TABLE today_chat_starts ADD COLUMN reuses_request TEXT
                 REFERENCES today_chat_starts(request_id) ON DELETE CASCADE",
            [],
        )?;
        Ok(())
    },
    tables: &[],
};

/// Where the to-do a Chat was given stands, for a change of who works in that Chat.
pub(crate) enum TodayWork {
    Open,
    Answered,
    /// Why it cannot be carried on any more, as a sentence.
    Over(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct TodayChatStart {
    pub todo_id: String,
    pub chat_id: Option<String>,
    pub row_revision: Option<String>,
    pub reuses_request: Option<String>,
    /// The desktop's frozen launch arguments, for idempotent Chat creation.
    pub plan: String,
}

impl Workspace {
    /// Keep replies available to the live ticket projection while today's automatic tick can
    /// be withdrawn by reopening the ticket.
    pub fn today_reply_available(&self, row: &str, ended_at: &str) -> Result<bool, Error> {
        let Some(todo) =
            super::load_todo(&self.connection, row)?.filter(|todo| todo.deleted_at.is_none())
        else {
            return Ok(false);
        };
        let source = self.today_source(&todo.target)?;
        if source.missing || source.trashed || source.archived {
            return Ok(false);
        }
        let today = if source.status.is_some() {
            Some(self.today_day(chrono::Local::now())?.to_string())
        } else {
            None
        };
        Ok(!self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM today_ticks WHERE todo_id = ?1
               AND json_extract(payload, '$.done') = 1
               AND (day IS NOT ?3 OR COALESCE(json_extract(payload, '$.automatic'), 0) = 0)
               AND julianday(json_extract(payload, '$.updated_at')) >= julianday(?2))",
            params![row, ended_at, today],
            |row| row.get::<_, bool>(0),
        )?)
    }

    pub fn today_todo_for_start(&self, row: &str) -> Result<TodayTodo, Error> {
        let todo = self.find_todo(row)?;
        let source = self.today_source(&todo.target)?;
        if let Some(owner) = &todo.delegation
            && !owner.answered
            && owner.device_id != workspace_generation(&self.connection)?
        {
            return Err(invalid(
                "this to-do was given to an agent on another computer",
            ));
        }
        if source.trashed || source.missing || source.archived {
            return Err(invalid("the to-do’s record is unavailable"));
        }
        if source.blocked {
            return Err(invalid("the ticket has open blockers"));
        }
        if source.status.is_some_and(|status| {
            !matches!(status, crate::Status::Todo | crate::Status::InProgress)
        }) {
            return Err(invalid("the ticket is no longer available to start"));
        }
        if let super::TodayBucket::Date(day) = todo.bucket
            && self
                .latest_tick(&todo)?
                .is_some_and(|tick_day| tick_day >= day)
        {
            return Err(invalid("the to-do is already done"));
        }
        match &todo.target {
            TodayTarget::Text { .. }
            | TodayTarget::Record {
                kind: TodayRecordKind::Ticket,
                ..
            } => {}
            _ => return Err(invalid("only a ticket or a written to-do can be delegated")),
        }
        Ok(todo)
    }

    pub fn check_today_start_revision(
        &self,
        row: &str,
        revision: Option<&str>,
    ) -> Result<TodayTodo, Error> {
        let todo = self.today_todo_for_start(row)?;
        if revision.is_some_and(|revision| revision != todo.revision) {
            return Err(invalid("the to-do changed before it could be given"));
        }
        Ok(todo)
    }

    pub fn check_today_start(
        &self,
        request: Uuid,
        row: &str,
        recipient: &super::PlanningHelper,
        revision: Option<&str>,
        own_chat: Option<&str>,
        earlier_chat: Option<&str>,
    ) -> Result<TodayTodo, Error> {
        let todo = self.check_today_start_revision(row, revision)?;
        self.check_chat_suggestion_start(request, &todo, recipient, earlier_chat)?;
        let outstanding = todo
            .delegation
            .as_ref()
            .is_some_and(|owner| !owner.answered);
        let handoff = if let Some(earlier) = earlier_chat {
            let chat = self.chat(earlier)?;
            if chat.trashed || chat.archived {
                return Err(invalid("the earlier Chat is unavailable"));
            }
            if chat.active_turn.is_some() || chat.continue_at.is_some() {
                return Err(invalid("the earlier Chat is still working"));
            }
            // A bound launch does not own the to-do until its input is admitted.
            let previous = self.latest_admitted_today_worker(&todo.id, own_chat)?;
            if previous.as_ref().is_some_and(|chat| chat != earlier) {
                return Err(invalid("this to-do was already given to another agent"));
            }
            if previous.is_some() {
                let background_working = self.connection.query_row(
                    "SELECT EXISTS(
                        SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = ?1 AND state = 'running'
                        UNION ALL
                        SELECT 1 FROM chat_background_tasks WHERE chat_id = ?1 AND state = 'running'
                     )",
                    [earlier],
                    |row| row.get::<_, bool>(0),
                )?;
                if background_working
                    || (outstanding
                        && !self
                            .chat_latest_turn(earlier)?
                            .is_some_and(|turn| turn.state == ChatTurnState::Failed))
                    || (!chat.queue_paused && !self.chat_queue(earlier)?.is_empty())
                {
                    return Err(invalid(
                        "the earlier Chat is no longer waiting for a replacement",
                    ));
                }
                Some(earlier)
            } else {
                None
            }
        } else {
            None
        };
        let own_delegation = if let Some(chat) = own_chat {
            self.latest_today_chat_start(&todo.id)?
                .is_some_and(|launch| {
                    launch.chat_id.as_deref() == Some(chat)
                        && launch.row_revision.as_deref() == Some(todo.revision.as_str())
                })
        } else {
            false
        };
        if !own_delegation && handoff.is_none() && outstanding {
            return Err(invalid("an agent is already working on this to-do"));
        }
        if let TodayTarget::Record { id, .. } = &todo.target {
            self.check_ticket_start(id, own_chat, handoff, None, None)?;
        }
        Ok(todo)
    }

    /// Check the latest ticket state after opening the app, excluding its own pending Chat.
    /// Assign and start can deliberately add a different Agent to a ticket.
    pub fn check_ticket_start(
        &self,
        ticket: &str,
        own_chat: Option<&str>,
        handoff_chat: Option<&str>,
        collaborator: Option<&str>,
        expected_status: Option<crate::Status>,
    ) -> Result<(), Error> {
        self.check_ticket_start_with_visit(
            ticket,
            own_chat,
            handoff_chat,
            collaborator,
            expected_status,
            None,
        )
    }

    /// A person may start configured work with open blockers, on the visit they saw.
    pub fn check_ticket_start_with_visit(
        &self,
        ticket: &str,
        own_chat: Option<&str>,
        handoff_chat: Option<&str>,
        collaborator: Option<&str>,
        expected_status: Option<crate::Status>,
        visit: Option<&str>,
    ) -> Result<(), Error> {
        if let Some(visit) = visit {
            let reference: String = self.connection.query_row(
                "SELECT reference FROM tickets WHERE id = ?1",
                [ticket],
                |row| row.get(0),
            )?;
            let current = self.show_ticket(&reference)?;
            if crate::workflow_chat_task(&current).is_none_or(|(current, _)| current != visit) {
                return Err(Error::TicketChanged(reference));
            }
        }
        let idle = super::choices::idle_ticket_sql("?2", "NULL", "?4");
        let sql = format!(
            "SELECT EXISTS(SELECT 1 FROM tickets t WHERE t.id = ?1 AND t.trashed = 0
             AND (t.status = ?6 OR (?6 IS NULL AND t.status IN ('Todo', 'In progress') AND NOT {}))
             AND (?7 OR NOT EXISTS(SELECT 1 FROM dependencies d JOIN tickets b ON b.id = d.blocker_id
                            WHERE d.dependent_id = t.id AND (?4 IS NULL OR b.trashed = 0) AND {}))
             AND {idle}
             AND NOT EXISTS(SELECT 1 FROM today_todos x
                            WHERE json_extract(x.payload, '$.target.kind') = 'ticket'
                              AND json_extract(x.payload, '$.target.id') = t.id
                              AND json_extract(x.payload, '$.deleted_at') IS NULL
                              AND json_type(x.payload, '$.delegation') = 'object'
                              AND COALESCE(json_extract(x.payload, '$.delegation.answered'), 0) = 0
                              AND NOT EXISTS (
                                  SELECT 1 FROM today_chat_starts own WHERE own.chat_id IN (?2, ?3)
                                    AND own.todo_id = x.id
                              )
                              AND (?4 IS NULL
                                OR json_extract(x.payload, '$.delegation.device_id') IS NOT ?5
                                OR json_extract(x.payload, '$.delegation.agent_id') IS NULL
                                OR json_extract(x.payload, '$.delegation.agent_id') = ?4)))",
            crate::source::held_sql("t.id"),
            crate::readiness::unresolved_sql("b.status"),
        );
        if !self.connection.query_row(
            &sql,
            params![
                ticket,
                own_chat,
                handoff_chat,
                collaborator,
                workspace_generation(&self.connection)?,
                expected_status.map(|status| status.to_string()),
                visit.is_some(),
            ],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(invalid(
                "the ticket is unavailable or an agent is already working on it",
            ));
        }
        Ok(())
    }

    pub fn today_chat_start(&self, request: Uuid) -> Result<Option<TodayChatStart>, Error> {
        self.connection
            .query_row(
                "SELECT todo_id, chat_id, plan, row_revision, reuses_request FROM today_chat_starts WHERE request_id = ?1",
                [request.to_string()],
                |row| {
                    Ok(TodayChatStart {
                        todo_id: row.get(0)?,
                        chat_id: row.get(1)?,
                        plan: row.get(2)?,
                        row_revision: row.get(3)?,
                        reuses_request: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(Error::from)
    }

    fn latest_admitted_today_worker(
        &self,
        row: &str,
        own_chat: Option<&str>,
    ) -> Result<Option<String>, Error> {
        self.connection
            .query_row(
                "SELECT s.chat_id FROM today_chat_starts s
                 JOIN chats c ON c.id = s.chat_id
                 WHERE s.todo_id = ?1 AND c.trashed = 0 AND s.chat_id IS NOT ?2
                   AND EXISTS(SELECT 1 FROM chat_messages m WHERE m.chat_id = s.chat_id
                              AND m.role = 'user')
                 ORDER BY s.rowid DESC LIMIT 1",
                params![row, own_chat],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::from)
    }

    /// The last start whose Chat has not been discarded.
    pub fn latest_today_chat_start(&self, row: &str) -> Result<Option<TodayChatStart>, Error> {
        self.connection
            .query_row(
                "SELECT s.todo_id, s.chat_id, s.plan, s.row_revision FROM today_chat_starts s
             JOIN chats c ON c.id = s.chat_id WHERE s.todo_id = ?1 AND c.trashed = 0
             ORDER BY s.rowid DESC LIMIT 1",
                [row],
                |row| {
                    Ok(TodayChatStart {
                        todo_id: row.get(0)?,
                        chat_id: row.get(1)?,
                        plan: row.get(2)?,
                        row_revision: row.get(3)?,
                        reuses_request: None,
                    })
                },
            )
            .optional()
            .map_err(Error::from)
    }

    pub fn save_today_chat_start(
        &mut self,
        request: Uuid,
        row: &str,
        plan: &str,
        revision: &str,
    ) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            let todo = workspace.check_today_start_revision(row, Some(revision))?;
            let day = workspace.today_day(chrono::Local::now())?;
            let pending = match todo.bucket {
                super::TodayBucket::Date(date) if date <= day => None,
                bucket => Some(serde_json::to_string(&bucket)?),
            };
            workspace.connection.execute(
                "INSERT INTO today_chat_starts (request_id, todo_id, plan, row_revision, pending_bucket)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![request.to_string(), row, plan, revision, pending],
            )?;
            Ok(())
        })
    }

    pub fn save_today_chat_retry(
        &mut self,
        request: Uuid,
        original: Uuid,
        row: &str,
        plan: &str,
        revision: &str,
    ) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            workspace.check_today_start_revision(row, Some(revision))?;
            let saved = workspace.connection.execute(
                "INSERT INTO today_chat_starts (request_id, todo_id, plan, row_revision, reuses_request)
                 SELECT ?1, todo_id, ?4, row_revision, request_id FROM today_chat_starts
                 WHERE request_id = ?2 AND todo_id = ?3 AND row_revision = ?5 AND chat_id IS NOT NULL",
                params![request.to_string(), original.to_string(), row, plan, revision],
            )?;
            if saved != 1 {
                return Err(Error::RequestConflict(request.to_string()));
            }
            Ok(())
        })
    }

    pub fn bind_today_chat_start(&mut self, request: Uuid, chat_id: &str) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            let updated = workspace.connection.execute(
                "UPDATE today_chat_starts SET chat_id = ?2
                 WHERE request_id = ?1 AND (chat_id IS NULL OR chat_id = ?2)",
                params![request.to_string(), chat_id],
            )?;
            if updated == 0 {
                return Err(Error::RequestConflict(request.to_string()));
            }
            Ok(())
        })
    }

    /// The to-do and whether the worker has spoken. A question or permission
    /// still has to be shown, even when it comes before any text.
    pub fn today_chat_rows(&self) -> Result<HashMap<String, (String, bool)>, Error> {
        self.today_chat_rows_matching(false)
    }

    /// Only handoffs still waiting to move a to-do need a speech check on refresh.
    pub fn pending_today_chat_rows(&self) -> Result<HashMap<String, (String, bool)>, Error> {
        self.today_chat_rows_matching(true)
    }

    fn today_chat_rows_matching(
        &self,
        pending_only: bool,
    ) -> Result<HashMap<String, (String, bool)>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT s.chat_id, s.todo_id,
                    EXISTS (SELECT 1 FROM chat_messages m WHERE m.chat_id = s.chat_id
                            AND m.role = 'assistant' AND LENGTH(TRIM(m.text)) > 0)
                    OR EXISTS (SELECT 1 FROM chat_turns t WHERE t.chat_id = s.chat_id
                               AND t.state = 'completed')
             FROM today_chat_starts s WHERE s.chat_id IS NOT NULL
               AND (NOT ?1 OR s.pending_bucket IS NOT NULL)",
        )?;
        let rows = statement.query_map([pending_only], |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
        })?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// The to-do this Chat was started for, and where it stands.
    pub(crate) fn today_work_of_chat(
        &self,
        chat_id: &str,
    ) -> Result<Option<(String, TodayWork)>, Error> {
        let Some(row) = self
            .connection
            .prepare_cached("SELECT todo_id FROM today_chat_starts WHERE chat_id = ?1")?
            .query_row([chat_id], |stored| stored.get::<_, String>(0))
            .optional()?
        else {
            return Ok(None);
        };
        let work = self.today_work(&row, chat_id)?;
        Ok(Some((row, work)))
    }

    fn today_work(&self, row: &str, chat_id: &str) -> Result<TodayWork, Error> {
        let over = |reason: &str| Ok(TodayWork::Over(reason.to_owned()));
        let Some(todo) =
            super::load_todo(&self.connection, row)?.filter(|todo| todo.deleted_at.is_none())
        else {
            return over("The to-do was deleted.");
        };
        let Some(owner) = &todo.delegation else {
            return over("The to-do was taken back.");
        };
        if self.newest_today_chat(row)?.as_deref() != Some(chat_id) {
            return over("The to-do was given to another Chat.");
        }
        if owner.device_id != workspace_generation(&self.connection)? {
            return over("The to-do was given to an agent on another computer.");
        }
        // Not the rules of a start: the question is whether the work is still owed.
        if owner.answered {
            return Ok(TodayWork::Answered);
        }
        let source = self.today_source(&todo.target)?;
        if source.trashed || source.missing || source.archived {
            return over("The to-do’s record is unavailable.");
        }
        match source.status {
            Some(crate::Status::Canceled) => return over("The ticket was canceled."),
            Some(crate::Status::Duplicate) => {
                return over("The ticket was marked as a duplicate.");
            }
            _ => {}
        }
        if let super::TodayBucket::Date(day) = todo.bucket
            && let Some(tick_day) = self.latest_tick(&todo)?
            && tick_day >= day
        {
            return match super::load_tick(&self.connection, &todo.id, tick_day)? {
                // Done ticked it: the Agent at work did that, and its answer is still to come.
                Some(tick) if tick.automatic => Ok(TodayWork::Answered),
                _ => over("The to-do is already done."),
            };
        }
        Ok(TodayWork::Open)
    }

    fn newest_today_chat(&self, row: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT chat_id FROM today_chat_starts WHERE todo_id = ?1 AND chat_id IS NOT NULL ORDER BY rowid DESC LIMIT 1",
            )?
            .query_row([row], |stored| stored.get(0))
            .optional()?)
    }

    /// Who the to-do names once its Chat changed hands: the Agent responsible there, or
    /// the Harness where no Agent is. `None` while nothing was handed over.
    fn today_worker(&self, chat_id: &str) -> Result<Option<(Option<String>, String)>, Error> {
        let Some(owner) = self.chat_handed_to(chat_id)? else {
            return Ok(None);
        };
        if let Some(agent) = owner.agent {
            return Ok(Some((Some(agent.id), agent.name)));
        }
        let harness = self.chat(chat_id)?.harness;
        let name =
            crate::harnesses::descriptor(&harness).map_or(harness.as_str(), |harness| harness.name);
        Ok(Some((None, name.to_owned())))
    }

    /// Returns a to-do whose Chat the person stopped, and names the new worker of one
    /// whose Chat changed hands. A stopped Chat may not have spoken and therefore may
    /// never appear in the Chat list.
    pub fn settle_stopped_today_delegations(&mut self) -> Result<bool, Error> {
        self.settle_stopped_today(None)
    }

    /// The same for one Chat, when what held its to-do back has just ended.
    pub(crate) fn settle_stopped_today_delegation(&mut self, chat_id: &str) -> Result<bool, Error> {
        self.settle_stopped_today(Some(chat_id))
    }

    fn settle_stopped_today(&mut self, only: Option<&str>) -> Result<bool, Error> {
        let rows = {
            let mut statement = self.connection.prepare_cached(
                "SELECT start.todo_id, start.chat_id FROM today_chat_starts start
                 JOIN today_todos todo ON todo.id = start.todo_id
                 JOIN chat_turns turn ON turn.position = (
                     SELECT latest.position FROM chat_turns latest WHERE latest.chat_id = start.chat_id
                     ORDER BY latest.position DESC LIMIT 1
                 ) AND turn.chat_id = start.chat_id
                 WHERE (turn.ending = 'stopped_by_person' OR EXISTS (
                         SELECT 1 FROM chat_handovers h
                         WHERE h.chat_id = start.chat_id AND h.phase = 'accepted'))
                   AND json_extract(todo.payload, '$.delegation.device_id') = ?1
                   AND json_extract(todo.payload, '$.deleted_at') IS NULL
                   AND (?2 IS NULL OR start.chat_id = ?2)",
            )?;
            let device = workspace_generation(&self.connection)?;
            statement
                .query_map(params![device, only], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut changed = false;
        for (row, chat) in rows {
            changed |= self.settle_today_delegation(&row, &chat, None, true)?;
        }
        Ok(changed)
    }

    /// Publish only the current local start’s outcome, keeping Chat data on this device.
    pub fn settle_today_delegation(
        &mut self,
        row: &str,
        chat_id: &str,
        answer_turn: Option<&str>,
        stopped: bool,
    ) -> Result<bool, Error> {
        let settlement = |workspace: &Self| {
            workspace.today_delegation_settlement(row, chat_id, answer_turn, stopped)
        };
        if self.read(settlement)?.is_none() {
            return Ok(false);
        }
        self.in_write_scope(|workspace| {
            // The ownership check and sync update share this write scope.
            let Some(action) = settlement(workspace)? else {
                return Ok(false);
            };
            workspace.apply_today(action)?;
            Ok(true)
        })
    }

    fn today_delegation_settlement(
        &self,
        row: &str,
        chat_id: &str,
        answer_turn: Option<&str>,
        stopped: bool,
    ) -> Result<Option<TodayAction>, Error> {
        if self.newest_today_chat(row)?.as_deref() != Some(chat_id) {
            return Ok(None);
        }
        let Some(todo) =
            super::load_todo(&self.connection, row)?.filter(|todo| todo.deleted_at.is_none())
        else {
            return Ok(None);
        };
        let Some(mut owner) = todo.delegation else {
            return Ok(None);
        };
        if owner.device_id != workspace_generation(&self.connection)? {
            return Ok(None);
        }
        let chat = self.chat(chat_id)?;
        let turn = self.chat_latest_turn(chat_id)?;
        // A Turn of the program a handover replaced says nothing about the work now.
        let program = self.chat_program_position(chat_id)?;
        let turn = turn.filter(|turn| turn.position > program);
        // While the Chat changes hands, a Stop of the outgoing Turn returns nothing yet.
        let returned = chat.trashed
            || (stopped
                && chat.active_turn.is_none()
                && !self.chat_work_waits(chat_id)?
                && turn
                    .as_ref()
                    .is_some_and(|turn| turn.ending.as_deref() == Some("stopped_by_person")));
        let answered = !returned
            && answer_turn.is_some_and(|id| {
                chat.active_turn.is_none()
                    && turn
                        .as_ref()
                        .is_some_and(|turn| turn.id == id && turn.state == ChatTurnState::Completed)
            });
        // A running Turn takes an earlier answer back; a quiet Chat keeps what it said.
        let answered = answered || (chat.active_turn.is_none() && owner.answered);
        let renamed = match self.today_worker(chat_id)? {
            Some((agent_id, agent_label))
                if (&agent_id, &agent_label) != (&owner.agent_id, &owner.agent_label) =>
            {
                owner.agent_id = agent_id;
                owner.agent_label = agent_label;
                true
            }
            _ => false,
        };
        if !returned && !renamed && owner.answered == answered {
            return Ok(None);
        }
        owner.answered = answered;
        Ok(Some(TodayAction::Delegate {
            row: row.to_owned(),
            delegation: (!returned).then_some(owner),
        }))
    }

    fn pending_today_delegation(
        &self,
        row: &str,
        chat_id: &str,
    ) -> Result<Option<(String, TodayTodo)>, Error> {
        let Some(pending) = self
            .connection
            .prepare_cached(
                "SELECT pending_bucket FROM today_chat_starts
                 WHERE todo_id = ?1 AND chat_id = ?2 AND pending_bucket IS NOT NULL",
            )?
            .query_row(params![row, chat_id], |stored| stored.get(0))
            .optional()?
        else {
            return Ok(None);
        };
        let latest = self.latest_today_chat_start(row)?;
        if latest.and_then(|launch| launch.chat_id).as_deref() != Some(chat_id) {
            return Ok(None);
        }
        let Some(todo) =
            super::load_todo(&self.connection, row)?.filter(|todo| todo.deleted_at.is_none())
        else {
            return Ok(None);
        };
        let device = workspace_generation(&self.connection)?;
        if todo
            .delegation
            .as_ref()
            .is_none_or(|owner| owner.device_id != device)
        {
            return Ok(None);
        }
        Ok(Some((pending, todo)))
    }

    /// A future to-do moves only after its current local Chat starts responding.
    pub fn confirm_today_delegation(&mut self, row: &str, chat_id: &str) -> Result<bool, Error> {
        if self
            .read(|workspace| workspace.pending_today_delegation(row, chat_id))?
            .is_none()
        {
            return Ok(false);
        }
        self.in_immediate_write(|workspace| {
            let Some((pending, todo)) = workspace.pending_today_delegation(row, chat_id)? else {
                return Ok(false);
            };
            workspace.connection.execute(
                "UPDATE today_chat_starts SET pending_bucket = NULL WHERE chat_id = ?1",
                [chat_id],
            )?;
            if pending != serde_json::to_string(&todo.bucket)? {
                return Ok(false);
            }
            let today = workspace.today_day(chrono::Local::now())?;
            if matches!(todo.bucket, super::TodayBucket::Date(day) if day <= today) {
                return Ok(false);
            }
            workspace.apply_today(TodayAction::Change {
                row: row.to_owned(),
                words: None,
                note: None,
                day: Some(super::TodayBucket::Date(today)),
                tomorrow: false,
                before: None,
                after: None,
            })?;
            if let TodayTarget::Record {
                kind: TodayRecordKind::Ticket,
                id,
            } = &todo.target
            {
                super::reconcile_today_ticket(&workspace.connection, id)?;
            }
            Ok(true)
        })
    }

    pub fn record_today_delegation(
        &mut self,
        request: Uuid,
        row: &str,
        agent_id: Option<String>,
        agent_label: &str,
    ) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            let Some(start) = workspace.today_chat_start(request)? else {
                return Err(Error::RequestConflict(request.to_string()));
            };
            let todo = workspace.find_todo(row)?;
            if start.todo_id != todo.id
                || start
                    .row_revision
                    .as_ref()
                    .is_some_and(|saved| saved != &todo.revision)
            {
                return Err(invalid("the to-do changed while the Chat was starting"));
            }
            let delegation = TodayDelegation {
                agent_id,
                agent_label: agent_label.to_owned(),
                device_id: workspace_generation(&workspace.connection)?,
                device_label: crate::sync::known_desktop_name(&workspace.connection)?
                    .unwrap_or_else(|| "This computer".into()),
                since: provenance::now(&workspace.connection)?,
                answered: false,
            };
            if todo.delegation.as_ref().is_some_and(|previous| {
                !previous.answered
                    && previous.agent_id == delegation.agent_id
                    && previous.agent_label == delegation.agent_label
                    && previous.device_id == delegation.device_id
            }) {
                return Ok(());
            }
            let change = workspace.apply_today(TodayAction::Delegate {
                row: row.to_owned(),
                delegation: Some(delegation),
            })?;
            workspace.connection.execute(
                "UPDATE today_chat_starts SET row_revision = ?2 WHERE request_id = ?1",
                params![request.to_string(), change.todo.revision],
            )?;
            Ok(())
        })
    }
}
