use std::collections::HashSet;

use chrono::{Datelike, Local, NaiveDate, Timelike};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{TodayBucket, TodayRecordKind, TodayTarget, invalid};
use crate::chats::create_chat_in;
use crate::format::{ChangeToken, Table, named::Migration};
use crate::{Chat, ContextSection, ContextSectionKind, Error, NewChat, Workspace, write_scope};

pub(crate) const MIGRATION: Migration = Migration {
    id: "today.planning",
    requires: &["today-todos"],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE today_planning_settings (id INTEGER PRIMARY KEY CHECK(id = 1), settings TEXT NOT NULL);
             CREATE TABLE today_planning_chats (
                chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
                day TEXT NOT NULL, helper TEXT NOT NULL, UNIQUE(day, helper)
             );
             CREATE TABLE today_planning_turns (
                id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES today_planning_chats(chat_id) ON DELETE CASCADE,
                seq INTEGER NOT NULL UNIQUE, state TEXT NOT NULL, started_at INTEGER NOT NULL,
                question TEXT
             );
             CREATE UNIQUE INDEX today_planning_one_turn ON today_planning_turns(state) WHERE state = 'working';
             CREATE TABLE today_suggestions (
                id TEXT PRIMARY KEY, turn_id TEXT NOT NULL REFERENCES today_planning_turns(id) ON DELETE CASCADE,
                target TEXT NOT NULL, reason TEXT NOT NULL, recipient TEXT, helper_name TEXT NOT NULL, state TEXT NOT NULL
             );",
        )?;
        Ok(())
    },
    tables: &[
        Table::omitted(
            "today_planning_settings",
            "helper preferences on this computer",
            ChangeToken::Unchanged,
        ),
        Table::omitted(
            "today_planning_chats",
            "daily planning Chats on this computer",
            ChangeToken::Unchanged,
        ),
        Table::omitted(
            "today_planning_turns",
            "planning activity on this computer",
            ChangeToken::Unchanged,
        ),
        Table::omitted(
            "today_suggestions",
            "suggestions on this computer",
            ChangeToken::Unchanged,
        ),
    ],
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanningHelper {
    Agent { id: String },
    App { id: String },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlanningSettings {
    pub helper: Option<PlanningHelper>,
    pub fallback_app: Option<String>,
    pub weekday: bool,
    pub weekday_minute: u32,
    pub hidden: bool,
    pub start_on_today: bool,
    pub migration_hint_day: Option<String>,
}

impl Default for PlanningSettings {
    fn default() -> Self {
        Self {
            helper: None,
            fallback_app: None,
            weekday: false,
            weekday_minute: 480,
            hidden: false,
            start_on_today: true,
            migration_hint_day: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlanningTurn {
    pub id: String,
    pub chat_id: String,
    pub state: String,
    pub started_at: i64,
    pub question: Option<String>,
    pub helper: PlanningHelper,
    pub message: Option<String>,
    pub suggested: bool,
}

#[derive(Debug, Serialize)]
pub struct DaySuggestion {
    pub id: String,
    pub chat_id: String,
    pub target: TodayTarget,
    pub title: String,
    pub reason: String,
    pub recipient: Option<String>,
    pub helper_name: String,
    pub row: Option<String>,
}

const CLAIM_PREFIX: &str = "today-suggest:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoverPlanningOpening {
    pub chat_id: String,
    pub claim: String,
    /// The Chat's last Turn before the opening.
    pub earlier_turn: Option<String>,
}

pub fn is_planning_claim(value: &str) -> bool {
    value.starts_with(CLAIM_PREFIX)
}

pub(crate) fn planning_chat(connection: &Connection, chat: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM today_planning_chats WHERE chat_id = ?1)",
        [chat],
        |row| row.get(0),
    )?)
}

/// The saved Agent a planning Chat plans with; `None` for any other Chat, and where
/// the ordinary Agent of a Harness plans.
pub(crate) fn planning_agent(connection: &Connection, chat: &str) -> Result<Option<String>, Error> {
    let helper: Option<String> = connection
        .query_row(
            "SELECT helper FROM today_planning_chats WHERE chat_id = ?1",
            [chat],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match helper {
        Some(saved) => match serde_json::from_str(&saved)? {
            PlanningHelper::Agent { id } => Some(id),
            PlanningHelper::App { .. } => None,
        },
        None => None,
    })
}

pub(crate) fn planning_owns(
    connection: &Connection,
    chat: &str,
    claim: &str,
) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM today_planning_turns t JOIN chats c ON c.id = t.chat_id
         WHERE t.id = ?1 AND t.chat_id = ?2 AND t.state = 'working' AND c.trashed = 0)",
        params![claim, chat],
        |row| row.get(0),
    )?)
}

pub(super) fn planning_changed(connection: &Connection) -> Result<(), Error> {
    connection.execute(
        "UPDATE workspace_changes SET token = token + 1 WHERE id = 1",
        [],
    )?;
    Ok(())
}

pub(super) fn begin_planning_turn_in(connection: &Connection, chat: &str) -> Result<String, Error> {
    let id = format!("{CLAIM_PREFIX}{}", Uuid::new_v4());
    if !planning_chat(connection, chat)? {
        return Err(invalid("choose a planning Chat"));
    }
    connection.execute(
        "INSERT INTO today_planning_turns(id, chat_id, seq, state, started_at)
         SELECT ?1, ?2, COALESCE(MAX(seq), 0) + 1, 'working', ?3 FROM today_planning_turns",
        params![id, chat, chrono::Utc::now().timestamp()],
    )?;
    planning_changed(connection)?;
    Ok(id)
}

pub(crate) fn working_planning_turn(
    connection: &Connection,
    chat: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .query_row(
            "SELECT id FROM today_planning_turns WHERE chat_id = ?1 AND state = 'working'",
            [chat],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn planning_day_passed(connection: &Connection, chat: &str) -> Result<bool, Error> {
    let day: String = connection.query_row(
        "SELECT day FROM today_planning_chats WHERE chat_id = ?1",
        [chat],
        |row| row.get(0),
    )?;
    let day: NaiveDate = day.parse().map_err(|_| invalid("invalid planning day"))?;
    Ok(day < super::current_day(connection, Local::now())?)
}

/// Who a planning Chat belongs to once `agent_id` or else `harness` has taken it over.
/// A switch of Harness leaves an Agent's planning Chat theirs.
fn helper_after(
    connection: &Connection,
    chat: &str,
    agent_id: Option<&str>,
    harness: &str,
) -> Result<PlanningHelper, Error> {
    let saved: String = connection.query_row(
        "SELECT helper FROM today_planning_chats WHERE chat_id = ?1",
        [chat],
        |row| row.get(0),
    )?;
    Ok(match (agent_id, serde_json::from_str(&saved)?) {
        (Some(id), _) => PlanningHelper::Agent { id: id.to_owned() },
        (None, saved @ PlanningHelper::Agent { .. }) => saved,
        (None, PlanningHelper::App { .. }) => PlanningHelper::App {
            id: harness.to_owned(),
        },
    })
}

/// Whether the helper a handover would give this Chat to already has one for its day.
pub(crate) fn planning_helper_taken(
    connection: &Connection,
    chat: &str,
    agent_id: Option<&str>,
    harness: &str,
) -> Result<bool, Error> {
    let helper = serde_json::to_string(&helper_after(connection, chat, agent_id, harness)?)?;
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM today_planning_chats other
             JOIN today_planning_chats mine ON mine.chat_id = ?1
             WHERE other.chat_id <> ?1 AND other.day = mine.day AND other.helper = ?2)",
        params![chat, helper],
        |row| row.get(0),
    )?)
}

/// The day's planning Chat goes with the handover that was accepted. The day, the
/// suggestions made so far and the helper saved for later stay.
pub(crate) fn planning_handed_over(
    connection: &Connection,
    chat: &str,
    agent_id: Option<&str>,
    harness: &str,
) -> Result<(), Error> {
    if !planning_chat(connection, chat)? {
        return Ok(());
    }
    let helper = serde_json::to_string(&helper_after(connection, chat, agent_id, harness)?)?;
    connection.execute(
        "UPDATE OR IGNORE today_planning_chats SET helper = ?2 WHERE chat_id = ?1",
        params![chat, helper],
    )?;
    planning_changed(connection)
}

/// What the opening of a handover in a planning Chat says about planning. `None` for
/// every other Chat.
pub(crate) fn planning_section(
    connection: &Connection,
    chat: &str,
) -> Result<Option<ContextSection>, Error> {
    let day: Option<String> = connection
        .query_row(
            "SELECT day FROM today_planning_chats WHERE chat_id = ?1",
            [chat],
            |row| row.get(0),
        )
        .optional()?;
    Ok(day.map(|day| {
        ContextSection::new(
            "planning".to_owned(),
            ContextSectionKind::TaskContext,
            format!(
                "This Chat plans {day}, and your first reply here is a planning turn. Read \
                 ticketd skills get today for the command guide and ticketd instructions \
                 today before you plan. Only act on the person's request. Record a \
                 suggestion with ticketd today suggest, and ask with ticketd today ask."
            ),
        )
    }))
}

/// Begins the planning Turn that the opening of a handover is, when the Chat plans a
/// day. `None` for every other Chat.
pub(crate) fn begin_planning_opening(
    connection: &Connection,
    chat: &str,
    message: &str,
) -> Result<Option<String>, Error> {
    if !planning_chat(connection, chat)? {
        return Ok(None);
    }
    let working: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM today_planning_turns WHERE state = 'working')",
        [],
        |row| row.get(0),
    )?;
    if working {
        return Err(Error::Chat(
            "Planning is still working. Continue when it has finished.".to_owned(),
        ));
    }
    let claim = begin_planning_turn_in(connection, chat)?;
    connection.execute(
        "INSERT INTO today_planning_messages(turn_id, message, direct, before_position)
         SELECT ?1, ?2, 0, COALESCE(MAX(position), 0) FROM chat_messages WHERE chat_id = ?3",
        params![claim, message, chat],
    )?;
    Ok(Some(claim))
}

/// The opening never reached anyone, so its planning Turn ends.
pub(crate) fn fail_planning_opening(connection: &Connection, handover: &str) -> Result<(), Error> {
    let changed = connection.execute(
        "UPDATE today_planning_turns SET state = 'failed' WHERE state = 'working'
             AND id = (SELECT planning_claim FROM chat_handovers WHERE id = ?1)",
        [handover],
    )?;
    if changed > 0 {
        planning_changed(connection)?;
    }
    Ok(())
}

impl Workspace {
    /// The planning Turn a handover's opening began in this Chat, while it works. That
    /// Turn is the person's, whatever the Harness.
    pub fn handover_planning_turn(&self, chat: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT t.id FROM chat_handovers h
                     JOIN today_planning_turns t ON t.id = h.planning_claim
                 WHERE h.chat_id = ?1 AND t.state = 'working'",
                [chat],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every planning Turn that a handover's opening began and that still works, for
    /// whoever follows it to its end.
    pub fn handover_planning_openings(&self) -> Result<Vec<HandoverPlanningOpening>, Error> {
        let mut query = self.connection.prepare_cached(
            "SELECT h.chat_id, t.id,
                 (SELECT u.id FROM chat_turns u
                  WHERE u.chat_id = h.chat_id AND u.position < m.position
                  ORDER BY u.position DESC LIMIT 1)
             FROM today_planning_turns t
             JOIN chat_handovers h ON h.planning_claim = t.id
             JOIN chat_messages m ON m.id = h.message_id
             WHERE t.state = 'working'",
        )?;
        let openings = query.query_map([], |row| {
            Ok(HandoverPlanningOpening {
                chat_id: row.get(0)?,
                claim: row.get(1)?,
                earlier_turn: row.get(2)?,
            })
        })?;
        Ok(openings.collect::<Result<_, _>>()?)
    }

    /// Check the caller before CLI dispatch without upgrading a Workspace for a read-only command.
    pub fn is_planning_chat_in_file(path: &std::path::Path, chat: &str) -> Result<bool, Error> {
        let connection =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(
            crate::backup::table_exists(&connection, "today_planning_chats")?
                && planning_chat(&connection, chat)?,
        )
    }

    pub fn is_today_planning_chat(&self, chat: &str) -> Result<bool, Error> {
        planning_chat(&self.connection, chat)
    }

    pub fn today_planning_chat_ids(&self) -> Result<HashSet<String>, Error> {
        let mut stmt = self
            .connection
            .prepare_cached("SELECT chat_id FROM today_planning_chats")?;
        Ok(stmt
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    pub fn planning_has_claim(&self, chat: &str, claim: &str) -> Result<bool, Error> {
        planning_owns(&self.connection, chat, claim)
    }

    pub fn planning_settings(&self) -> Result<PlanningSettings, Error> {
        let saved: Option<String> = self
            .connection
            .query_row(
                "SELECT settings FROM today_planning_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(saved
            .map(|saved| serde_json::from_str(&saved))
            .transpose()?
            .unwrap_or_default())
    }

    pub fn set_planning_settings(&mut self, settings: &PlanningSettings) -> Result<(), Error> {
        if !(300..=720).contains(&settings.weekday_minute)
            || !settings.weekday_minute.is_multiple_of(30)
        {
            return Err(invalid(
                "choose a time every half hour between 5:00 and noon",
            ));
        }
        self.in_immediate_write(|workspace| {
            let changed = workspace.connection.execute(
                "INSERT INTO today_planning_settings VALUES(1, ?1)
                 ON CONFLICT(id) DO UPDATE SET settings = excluded.settings
                 WHERE today_planning_settings.settings <> excluded.settings",
                [serde_json::to_string(settings)?],
            )?;
            if changed > 0 {
                planning_changed(&workspace.connection)?;
            }
            Ok(())
        })
    }

    pub fn planning_weekday_due(
        &self,
        now: chrono::DateTime<impl chrono::TimeZone>,
    ) -> Result<bool, Error> {
        let settings = self.planning_settings()?;
        if !settings.weekday
            || now.weekday().number_from_monday() > 5
            || now.hour() * 60 + now.minute() < settings.weekday_minute
        {
            return Ok(false);
        }
        let day = self.today_day(now)?.to_string();
        let asked = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM today_planning_turns t
             JOIN today_planning_chats c ON c.chat_id = t.chat_id WHERE c.day = ?1)",
            [day],
            |row| row.get::<_, bool>(0),
        )?;
        Ok(!asked)
    }

    /// Finds the helper's Chat for the day without creating one.
    pub fn find_planning_chat(
        &self,
        day: NaiveDate,
        helper: &PlanningHelper,
    ) -> Result<Option<Chat>, Error> {
        let day = day.to_string();
        let helper = serde_json::to_string(helper)?;
        self.read(|workspace| workspace.planning_chat_by_key(&day, &helper))
    }

    fn planning_chat_by_key(&self, day: &str, helper: &str) -> Result<Option<Chat>, Error> {
        let chat_id: Option<String> = self
            .connection
            .query_row(
                "SELECT chat_id FROM today_planning_chats WHERE day = ?1 AND helper = ?2",
                params![day, helper],
                |row| row.get(0),
            )
            .optional()?;
        let Some(chat_id) = chat_id else {
            return Ok(None);
        };
        let chat = self.chat(&chat_id)?;
        if chat.trashed || chat.archived {
            return Err(invalid(
                "restore today's planning Chat to use this helper again",
            ));
        }
        Ok(Some(chat))
    }

    pub fn planning_chat(
        &mut self,
        day: NaiveDate,
        helper: &PlanningHelper,
        new_chat: NewChat,
    ) -> Result<Chat, Error> {
        let helper = serde_json::to_string(helper)?;
        let day = day.to_string();
        write_scope::run_chat(
            &self.connection,
            true,
            self.chat_write_budget,
            |connection| {
                if let Some(chat) = self.planning_chat_by_key(&day, &helper)? {
                    return Ok(chat);
                }
                let chat = create_chat_in(connection, None, new_chat)?;
                connection.execute(
                    "UPDATE chats SET title_is_custom = 1 WHERE id = ?1",
                    [&chat.id],
                )?;
                connection.execute(
                    "INSERT INTO today_planning_chats VALUES(?1, ?2, ?3)",
                    params![chat.id, day, helper],
                )?;
                Ok(chat)
            },
        )
    }

    pub fn begin_planning_turn(&mut self, chat: &str) -> Result<String, Error> {
        self.in_immediate_write(|workspace| {
            crate::chats::handover::require_unheld(&workspace.connection, chat)?;
            begin_planning_turn_in(&workspace.connection, chat)
        })
    }

    pub fn latest_planning_turn(&self, day: NaiveDate) -> Result<Option<PlanningTurn>, Error> {
        let record = self.connection.query_row(
            "SELECT t.id, t.chat_id, t.state, t.started_at, t.question,
                EXISTS(SELECT 1 FROM today_suggestions s WHERE s.turn_id = t.id), c.helper, m.message
             FROM today_planning_turns t JOIN today_planning_chats c ON c.chat_id = t.chat_id
             LEFT JOIN today_planning_messages m ON m.turn_id = t.id WHERE c.day = ?1
             ORDER BY t.seq DESC LIMIT 1",
            [day.to_string()], |row| Ok((
                row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?,
                row.get(5)?, row.get::<_, String>(6)?, row.get(7)?,
            )),
        ).optional()?;
        record
            .map(
                |(id, chat_id, state, started_at, question, suggested, helper, message)| {
                    Ok(PlanningTurn {
                        id,
                        chat_id,
                        state,
                        started_at,
                        question,
                        suggested,
                        helper: serde_json::from_str(&helper)?,
                        message,
                    })
                },
            )
            .transpose()
    }

    pub fn working_planning_turn(&self, chat: &str) -> Result<Option<String>, Error> {
        working_planning_turn(&self.connection, chat)
    }

    pub fn finish_planning_turn(&mut self, id: &str, state: &str) -> Result<(), Error> {
        if !matches!(
            state,
            "finished" | "failed" | "limit" | "stopped" | "interrupted" | "dismissed"
        ) {
            return Err(invalid("invalid planning result"));
        }
        write_scope::run_chat(
            &self.connection,
            true,
            self.chat_write_budget,
            |connection| {
                let changed = connection.execute(
                    "UPDATE today_planning_turns SET state = ?2
                 WHERE id = ?1 AND (
                    (state = 'working' AND ?2 <> 'dismissed')
                    OR (?2 = 'dismissed' AND state <> 'working')
                 )",
                    params![id, state],
                )?;
                if changed > 0 && state == "finished" {
                    connection.execute(
                    "UPDATE today_suggestions SET state = CASE WHEN turn_id = ?1 THEN 'visible' ELSE 'replaced' END
                     WHERE (turn_id = ?1 AND state = 'pending') OR
                     (state = 'visible' AND turn_id IN (
                        SELECT t.id FROM today_planning_turns t JOIN today_planning_chats c ON c.chat_id = t.chat_id
                        WHERE c.day = (SELECT c.day FROM today_planning_turns t
                            JOIN today_planning_chats c ON c.chat_id = t.chat_id WHERE t.id = ?1)
                     ))",
                    [id],
                )?;
                    connection.execute(
                        "UPDATE today_chat_suggestions SET state = 'replaced'
                         WHERE state = 'visible' AND turn_id IS NOT NULL AND turn_id <> ?1
                         AND day = (SELECT c.day FROM today_planning_turns t
                            JOIN today_planning_chats c ON c.chat_id = t.chat_id WHERE t.id = ?1)",
                        [id],
                    )?;
                }
                if changed > 0 {
                    planning_changed(connection)?;
                }
                Ok(())
            },
        )
    }

    pub fn recover_planning_turns(&mut self) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            let changed = workspace.connection.execute(
                "UPDATE today_planning_turns SET state = 'interrupted' WHERE state = 'working'",
                [],
            )?;
            if changed > 0 {
                planning_changed(&workspace.connection)?;
            }
            Ok(())
        })
    }

    pub fn archive_planning_chats(&mut self, today: NaiveDate) -> Result<(), Error> {
        let chats = {
            let mut query = self.connection.prepare_cached(
                "SELECT p.chat_id FROM today_planning_chats p JOIN chats c ON c.id = p.chat_id
                 WHERE p.day < ?1 AND c.archived = 0 AND c.trashed = 0
                   AND NOT EXISTS(SELECT 1 FROM today_planning_turns t WHERE t.chat_id = p.chat_id AND state = 'working')
                   AND NOT EXISTS(SELECT 1 FROM chat_turns t WHERE t.chat_id = p.chat_id AND state = 'active')",
            )?;
            query
                .query_map([today.to_string()], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for chat in chats {
            self.set_chat_archived(&chat, true)?;
        }
        Ok(())
    }

    pub fn record_planning_question(
        &mut self,
        chat: &str,
        claim: &str,
        question: &str,
    ) -> Result<(), Error> {
        if question.trim().is_empty() || question.len() > 2_000 {
            return Err(invalid("give a question under 2,000 characters"));
        }
        self.in_immediate_write(|workspace| {
            if !planning_owns(&workspace.connection, chat, claim)? {
                return Err(invalid("this planning turn is no longer active"));
            }
            workspace.connection.execute(
                "UPDATE today_planning_turns SET question = ?2 WHERE id = ?1",
                params![claim, question.trim()],
            )?;
            Ok(())
        })
    }

    pub fn record_day_suggestion(
        &mut self,
        chat: &str,
        claim: &str,
        words: &str,
        reason: &str,
        recipient: Option<&str>,
    ) -> Result<(), Error> {
        let words = words.trim();
        let reason = reason.trim();
        if words.is_empty() || reason.is_empty() || words.len() > 2_000 || reason.len() > 2_000 {
            return Err(invalid(
                "give a suggestion and a reason under 2,000 characters each",
            ));
        }
        let target = self.today_words_target(words)?;
        let recipient = recipient
            .map(|value| {
                if crate::harnesses::descriptor(value).is_some() {
                    return Ok(value.to_owned());
                }
                self.find_agent(value).map(|agent| agent.id)
            })
            .transpose()?;
        write_scope::run_chat(
            &self.connection,
            true,
            self.chat_write_budget,
            |connection| {
                if !planning_owns(connection, chat, claim)? {
                    return Err(invalid("this planning turn is no longer active"));
                }
                let (day, mut helper): (String, String) = connection.query_row(
                    "SELECT day, helper FROM today_planning_chats WHERE chat_id = ?1",
                    [chat],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let day: NaiveDate = day.parse().map_err(|_| invalid("invalid planning day"))?;
                // The opening of a handover suggests before its acceptance is recorded.
                let opening: Option<(Option<String>, String)> = connection
                    .query_row(
                        "SELECT to_agent_id, to_harness FROM chat_handovers
                         WHERE planning_claim = ?1",
                        [claim],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                if let Some((agent, harness)) = opening {
                    helper = serde_json::to_string(&helper_after(
                        connection,
                        chat,
                        agent.as_deref(),
                        &harness,
                    )?)?;
                }
                let helper_name = match serde_json::from_str::<PlanningHelper>(&helper)? {
                    PlanningHelper::Agent { id } => self.agent(&id)?.name,
                    PlanningHelper::App { id } => crate::harnesses::descriptor(&id)
                        .map_or(id.as_str(), |app| app.name)
                        .to_owned(),
                };
                let same_target = serde_json::to_string(&target)?;
                let duplicate: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM today_suggestions s JOIN today_planning_turns t ON t.id = s.turn_id
                    JOIN today_planning_chats c ON c.chat_id = t.chat_id
                    WHERE s.target = ?1 AND c.day = ?2 AND (s.turn_id = ?3 OR s.state = 'skipped'))",
                params![same_target, day.to_string(), claim], |row| row.get(0),
            )?;
                if duplicate || !self.day_suggestion_eligible(day, &target)? {
                    return Err(invalid(
                        "this is already planned, unavailable, or was skipped today",
                    ));
                }
                if connection.execute(
                    "INSERT INTO today_suggestions SELECT ?1, ?2, ?3, ?4, ?5, ?6, 'pending'
                 WHERE (SELECT COUNT(*) FROM today_suggestions WHERE turn_id = ?2) < 3",
                    params![
                        Uuid::new_v4().to_string(),
                        claim,
                        same_target,
                        reason,
                        recipient,
                        helper_name
                    ],
                )? == 0
                {
                    return Err(invalid("a planning turn can suggest up to three things"));
                }
                Ok(())
            },
        )
    }

    pub(super) fn day_suggestion_eligible(
        &self,
        day: NaiveDate,
        target: &TodayTarget,
    ) -> Result<bool, Error> {
        if self
            .read_today(TodayBucket::Date(day), true)?
            .iter()
            .any(|row| &row.todo.target == target)
        {
            return Ok(false);
        }
        let TodayTarget::Record {
            kind: TodayRecordKind::Ticket,
            id,
        } = target
        else {
            return Ok(true);
        };
        let sql = format!(
            "SELECT EXISTS(SELECT 1 FROM tickets t WHERE t.id = ?1 AND t.trashed = 0
             AND t.status IN ('Todo', 'In progress') {})",
            super::choices::available_ticket_sql(),
        );
        Ok(self.connection.query_row(&sql, [id], |row| row.get(0))?)
    }

    pub fn day_suggestions(&self, day: NaiveDate) -> Result<Vec<DaySuggestion>, Error> {
        let mut stmt = self.connection.prepare_cached(
            "SELECT s.id, t.chat_id, s.target, s.reason, s.recipient, s.helper_name, NULL, NULL
             FROM today_suggestions s JOIN today_planning_turns t ON t.id = s.turn_id
             JOIN today_planning_chats c ON c.chat_id = t.chat_id
             WHERE c.day = ?1 AND s.state = 'visible'
             UNION ALL
             SELECT s.id, s.chat_id, s.target, s.reason, s.recipient, s.helper_name, s.todo_id, s.todo_revision
             FROM today_chat_suggestions s LEFT JOIN today_planning_turns t ON t.id = s.turn_id
             JOIN chats c ON c.id = s.chat_id AND c.trashed = 0 AND c.archived = 0
             WHERE s.day = ?1 AND s.state = 'visible' AND (s.turn_id IS NULL OR t.state = 'finished')",
        )?;
        let records = stmt.query_map([day.to_string()], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, String>(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?;
        let mut suggestions = Vec::new();
        for record in records {
            let (id, chat_id, target, reason, recipient, helper_name, row, revision) = record?;
            let target = serde_json::from_str(&target)?;
            let eligible = if let Some(id) = &row {
                self.is_current_chat_suggestion(id, &target, revision.as_deref())?
            } else {
                self.day_suggestion_eligible(day, &target)?
            };
            if eligible {
                let title = self.today_source(&target)?.title;
                suggestions.push(DaySuggestion {
                    id,
                    chat_id,
                    target,
                    title,
                    reason,
                    recipient,
                    helper_name,
                    row,
                });
                if suggestions.len() == 3 {
                    break;
                }
            }
        }
        Ok(suggestions)
    }

    /// Whether the day's suggestions still await a decision, including temporarily ineligible ones.
    pub fn has_pending_day_suggestions(&self, day: NaiveDate) -> Result<bool, Error> {
        Ok(self.connection.prepare_cached(
            "SELECT EXISTS (
                SELECT 1 FROM today_suggestions s
                JOIN today_planning_turns t ON t.id = s.turn_id
                JOIN today_planning_chats c ON c.chat_id = t.chat_id
                WHERE c.day = ?1 AND s.state = 'visible'
                UNION ALL
                SELECT 1 FROM today_chat_suggestions s
                LEFT JOIN today_planning_turns t ON t.id = s.turn_id
                WHERE s.day = ?1 AND s.state = 'visible' AND (s.turn_id IS NULL OR t.state = 'finished')
             )",
        )?.query_row([day.to_string()], |row| row.get(0))?)
    }

    fn is_current_chat_suggestion(
        &self,
        row: &str,
        target: &TodayTarget,
        revision: Option<&str>,
    ) -> Result<bool, Error> {
        let todo = match self.today_todo_for_start(row) {
            Ok(todo) => todo,
            Err(Error::InvalidToday(_) | Error::NotFound(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        if revision != Some(todo.revision.as_str())
            || todo.target != *target
            || todo
                .delegation
                .as_ref()
                .is_some_and(|owner| !owner.answered)
        {
            return Ok(false);
        }
        let TodayTarget::Record {
            kind: TodayRecordKind::Ticket,
            id,
        } = target
        else {
            return Ok(true);
        };
        let sql = format!(
            "SELECT EXISTS(SELECT 1 FROM tickets t WHERE t.id = ?1 {})",
            super::choices::available_ticket_sql()
        );
        Ok(self.connection.query_row(&sql, [id], |row| row.get(0))?)
    }

    pub fn today_start_needs_approval(&self, id: Uuid) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (
                SELECT id FROM today_chat_suggestions WHERE id = ?1
                UNION ALL SELECT id FROM today_suggestions WHERE id = ?1
                UNION ALL SELECT id FROM today_planning_actions WHERE id = ?1
            )",
            [id.to_string()],
            |row| row.get(0),
        )?)
    }

    pub(super) fn check_chat_suggestion_start(
        &self,
        id: Uuid,
        todo: &super::TodayTodo,
        recipient: &PlanningHelper,
        earlier_chat: Option<&str>,
    ) -> Result<(), Error> {
        let id = id.to_string();
        let recipient_id = match recipient {
            PlanningHelper::Agent { id } | PlanningHelper::App { id } => id,
        };
        let saved = self
            .connection
            .query_row(
                "SELECT s.todo_id, s.target, s.todo_revision, s.recipient, s.state, s.day,
                    c.trashed = 0 AND c.archived = 0 AND (s.turn_id IS NULL OR t.state = 'finished')
             FROM today_chat_suggestions s JOIN chats c ON c.id = s.chat_id
             LEFT JOIN today_planning_turns t ON t.id = s.turn_id WHERE s.id = ?1
             UNION ALL
             SELECT NULL, s.target, NULL, s.recipient, s.state, p.day,
                    c.trashed = 0 AND c.archived = 0 AND t.state = 'finished'
             FROM today_suggestions s JOIN today_planning_turns t ON t.id = s.turn_id
             JOIN today_planning_chats p ON p.chat_id = t.chat_id
             JOIN chats c ON c.id = t.chat_id WHERE s.id = ?1",
                [&id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, bool>(6)?,
                    ))
                },
            )
            .optional()?;
        if let Some((todo_id, target, revision, proposed, state, day, visible)) = saved
            && (!visible
                || earlier_chat.is_some()
                || (todo_id.is_none() && todo.note.is_some())
                || state != "visible"
                || (todo_id.is_some() && day != self.today_planning_day()?.to_string())
                || proposed.as_ref() != Some(recipient_id)
                || todo.target != serde_json::from_str::<super::TodayTarget>(&target)?
                || todo_id.as_ref().is_some_and(|row| {
                    row != &todo.id || revision.as_ref() != Some(&todo.revision)
                }))
        {
            return Err(invalid("this suggestion is no longer available"));
        }
        let action = self
            .connection
            .query_row(
                "SELECT a.action, a.state, a.turn_id, t.chat_id FROM today_planning_actions a
             JOIN today_planning_turns t ON t.id = a.turn_id WHERE a.id = ?1",
                [&id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        if let Some((action, state, claim, chat)) = action
            && (earlier_chat.is_some()
                || state != "dispatching"
                || !self.planning_has_claim(&chat, &claim)?
                || serde_json::from_str::<super::PlanningAction>(&action)?
                    != (super::PlanningAction::Give {
                        row: todo.id.clone(),
                        revision: todo.revision.clone(),
                        to: recipient.clone(),
                    }))
        {
            return Err(invalid("this planning start is no longer authorized"));
        }
        Ok(())
    }

    pub fn decide_day_suggestion(&mut self, id: &str, accepted: bool) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            let state = if accepted { "accepted" } else { "skipped" };
            let changed = workspace.connection.execute(
                "UPDATE today_suggestions SET state = ?2 WHERE id = ?1 AND state = 'visible'",
                params![id, state],
            )? + workspace.connection.execute(
                "UPDATE today_chat_suggestions SET state = ?2 WHERE id = ?1 AND state = 'visible'",
                params![id, state],
            )?;
            if changed > 0 {
                planning_changed(&workspace.connection)?;
            }
            Ok(())
        })
    }

    pub fn today_planning_day(&self) -> Result<NaiveDate, Error> {
        self.today_day(Local::now())
    }
}
