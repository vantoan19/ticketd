use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{TodayAction, TodayDelegation, TodayRecordKind, TodayTarget, TodayTodo, invalid};
use crate::chats::journal::workspace_generation;
use crate::format::{ChangeToken, Table, named::Migration};
use crate::{ChatTurnState, Error, Workspace, WriteRequest, provenance};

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

#[derive(Debug, PartialEq, Eq)]
pub struct TodayChatStart {
    pub todo_id: String,
    pub chat_id: Option<String>,
    /// The desktop's frozen launch arguments, for idempotent Chat creation.
    pub plan: String,
}

impl Workspace {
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
            && super::load_tick(&self.connection, &todo.id, day)?.is_some_and(|tick| tick.done)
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

    pub fn today_chat_start(&self, request: Uuid) -> Result<Option<TodayChatStart>, Error> {
        self.connection
            .query_row(
                "SELECT todo_id, chat_id, plan FROM today_chat_starts WHERE request_id = ?1",
                [request.to_string()],
                |row| {
                    Ok(TodayChatStart {
                        todo_id: row.get(0)?,
                        chat_id: row.get(1)?,
                        plan: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(Error::from)
    }

    /// The last start whose Chat has not been discarded.
    pub fn latest_today_chat_start(&self, row: &str) -> Result<Option<TodayChatStart>, Error> {
        self.connection
            .query_row(
                "SELECT s.todo_id, s.chat_id, s.plan FROM today_chat_starts s
             JOIN chats c ON c.id = s.chat_id WHERE s.todo_id = ?1 AND c.trashed = 0
             ORDER BY s.rowid DESC LIMIT 1",
                [row],
                |row| {
                    Ok(TodayChatStart {
                        todo_id: row.get(0)?,
                        chat_id: row.get(1)?,
                        plan: row.get(2)?,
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
    ) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            workspace.today_todo_for_start(row)?;
            workspace.connection.execute(
                "INSERT INTO today_chat_starts (request_id, todo_id, plan) VALUES (?1, ?2, ?3)",
                params![request.to_string(), row, plan],
            )?;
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
        let mut statement = self.connection.prepare_cached(
            "SELECT s.chat_id, s.todo_id,
                    EXISTS (SELECT 1 FROM chat_messages m WHERE m.chat_id = s.chat_id
                            AND m.role = 'assistant' AND LENGTH(TRIM(m.text)) > 0)
                    OR EXISTS (SELECT 1 FROM chat_turns t WHERE t.chat_id = s.chat_id
                               AND t.state = 'completed')
             FROM today_chat_starts s WHERE s.chat_id IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// A stopped Chat may not have spoken and therefore may never appear in the Chat list.
    pub fn settle_stopped_today_delegations(&mut self) -> Result<bool, Error> {
        let rows = {
            let mut statement = self.connection.prepare_cached(
                "SELECT start.todo_id, start.chat_id FROM today_chat_starts start
                 JOIN today_todos todo ON todo.id = start.todo_id
                 JOIN chat_turns turn ON turn.position = (
                     SELECT latest.position FROM chat_turns latest WHERE latest.chat_id = start.chat_id
                     ORDER BY latest.position DESC LIMIT 1
                 ) AND turn.chat_id = start.chat_id
                 WHERE turn.ending = 'stopped_by_person'
                   AND json_extract(todo.payload, '$.delegation.device_id') = ?1
                   AND json_extract(todo.payload, '$.deleted_at') IS NULL",
            )?;
            let device = workspace_generation(&self.connection)?;
            statement
                .query_map([device], |row| {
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
        self.in_write_scope(|workspace| {
            let newest: Option<String> = workspace.connection.query_row(
                "SELECT chat_id FROM today_chat_starts WHERE todo_id = ?1 AND chat_id IS NOT NULL ORDER BY rowid DESC LIMIT 1",
                [row],
                |stored| stored.get(0),
            ).optional()?;
            if newest.as_deref() != Some(chat_id) {
                return Ok(false);
            }
            let Some(todo) = super::load_todo(&workspace.connection, row)?.filter(|todo| todo.deleted_at.is_none()) else {
                return Ok(false);
            };
            let Some(mut owner) = todo.delegation else {
                return Ok(false);
            };
            if owner.device_id != workspace_generation(&workspace.connection)? {
                return Ok(false);
            }
            let chat = workspace.chat(chat_id)?;
            let turn = workspace.chat_latest_turn(chat_id)?;
            let returned = chat.trashed || (stopped && chat.active_turn.is_none()
                && turn.as_ref().is_some_and(|turn| turn.ending.as_deref() == Some("stopped_by_person")));
            let answered = !returned && answer_turn.is_some_and(|id| {
                chat.active_turn.is_none() && turn.as_ref().is_some_and(|turn| turn.id == id && turn.state == ChatTurnState::Completed)
            });
            if !returned && !answered && chat.active_turn.is_none() {
                return Ok(false);
            }
            if !returned && owner.answered == answered {
                return Ok(false);
            }
            owner.answered = answered;
            // The ownership check and sync update share this write scope.
            workspace.apply_today(TodayAction::Delegate {
                row: row.to_owned(),
                delegation: (!returned).then_some(owner),
            })?;
            Ok(true)
        })
    }

    /// A future to-do moves only after its current local Chat starts responding.
    pub fn confirm_today_delegation(&mut self, row: &str, chat_id: &str) -> Result<bool, Error> {
        self.in_write_scope(|workspace| {
            let latest = workspace.latest_today_chat_start(row)?;
            if latest.and_then(|launch| launch.chat_id).as_deref() != Some(chat_id) {
                return Ok(false);
            }
            let Some(todo) = super::load_todo(&workspace.connection, row)?
                .filter(|todo| todo.deleted_at.is_none())
            else {
                return Ok(false);
            };
            let device = workspace_generation(&workspace.connection)?;
            if todo
                .delegation
                .as_ref()
                .is_none_or(|owner| owner.device_id != device)
            {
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
        let delegation = TodayDelegation {
            agent_id,
            agent_label: agent_label.to_owned(),
            device_id: workspace_generation(&self.connection)?,
            device_label: crate::sync::known_desktop_name(&self.connection)?
                .unwrap_or_else(|| "This computer".into()),
            since: provenance::now(&self.connection)?,
            answered: false,
        };
        // A retry must preserve the original time of delegation.
        if self
            .find_todo(row)?
            .delegation
            .as_ref()
            .is_some_and(|previous| {
                !previous.answered
                    && previous.agent_id == delegation.agent_id
                    && previous.agent_label == delegation.agent_label
                    && previous.device_id == delegation.device_id
            })
        {
            return Ok(());
        }
        self.write(
            Some(&format!("{request}:today_delegate")),
            WriteRequest::Today {
                action: TodayAction::Delegate {
                    row: row.to_owned(),
                    delegation: Some(delegation),
                },
            },
        )?;
        Ok(())
    }
}
