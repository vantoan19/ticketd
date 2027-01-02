mod chat_starts;
mod conversation;
mod planning;
pub use conversation::*;
pub use planning::*;
#[path = "today_choices.rs"]
mod choices;
pub use chat_starts::TodayChatStart;
pub(crate) use chat_starts::TodayWork;
pub use choices::{TodayChoice, TodayChoices};

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::format::{ChangeToken, Storage, Table, named::Migration};
use crate::{Error, RecordOrigin, Status, Workspace, WriteResult, provenance, write_scope};

pub(crate) mod sync;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "today-todos",
            requires: &[],
            apply: |tx| {
                tx.execute_batch(
                "CREATE TABLE today_todos (id TEXT NOT NULL PRIMARY KEY, payload TEXT NOT NULL);
                 CREATE INDEX today_todo_bucket ON today_todos (json_extract(payload, '$.bucket.date'));
                 CREATE TABLE today_ticks (
                     todo_id TEXT NOT NULL, day TEXT NOT NULL, payload TEXT NOT NULL,
                     PRIMARY KEY(todo_id, day)
                 );
                 CREATE INDEX today_ticks_by_day ON today_ticks (day);
                 CREATE TABLE today_clock (id INTEGER PRIMARY KEY CHECK (id = 1), day TEXT NOT NULL);
                 CREATE TABLE today_write_turns (request_id TEXT NOT NULL PRIMARY KEY, chat_id TEXT NOT NULL, turn_id TEXT NOT NULL);
                 CREATE INDEX today_writes_by_turn ON today_write_turns (chat_id, turn_id);",
            )?;
                Ok(())
            },
            tables: &[
                Table::exported("today_todos", "id, payload", ChangeToken::Moves),
                Table::exported_with_omissions(
                    "today_ticks",
                    "todo_id, day, payload",
                    &[("id", "the sync identity is derived from the to-do and day")],
                    ChangeToken::Moves,
                ),
                Table::omitted(
                    "today_write_turns",
                    "device-local associations between Today writes and Chat Turns",
                    ChangeToken::Unchanged,
                ),
                Table::omitted(
                    "today_clock",
                    "the last day shown on this computer",
                    ChangeToken::Unchanged,
                ),
            ],
        },
        sync::MIGRATION,
        chat_starts::MIGRATION,
        chat_starts::REVISIONS,
        Migration {
            id: "today.status_days",
            requires: &["statuses.record-origin-ids"],
            apply: |tx| {
                tx.execute("ALTER TABLE record_origins ADD COLUMN today_day TEXT", [])?;
                Ok(())
            },
            tables: &[Table::exported(
                "record_origins",
                "id, kind, record_id, ticket_id, created_at, actor, device_label, checkout_label, channel, source_label, from_status, to_status, work_action, from_status_id, to_status_id, today_day",
                ChangeToken::Moves,
            ).legacy_export_order(33)],
        },
        Migration {
            id: "today.status_reconciliation",
            requires: &["today.status_days"],
            apply: |tx| {
                tx.execute_batch(
                    "ALTER TABLE record_origins ADD COLUMN today_order INTEGER;
                     ALTER TABLE record_origins ADD COLUMN today_wall_day TEXT;",
                )?;
                Ok(())
            },
            tables: &[Table::exported(
                "record_origins",
                "id, kind, record_id, ticket_id, created_at, actor, device_label, checkout_label, channel, source_label, from_status, to_status, work_action, from_status_id, to_status_id, today_day, today_order, today_wall_day",
                ChangeToken::Moves,
            ).legacy_export_order(33)],
        },
        Migration {
            id: "today.status_predecessors",
            requires: &["today.status_reconciliation"],
            apply: |tx| {
                tx.execute("ALTER TABLE record_origins ADD COLUMN today_predecessor TEXT", [])?;
                Ok(())
            },
            tables: &[Table::exported(
                "record_origins",
                "id, kind, record_id, ticket_id, created_at, actor, device_label, checkout_label, channel, source_label, from_status, to_status, work_action, from_status_id, to_status_id, today_day, today_order, today_wall_day, today_predecessor",
                ChangeToken::Moves,
            ).legacy_export_order(33)],
        },
        chat_starts::PENDING_MOVES,
        chat_starts::RETRY_REQUESTS,
        planning::MIGRATION,
        conversation::MIGRATION,
        conversation::SUGGESTION_REVISIONS,
        Migration {
            id: "today.reminder_order",
            requires: &["today-todos"],
            apply: |tx| {
                tx.execute_batch(
                    "CREATE TABLE today_reminder_order (
                        ticket_id TEXT PRIMARY KEY REFERENCES tickets(id) ON DELETE CASCADE,
                        due_at TEXT NOT NULL,
                        rank INTEGER NOT NULL, revision TEXT NOT NULL,
                        promoted INTEGER NOT NULL DEFAULT 0
                    );",
                )?;
                Ok(())
            },
            tables: &[Table::omitted(
                "today_reminder_order",
                "ordering of this computer's reminder occurrences",
                ChangeToken::Unchanged,
            )],
        },
    ],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodayBucket {
    Date(NaiveDate),
    Later,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodayRecordKind {
    Ticket,
    Plan,
    Document,
    Artifact,
    Whiteboard,
    Chat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TodayTarget {
    Text { words: String },
    Record { kind: TodayRecordKind, id: String },
}

impl TodayTarget {
    pub fn ticket(reference: impl Into<String>) -> Self {
        Self::Record {
            kind: TodayRecordKind::Ticket,
            id: reference.into(),
        }
    }

    fn todo_id(&self) -> Result<String, Error> {
        const TODAY_NAMESPACE: Uuid = Uuid::from_u128(0x0faa197a_b400_449a_977f_eacf07da840a);
        Ok(match self {
            Self::Text { .. } => Uuid::new_v4(),
            Self::Record { .. } => Uuid::new_v5(&TODAY_NAMESPACE, &serde_json::to_vec(self)?),
        }
        .to_string())
    }
}

/// Ownership travels with the to-do, even when its Chat is on another computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayDelegation {
    pub agent_id: Option<String>,
    pub agent_label: String,
    pub device_id: String,
    pub device_label: String,
    pub since: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub answered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayTodo {
    pub id: String,
    pub target: TodayTarget,
    /// Last known title for a source that has yet to arrive, or a Chat on another device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_title: Option<String>,
    pub note: Option<String>,
    pub bucket: TodayBucket,
    pub rank: i64,
    pub origin: RecordOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_day: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_completion: Option<String>,
    pub delegation: Option<TodayDelegation>,
    pub updated_at: String,
    pub revision: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayTick {
    pub todo_id: String,
    pub day: NaiveDate,
    pub done: bool,
    #[serde(default)]
    pub automatic: bool,
    pub updated_at: String,
    pub revision: String,
    /// Retains Done on a past day when this to-do is moved or added again.
    pub snapshot: TodayTodo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodaySource {
    pub title: String,
    pub reference: Option<String>,
    pub trashed: bool,
    pub missing: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub externally_owned: bool,
    #[serde(default)]
    pub blocked: bool,
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayRow {
    pub todo: TodayTodo,
    pub tick: Option<TodayTick>,
    pub source: TodaySource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminder: Option<TodayReminder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayChange {
    pub todo: TodayTodo,
    pub tick: Option<TodayTick>,
    pub previous_todo: Option<TodayTodo>,
    pub previous_tick: Option<TodayTick>,
    pub source: TodaySource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum TodayAction {
    Add {
        target: TodayTarget,
        note: Option<String>,
        day: Option<TodayBucket>,
        #[serde(default)]
        tomorrow: bool,
    },
    Change {
        row: String,
        words: Option<String>,
        /// An empty note clears it.
        note: Option<String>,
        day: Option<TodayBucket>,
        #[serde(default)]
        tomorrow: bool,
        before: Option<String>,
        after: Option<String>,
    },
    Done {
        row: String,
        day: Option<TodayBucket>,
        undo: bool,
    },
    Reorder {
        row: String,
        day: NaiveDate,
        before: Option<String>,
        after: Option<String>,
    },
    Remove {
        row: String,
    },
    Delegate {
        row: String,
        delegation: Option<TodayDelegation>,
    },
    Undo {
        request_id: String,
    },
}

impl Workspace {
    /// Convert a supplied local clock reading at the 04:00 wall-clock boundary.
    /// A persisted high-water mark also covers restarts, travel and clock rollback.
    pub fn today_day(&self, local: DateTime<impl TimeZone>) -> Result<NaiveDate, Error> {
        current_day(&self.connection, local)
    }

    /// Read explicitly scheduled items and the ticks recorded for that day.
    pub fn today_list(&self, bucket: TodayBucket) -> Result<Vec<TodayRow>, Error> {
        crate::read_scope::run(&self.connection, |_| self.read_today(bucket, false))
    }

    /// Read Today's scheduled and carried to-dos and its completed items.
    pub fn today_list_through(&self, day: NaiveDate) -> Result<Vec<TodayRow>, Error> {
        crate::read_scope::run(&self.connection, |_| {
            self.read_today(TodayBucket::Date(day), true)
        })
    }

    fn read_today(&self, bucket: TodayBucket, carry: bool) -> Result<Vec<TodayRow>, Error> {
        let connection = &self.connection;
        let mut todos = read_todos(connection, bucket, carry)?;
        let dismissed = crate::inbox::dismissed_review_ticket_ids(connection)?;
        if !dismissed.is_empty() {
            todos.retain(|todo| !matches!(
                &todo.target,
                TodayTarget::Record { kind: TodayRecordKind::Ticket, id } if dismissed.contains(id)
            ));
        }
        let TodayBucket::Date(day) = bucket else {
            return todos
                .into_iter()
                .map(|todo| self.today_row(todo, None))
                .collect();
        };
        let mut statement = connection.prepare_cached(
            "SELECT payload FROM today_ticks WHERE day = ?1 AND json_extract(payload, '$.done') = 1",
        )?;
        let ticks: Vec<TodayTick> = decode_rows(&mut statement, [day.to_string()])?;
        for tick in &ticks {
            if !todos.iter().any(|todo| todo.id == tick.todo_id) {
                todos.push(tick.snapshot.clone());
            }
        }
        let ticks: std::collections::HashMap<_, _> = ticks
            .into_iter()
            .map(|tick| (tick.todo_id.clone(), tick))
            .collect();
        todos.sort_by(|a, b| (a.rank, &a.id).cmp(&(b.rank, &b.id)));
        todos
            .into_iter()
            .map(|todo| {
                let tick = ticks.get(&todo.id).cloned();
                self.today_row(todo, tick)
            })
            .collect()
    }

    fn today_row(&self, todo: TodayTodo, tick: Option<TodayTick>) -> Result<TodayRow, Error> {
        let mut source = self.today_source(&todo.target)?;
        if source.missing
            && let Some(title) = &todo.source_title
        {
            source.title.clone_from(title);
        }
        Ok(TodayRow {
            todo,
            tick,
            source,
            reminder: None,
        })
    }

    /// Outcomes actually written by this planning Turn, in write order.
    pub fn today_changes_for_turn(
        &self,
        chat_id: &str,
        turn_id: &str,
    ) -> Result<Vec<(String, TodayChange)>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT r.id, r.outcome FROM today_write_turns w
             JOIN request_outcomes r ON r.id = w.request_id
             WHERE w.chat_id = ?1 AND w.turn_id = ?2 ORDER BY w.rowid",
        )?;
        statement
            .query_map(params![chat_id, turn_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .map(|row| {
                let (id, outcome) = row?;
                let WriteResult::Today(change) = serde_json::from_str(&outcome)? else {
                    return Err(invalid("the receipt did not change Today"));
                };
                Ok((id, change))
            })
            .collect()
    }

    pub(crate) fn remember_today_write(&self, request_id: &str) -> Result<(), Error> {
        let author = conversation::planning_writer(&self.connection)?
            .map(|(chat, claim)| (chat, Some(claim)))
            .or(crate::chats::writer(&self.connection)?);
        let Some((chat_id, Some(turn_id))) = author else {
            return Ok(());
        };
        self.connection.execute(
            "INSERT INTO today_write_turns(request_id, chat_id, turn_id) VALUES (?1, ?2, ?3)",
            params![request_id, chat_id, turn_id],
        )?;
        Ok(())
    }

    pub(crate) fn apply_today(&self, action: TodayAction) -> Result<TodayChange, Error> {
        let connection = &self.connection;
        let mut result = match action {
            TodayAction::Add {
                target,
                note,
                day,
                tomorrow,
            } => {
                let day = self.resolve_today_bucket(day, tomorrow)?;
                let target = match target {
                    TodayTarget::Text { words } => self.today_words_target(&words)?,
                    TodayTarget::Record {
                        kind: TodayRecordKind::Ticket,
                        id,
                    } => TodayTarget::ticket(self.today_ticket_id(&id)?),
                    target => target,
                };
                let source = self.today_source(&target)?;
                if source.missing || source.trashed {
                    return Err(invalid("the source record is unavailable"));
                }
                let id = target.todo_id()?;
                let previous = load_todo(connection, &id)?;
                let note = note.map(|note| note_value(&note)).transpose()?;
                let mut todo = match previous.clone() {
                    Some(todo) if todo.bucket == day && todo.deleted_at.is_none() => {
                        return Ok(Self::today_change(
                            todo.clone(),
                            Some(todo),
                            None,
                            None,
                            source,
                        ));
                    }
                    Some(todo) => todo,
                    None => {
                        let time = provenance::now(connection)?;
                        TodayTodo {
                            id,
                            target,
                            source_title: None,
                            note: None,
                            bucket: day,
                            rank: 0,
                            origin: provenance::RecordOrigin::capture(
                                connection,
                                time.clone(),
                                None,
                                None,
                            )?,
                            added_day: None,
                            seen_completion: None,
                            delegation: None,
                            revision: String::new(),
                            updated_at: time,
                            deleted_at: None,
                        }
                    }
                };
                if let Some(note) = note {
                    todo.note = note;
                }
                if matches!(todo.target, TodayTarget::Record { .. }) {
                    todo.source_title = Some(source.title.clone());
                }
                if let TodayTarget::Record {
                    kind: TodayRecordKind::Ticket,
                    id,
                } = &todo.target
                    && (previous.is_none() || todo.deleted_at.is_some())
                {
                    todo.added_day = Some(self.today_day(Local::now())?);
                    todo.seen_completion = if source.status == Some(Status::Done) {
                        crate::history::current_status_origin(connection, id, "Done")?
                    } else {
                        None
                    };
                }
                todo.bucket = day;
                todo.rank = position(connection, day, &todo.id, None, None)?;
                todo.deleted_at = None;
                Self::today_change(todo, previous, None, None, source)
            }
            TodayAction::Change {
                row,
                words,
                note,
                day,
                tomorrow,
                before,
                after,
            } => {
                let previous = self.find_todo(&row)?;
                let mut todo = previous.clone();
                if let Some(words) = words {
                    match &mut todo.target {
                        TodayTarget::Text { words: current } => *current = title(&words)?,
                        TodayTarget::Record { .. } => {
                            return Err(invalid("rename the source record to change its title"));
                        }
                    }
                }
                if let Some(note) = note {
                    todo.note = note_value(&note)?;
                }
                if day.is_some() || tomorrow {
                    todo.bucket = self.resolve_today_bucket(day, tomorrow)?;
                }
                if before.is_some() && after.is_some() {
                    return Err(invalid("choose either before or after"));
                }
                if todo.bucket != previous.bucket || before.is_some() || after.is_some() {
                    let before = before
                        .map(|row| self.find_todo(&row).map(|todo| todo.id))
                        .transpose()?;
                    let after = after
                        .map(|row| self.find_todo(&row).map(|todo| todo.id))
                        .transpose()?;
                    todo.rank = position(
                        connection,
                        todo.bucket,
                        &todo.id,
                        before.as_deref(),
                        after.as_deref(),
                    )?;
                }
                let source = self.today_source(&todo.target)?;
                Self::today_change(todo, Some(previous), None, None, source)
            }
            TodayAction::Done { row, day, undo } => {
                let mut todo = self.find_todo(&row)?;
                let previous_todo = todo.clone();
                let day = match day {
                    Some(TodayBucket::Date(day)) => day,
                    Some(TodayBucket::Later) => {
                        return Err(invalid("choose a date to record a tick"));
                    }
                    None if undo => self
                        .latest_tick(&todo)?
                        .unwrap_or(self.today_day(Local::now())?),
                    None => self.today_day(Local::now())?,
                };
                let previous_tick = load_tick(connection, &todo.id, day)?;
                let tick = if let Some(existing) = previous_tick
                    .as_ref()
                    .filter(|existing| existing.done != undo)
                {
                    existing.clone()
                } else {
                    TodayTick {
                        todo_id: todo.id.clone(),
                        day,
                        done: !undo,
                        automatic: false,
                        updated_at: provenance::now(connection)?,
                        revision: Uuid::new_v4().to_string(),
                        snapshot: todo.clone(),
                    }
                };
                if Some(&tick) != previous_tick.as_ref() {
                    save_tick(connection, &tick)?;
                }
                if undo
                    && previous_tick
                        .as_ref()
                        .is_some_and(|tick| tick.done || tick.automatic)
                {
                    let mut others = open_today_todos(connection, day)?;
                    others.retain(|other| other.id != todo.id);
                    if let Some(last) = others.last()
                        && last.rank >= todo.rank
                    {
                        todo.rank = rank_between(Some(last), None)
                            .ok_or_else(|| invalid("the to-do cannot be moved to the end"))?;
                        touch_todo(connection, &mut todo)?;
                    }
                }
                let source = self.today_source(&todo.target)?;
                return Ok(Self::today_change(
                    todo,
                    Some(previous_todo),
                    Some(tick),
                    previous_tick,
                    source,
                ));
            }
            TodayAction::Reorder {
                row,
                day,
                before,
                after,
            } => {
                if before.is_some() == after.is_some() {
                    return Err(invalid("choose either before or after"));
                }
                let now = Local::now();
                let mut rows: Vec<_> = self
                    .today_desktop_rows(TodayBucket::Date(day), true, now)?
                    .into_iter()
                    .filter(|row| !row.tick.as_ref().is_some_and(|tick| tick.done))
                    .map(|row| row.todo)
                    .collect();
                let row = if row.starts_with("reminder:") {
                    row
                } else {
                    self.find_todo(&row)?.id
                };
                let old_index = rows
                    .iter()
                    .position(|item| item.id == row)
                    .ok_or_else(|| invalid("the to-do is no longer open on this day"))?;
                let mut previous = rows.remove(old_index);
                let mut todo = previous.clone();
                let source = self.today_source(&todo.target)?;
                let index = insertion_index(&rows, before.as_deref(), after.as_deref())?;
                if index != old_index {
                    let (rank, renumbered) = rank_at(connection, &mut rows, index)?;
                    todo.rank = rank;
                    // Undo uses the same neighbours in their new numbering.
                    if renumbered {
                        let prior = old_index.checked_sub(1).and_then(|i| rows.get(i));
                        let next = rows.get(old_index);
                        previous.rank = rank_between(prior, next)
                            .ok_or_else(|| invalid("the list cannot be reordered"))?;
                    }
                }
                if todo.id.starts_with("reminder:") {
                    if todo.rank != previous.rank {
                        touch_reminder_rank(connection, &mut todo)?;
                    }
                    return Ok(Self::today_change(todo, Some(previous), None, None, source));
                }
                Self::today_change(todo, Some(previous), None, None, source)
            }
            TodayAction::Remove { row } => {
                let previous = self.find_todo(&row)?;
                let mut todo = previous.clone();
                todo.deleted_at = Some(provenance::now(connection)?);
                let source = self.today_source(&todo.target)?;
                Self::today_change(todo, Some(previous), None, None, source)
            }
            TodayAction::Delegate { row, delegation } => {
                let previous = self.find_todo(&row)?;
                let mut todo = previous.clone();
                if !matches!(
                    todo.target,
                    TodayTarget::Text { .. }
                        | TodayTarget::Record {
                            kind: TodayRecordKind::Ticket,
                            ..
                        }
                ) {
                    return Err(invalid("only a ticket or a written to-do can be delegated"));
                }
                if let Some(owner) = &delegation {
                    for label in [&owner.agent_label, &owner.device_label] {
                        if provenance::label(label).as_deref() != Some(label) {
                            return Err(invalid("use a short agent and computer name"));
                        }
                    }
                    if Uuid::parse_str(&owner.device_id).is_err() {
                        return Err(invalid("the delegation needs a computer ID"));
                    }
                    DateTime::parse_from_rfc3339(&owner.since)
                        .map_err(|_| invalid("the delegation needs a start time"))?;
                }
                todo.delegation = delegation;
                let source = self.today_source(&todo.target)?;
                Self::today_change(todo, Some(previous), None, None, source)
            }
            TodayAction::Undo { request_id } => return self.undo_today(&request_id),
        };
        if result.previous_todo.as_ref() != Some(&result.todo) {
            touch_todo(connection, &mut result.todo)?;
        }
        Ok(result)
    }

    fn resolve_today_bucket(
        &self,
        day: Option<TodayBucket>,
        tomorrow: bool,
    ) -> Result<TodayBucket, Error> {
        match (day, tomorrow) {
            (Some(_), true) => Err(invalid("choose either a date or tomorrow")),
            (Some(bucket), false) => Ok(bucket),
            (None, tomorrow) => {
                let today = self.today_day(Local::now())?;
                if tomorrow {
                    return today
                        .succ_opt()
                        .map(TodayBucket::Date)
                        .ok_or_else(|| invalid("tomorrow is out of range"));
                }
                Ok(TodayBucket::Date(today))
            }
        }
    }

    fn today_change(
        todo: TodayTodo,
        previous_todo: Option<TodayTodo>,
        tick: Option<TodayTick>,
        previous_tick: Option<TodayTick>,
        source: TodaySource,
    ) -> TodayChange {
        TodayChange {
            todo,
            tick,
            previous_todo,
            previous_tick,
            source,
        }
    }

    fn today_ticket_id(&self, id_or_reference: &str) -> Result<String, Error> {
        self.connection
            .query_row(
                "SELECT id FROM tickets WHERE id = ?1 OR reference = ?1",
                [id_or_reference],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(id_or_reference.into()))
    }

    fn find_todo(&self, row: &str) -> Result<TodayTodo, Error> {
        let found = load_todo(&self.connection, row)?;
        let todo = match found {
            Some(todo) => Some(todo),
            None => {
                let id = self.today_ticket_id(row)?;
                load_todo(&self.connection, &TodayTarget::ticket(id).todo_id()?)?
            }
        };
        todo.filter(|todo| todo.deleted_at.is_none())
            .ok_or_else(|| Error::NotFound(row.into()))
    }

    fn latest_tick(&self, todo: &TodayTodo) -> Result<Option<NaiveDate>, Error> {
        let day: Option<String> = self.connection.query_row(
            "SELECT day FROM today_ticks WHERE todo_id = ?1 AND json_extract(payload, '$.done') = 1
             ORDER BY day DESC LIMIT 1", [&todo.id], |row| row.get(0),
        ).optional()?;
        day.as_deref().map(parse_day).transpose()
    }

    fn today_words_target(&self, words: &str) -> Result<TodayTarget, Error> {
        let words = title(words)?;
        let link = words.strip_prefix("ticketd://ticket/");
        if link.is_some()
            || (!words.contains(char::is_whitespace)
                && words.to_ascii_uppercase().starts_with("T-"))
        {
            let reference = link.unwrap_or(&words);
            let key = if reference.starts_with("T-") || reference.starts_with("t-") {
                reference.to_ascii_uppercase()
            } else {
                reference.to_owned()
            };
            match self.today_ticket_id(&key) {
                Ok(id) => return Ok(TodayTarget::ticket(id)),
                Err(Error::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(TodayTarget::Text { words })
    }

    pub(crate) fn add_today_many(
        &self,
        targets: Vec<TodayTarget>,
        day: Option<TodayBucket>,
    ) -> Result<Vec<TodayChange>, Error> {
        if targets.is_empty() || targets.len() > 50 {
            return Err(invalid("add between 1 and 50 to-dos at once"));
        }
        let day = Some(self.resolve_today_bucket(day, false)?);
        targets
            .into_iter()
            .map(|target| {
                self.apply_today(TodayAction::Add {
                    target,
                    note: None,
                    day,
                    tomorrow: false,
                })
            })
            .collect()
    }

    pub(crate) fn convert_today(&self, row: &str, ticket: &str) -> Result<Vec<TodayChange>, Error> {
        let source = self.find_todo(row)?;
        if !matches!(source.target, TodayTarget::Text { .. }) {
            return Err(invalid(
                "only a to-do with your own words can become a ticket",
            ));
        }
        let mut added = self.apply_today(TodayAction::Add {
            target: TodayTarget::ticket(ticket),
            day: Some(source.bucket),
            tomorrow: false,
            note: source.note.clone(),
        })?;
        added.todo.rank = source.rank;
        touch_todo(&self.connection, &mut added.todo)?;
        let removed = self.apply_today(TodayAction::Remove { row: source.id })?;
        Ok(vec![added, removed])
    }

    pub(crate) fn undo_today_many(&self, request_id: &str) -> Result<Vec<TodayChange>, Error> {
        let Some((_, receipt)) = write_scope::request_outcome(&self.connection, request_id)? else {
            return Err(Error::NotFound(request_id.into()));
        };
        let WriteResult::TodayBatch(changes) = serde_json::from_str(&receipt)? else {
            return Err(invalid("the request did not add to-dos"));
        };
        changes
            .into_iter()
            .rev()
            .filter(|change| change.previous_todo.as_ref() != Some(&change.todo))
            .map(|change| self.restore_today_change(change))
            .collect()
    }

    fn undo_today(&self, request_id: &str) -> Result<TodayChange, Error> {
        let connection = &self.connection;
        let Some((_, saved)) = write_scope::request_outcome(connection, request_id)? else {
            return Err(Error::NotFound(request_id.into()));
        };
        match serde_json::from_str(&saved)? {
            WriteResult::Today(change) | WriteResult::TodayReminder(Some(change)) => {
                self.restore_today_change(change)
            }
            _ => Err(invalid("the request did not change Today")),
        }
    }

    fn restore_today_change(&self, change: TodayChange) -> Result<TodayChange, Error> {
        let connection = &self.connection;
        if change.todo.id.starts_with("reminder:") {
            let current = self
                .today_reminder_rows(Local::now())?
                .into_iter()
                .map(|(_, row)| row.todo)
                .find(|todo| todo.id == change.todo.id && todo.revision == change.todo.revision)
                .ok_or(Error::TodayUndoChanged)?;
            let mut previous = change.previous_todo.ok_or(Error::TodayUndoChanged)?;
            touch_reminder_rank(connection, &mut previous)?;
            let source = self.today_source(&previous.target)?;
            return Ok(Self::today_change(
                previous,
                Some(current),
                None,
                None,
                source,
            ));
        }
        let Some(current) = load_todo(connection, &change.todo.id)? else {
            return Err(Error::TodayUndoChanged);
        };
        let source = self.today_source(&current.target)?;
        if let Some(tick) = change.tick {
            let current_tick = load_tick(connection, &tick.todo_id, tick.day)?;
            if current_tick.as_ref().map(|current| &current.revision) != Some(&tick.revision) {
                return Err(Error::TodayUndoChanged);
            }
            if change.previous_tick.as_ref() == Some(&tick)
                && change.previous_todo.as_ref() == Some(&change.todo)
            {
                return Ok(Self::today_change(
                    current.clone(),
                    Some(current),
                    Some(tick),
                    current_tick,
                    source,
                ));
            }
            let mut restored = change.previous_tick.unwrap_or(TodayTick {
                done: false,
                ..tick
            });
            restored.updated_at = provenance::now(connection)?;
            restored.revision = Uuid::new_v4().to_string();
            save_tick(connection, &restored)?;
            let todo = match change
                .previous_todo
                .filter(|previous| previous != &change.todo)
            {
                Some(mut previous) => {
                    if current.revision != change.todo.revision {
                        return Err(Error::TodayUndoChanged);
                    }
                    touch_todo(connection, &mut previous)?;
                    previous
                }
                None => current.clone(),
            };
            return Ok(Self::today_change(
                todo,
                Some(current),
                Some(restored),
                current_tick,
                source,
            ));
        }
        if current.revision != change.todo.revision {
            return Err(Error::TodayUndoChanged);
        }
        let mut restored = change.previous_todo.unwrap_or_else(|| TodayTodo {
            deleted_at: Some(current.updated_at.clone()),
            ..current.clone()
        });
        if restored != current {
            touch_todo(connection, &mut restored)?;
        }
        let source = self.today_source(&restored.target)?;
        Ok(Self::today_change(
            restored,
            Some(current),
            None,
            None,
            source,
        ))
    }

    fn today_source(&self, target: &TodayTarget) -> Result<TodaySource, Error> {
        let mut source = TodaySource {
            title: String::new(),
            reference: None,
            trashed: false,
            missing: false,
            archived: false,
            externally_owned: false,
            blocked: false,
            status: None,
        };
        let (kind, id) = match target {
            TodayTarget::Text { words } => {
                source.title = words.clone();
                return Ok(source);
            }
            TodayTarget::Record { kind, id } => (*kind, id),
        };
        if kind == TodayRecordKind::Ticket {
            let sql = format!(
                "SELECT title, reference, trashed, status,
                    EXISTS(SELECT 1 FROM external_ownership o WHERE o.ticket_id = tickets.id AND o.authority = 'external'),
                    EXISTS(SELECT 1 FROM dependencies d JOIN tickets b ON b.id = d.blocker_id
                           WHERE d.dependent_id = tickets.id AND {})
                 FROM tickets WHERE id = ?1",
                crate::readiness::unresolved_sql("b.status"),
            );
            let saved = self
                .connection
                .query_row(&sql, [id], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get::<_, String>(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                })
                .optional()?;
            if let Some((title, reference, trashed, status, externally_owned, blocked)) = saved {
                return Ok(TodaySource {
                    title,
                    reference: Some(reference),
                    trashed,
                    missing: false,
                    archived: false,
                    externally_owned,
                    blocked,
                    status: Some(
                        status
                            .parse()
                            .map_err(|_| invalid("the ticket status is unrecognized"))?,
                    ),
                });
            }
            source.title = "Ticket".into();
            source.missing = true;
            return Ok(source);
        }
        let (sql, label) = match kind {
            TodayRecordKind::Plan => ("SELECT name, 0, archived FROM plans WHERE id = ?1", "Plan"),
            TodayRecordKind::Document => (
                "SELECT title, trashed, 0 FROM documents WHERE id = ?1",
                "Document",
            ),
            TodayRecordKind::Artifact => (
                "SELECT title, 0, archived FROM artifacts WHERE id = ?1",
                "Artifact",
            ),
            TodayRecordKind::Whiteboard => (
                "SELECT name, trashed, 0 FROM boards WHERE id = ?1",
                "Whiteboard",
            ),
            TodayRecordKind::Chat => (
                "SELECT title, trashed, archived FROM chats WHERE id = ?1",
                "Chat",
            ),
            TodayRecordKind::Ticket => return Err(invalid("expected a non-ticket record")),
        };
        let saved: Option<(Option<String>, bool, bool)> = self
            .connection
            .query_row(sql, [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .optional()?;
        source.missing = saved.is_none();
        let (title, trashed, archived) = saved.unwrap_or_default();
        source.title = title.unwrap_or_else(|| label.into());
        source.trashed = trashed;
        source.archived = archived;
        Ok(source)
    }
}

fn current_day(
    connection: &Connection,
    local: DateTime<impl TimeZone>,
) -> Result<NaiveDate, Error> {
    let day = today_date(local.naive_local())?;
    let saved: Option<String> = connection
        .query_row("SELECT day FROM today_clock WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    if let Some(saved) = saved {
        let saved = parse_day(&saved)?;
        if saved >= day {
            return Ok(saved);
        }
    }
    let sql = "INSERT INTO today_clock(id, day) VALUES (1, ?1)
                   ON CONFLICT(id) DO UPDATE SET day = MAX(day, excluded.day) RETURNING day";
    match connection.query_row(sql, [day.to_string()], |row| row.get::<_, String>(0)) {
        Ok(saved) => parse_day(&saved),
        Err(rusqlite::Error::SqliteFailure(failure, _))
            if failure.code == rusqlite::ErrorCode::ReadOnly =>
        {
            Ok(day)
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn record_ticket_status(
    connection: &Connection,
    id: &str,
    before: Status,
    after: Status,
    local_person: bool,
) -> Result<(), Error> {
    if before == after
        || !(before == Status::Done
            || after == Status::Done
            || (local_person && after == Status::InProgress))
    {
        return Ok(());
    }
    let target = TodayTarget::ticket(id);
    let todo_id = target.todo_id()?;
    let todo = load_todo(connection, &todo_id)?.filter(|todo| todo.deleted_at.is_none());
    let local = Local::now();
    let day = current_day(connection, local)?;
    if before == Status::Done || after == Status::Done {
        let wall_day = today_date(local.naive_local())?;
        let rollback = (wall_day < day).then(|| wall_day.to_string());
        // A peer may receive all of a day's origins without seeing each ticket snapshot.
        connection.execute(
            "WITH latest AS (
                 SELECT number, origin_id FROM ticket_history WHERE ticket_id = ?1 AND kind = 'status'
                 ORDER BY number DESC LIMIT 1
             )
             UPDATE record_origins SET today_day = ?2, today_wall_day = ?4, today_order = (
                 SELECT MIN(COALESCE(MAX(o.today_order), 0) + 1, ?3)
                 FROM record_origins o
                 WHERE o.kind = 'status' AND o.ticket_id = ?1 AND o.today_day = ?2
             ), today_predecessor = (
                 SELECT h.origin_id FROM ticket_history h
                 WHERE h.ticket_id = ?1 AND h.kind = 'status' AND h.number < (SELECT number FROM latest)
                   AND h.from_value <> h.to_value AND (h.from_value = 'Done' OR h.to_value = 'Done')
                 ORDER BY h.number DESC LIMIT 1
             ) WHERE id = (SELECT origin_id FROM latest)",
            params![id, day.to_string(), u32::MAX, rollback],
        )?;
    }
    if todo.is_none() && (!local_person || after != Status::InProgress) {
        return Ok(());
    }
    if todo.is_none() && local_person && after == Status::InProgress {
        let source_title =
            connection.query_row("SELECT title FROM tickets WHERE id = ?1", [id], |row| {
                row.get(0)
            })?;
        let bucket = TodayBucket::Date(day);
        let time = provenance::now(connection)?;
        let mut todo = TodayTodo {
            rank: position(connection, bucket, &todo_id, None, None)?,
            id: todo_id,
            target,
            source_title: Some(source_title),
            note: None,
            bucket,
            origin: provenance::RecordOrigin::capture(connection, time.clone(), None, None)?,
            added_day: Some(day),
            seen_completion: None,
            delegation: None,
            updated_at: time,
            revision: String::new(),
            deleted_at: None,
        };
        return touch_todo(connection, &mut todo);
    }
    reconcile_ticket_on_day(connection, id, Some(day))
}

/// Either the status snapshot, its origin, or the to-do can arrive first.
pub(crate) fn reconcile_today_ticket(connection: &Connection, id: &str) -> Result<(), Error> {
    reconcile_ticket_on_day(connection, id, None)
}

fn reconcile_ticket_on_day(
    connection: &Connection,
    id: &str,
    recorded_here: Option<NaiveDate>,
) -> Result<(), Error> {
    let todo_id = TodayTarget::ticket(id).todo_id()?;
    let Some(todo) = load_todo(connection, &todo_id)?.filter(|todo| todo.deleted_at.is_none())
    else {
        return Ok(());
    };
    let transition = connection
        .query_row(
            "SELECT t.status, COALESCE(o.created_at, h.timestamp), COALESCE(o.id, h.timestamp),
                    o.today_day, o.today_wall_day IS NOT NULL
         FROM tickets t JOIN ticket_history h ON h.number = (
             SELECT latest.number FROM ticket_history latest
             WHERE latest.ticket_id = t.id AND latest.kind = 'status'
               AND latest.from_value <> latest.to_value ORDER BY latest.number DESC LIMIT 1
         )
         LEFT JOIN record_origins o ON o.id = h.origin_id AND o.ticket_id = t.id
             AND o.kind = 'status' AND o.to_status = h.to_value AND o.from_status <> o.to_status
         WHERE t.id = ?1 AND t.trashed = 0 AND t.status = h.to_value
           AND (h.sync_snapshot = 0 OR h.origin_id IS NULL OR o.id IS NOT NULL)",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((status, time, origin, saved_day, rolled_back)) = transition else {
        return Ok(());
    };
    let instant = DateTime::parse_from_rfc3339(&time)
        .map_err(|_| invalid("the completion time is invalid"))?;
    let day = match (recorded_here, saved_day) {
        (Some(day), _) => day,
        (_, Some(day)) => parse_day(&day)?,
        _ => today_date(instant.with_timezone(&Local).naive_local())?,
    };
    let done = status == Status::Done.to_string();
    let previous = load_tick(connection, &todo_id, day)?;
    if previous.as_ref().is_some_and(|tick| !tick.automatic) {
        return Ok(());
    }
    // During a recorded rollback, only the effective day and a completion the
    // adding device already saw can establish that the to-do is newer.
    let added_after_completion = recorded_here.is_none()
        && (todo.seen_completion.as_deref() == Some(origin.as_str())
            || todo.added_day.is_some_and(|added| added > day)
            || ((!rolled_back || todo.added_day.is_none())
                && DateTime::parse_from_rfc3339(&todo.origin.created_at)
                    .is_ok_and(|created| created > instant)));
    if previous.is_none()
        && (!done
            || !matches!(todo.bucket, TodayBucket::Date(date) if date <= day)
            || added_after_completion)
    {
        return Ok(());
    }
    let namespace = Uuid::from_u128(0x1b9b9e47_7cff_4db7_bbc0_d16c74df1ffd);
    let revision = Uuid::new_v5(
        &namespace,
        format!("{todo_id}:{origin}:{status}").as_bytes(),
    )
    .to_string();
    if previous
        .as_ref()
        .is_some_and(|tick| tick.revision == revision)
    {
        return Ok(());
    }
    save_tick(
        connection,
        &TodayTick {
            todo_id,
            day,
            done,
            automatic: true,
            updated_at: time,
            revision,
            snapshot: previous.map_or(todo, |tick| tick.snapshot),
        },
    )
}

fn parse_day(value: &str) -> Result<NaiveDate, Error> {
    value
        .parse()
        .map_err(|_| invalid("expected a date in YYYY-MM-DD format"))
}

fn invalid(message: &str) -> Error {
    Error::InvalidToday(message.into())
}

fn title(words: &str) -> Result<String, Error> {
    let words = words.trim();
    if words.is_empty() || words.chars().count() > 1000 || words.contains('\0') {
        return Err(invalid("write between 1 and 1,000 characters"));
    }
    Ok(words.into())
}

fn note_value(note: &str) -> Result<Option<String>, Error> {
    let note = note.trim();
    if note.contains('\0') {
        return Err(invalid("the note contains a null character"));
    }
    Ok((!note.is_empty()).then(|| note.into()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodayReminderChange {
    pub reference: String,
    pub expected: Option<String>,
    pub due_at: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tick_joined: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayReminder {
    pub due_at: String,
    pub standalone: bool,
    pub due: bool,
    #[serde(skip)]
    promoted: bool,
}

#[derive(Debug, Serialize)]
pub struct TodayTicketWork {
    pub reference: String,
    pub title: String,
    pub agent: String,
    pub device: Option<String>,
    pub since: String,
    pub last_word: String,
}

#[derive(Debug, Serialize)]
pub struct TodayCompletedTicket {
    pub reference: String,
    pub title: String,
    pub agent: Option<String>,
}
impl Workspace {
    pub fn today_device(&self) -> Result<(String, Option<String>), Error> {
        Ok((
            crate::chats::journal::workspace_generation(&self.connection)?,
            crate::sync::known_desktop_name(&self.connection)?,
        ))
    }

    /// CLI activity is evidence of recent work. There is no remote process to query.
    pub fn today_ticket_work(
        &self,
        now: DateTime<impl TimeZone>,
    ) -> Result<Vec<TodayTicketWork>, Error> {
        let cutoff = (now - chrono::TimeDelta::hours(12)).to_rfc3339();
        let mut statement = self.connection.prepare_cached(
            "SELECT t.reference, t.title, o.actor, o.device_label,
                    MIN(o.created_at), MAX(o.created_at)
             FROM record_origins o JOIN tickets t ON t.id = o.ticket_id
             WHERE t.trashed = 0 AND t.status = 'In progress'
               AND o.channel = 'command_line' AND o.actor IS NOT NULL
               AND o.actor COLLATE NOCASE NOT IN ('local-person', 'person')
               AND julianday(o.created_at) > julianday(?1)
             GROUP BY t.id, o.actor, o.device_label",
        )?;
        let rows = statement.query_map([cutoff], |row| {
            Ok(TodayTicketWork {
                reference: row.get(0)?,
                title: row.get(1)?,
                agent: row.get(2)?,
                device: row.get(3)?,
                since: row.get(4)?,
                last_word: row.get(5)?,
            })
        })?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    pub(crate) fn today_non_chat_work(&self) -> Result<Vec<String>, Error> {
        let mut statement = self.connection.prepare_cached(
            "WITH busy AS (
                 SELECT json_extract(payload, '$.target.id') AS id FROM today_todos
                 WHERE json_extract(payload, '$.target.kind') = 'ticket'
                   AND json_extract(payload, '$.deleted_at') IS NULL
                   AND json_extract(payload, '$.delegation.device_id') <> ?1
                   AND COALESCE(json_extract(payload, '$.delegation.answered'), 0) = 0
                 UNION
                 SELECT o.ticket_id FROM record_origins o JOIN tickets t ON t.id = o.ticket_id
                 WHERE t.status = 'In progress' AND o.channel = 'command_line'
                   AND o.actor IS NOT NULL AND o.actor COLLATE NOCASE NOT IN ('local-person', 'person')
                   AND julianday(o.created_at) > julianday('now', '-12 hours')
             )
             SELECT t.reference FROM busy JOIN tickets t ON t.id = busy.id
             WHERE t.trashed = 0 AND t.status IN ('Todo', 'In progress')
             UNION
             SELECT t.reference FROM automation_runs r CROSS JOIN tickets t ON t.id = r.ticket_id
             WHERE t.trashed = 0 AND r.status IN ('queued', 'running')",
        )?;
        let device = crate::chats::journal::workspace_generation(&self.connection)?;
        let rows = statement.query_map([device], |row| row.get(0))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Current ticket state and the latest actual status transition decide a completion.
    pub fn today_completed_tickets(
        &self,
        day: NaiveDate,
        zone: impl TimeZone,
    ) -> Result<Vec<TodayCompletedTicket>, Error> {
        let midnight = day
            .and_hms_opt(4, 0, 0)
            .and_then(|start| zone.from_local_datetime(&start).earliest())
            .ok_or_else(|| invalid("the day starts at an invalid local time"))?;
        let mut statement = self.connection.prepare_cached(
            "SELECT t.reference, t.title, COALESCE(origin.created_at, h.timestamp),
                    COALESCE(origin.actor, h.editing_agent), origin.today_day
             FROM tickets t JOIN ticket_history h ON h.number = (
                 SELECT h2.number FROM ticket_history h2
                 WHERE h2.ticket_id = t.id AND h2.kind = 'status' AND h2.from_value <> h2.to_value
                 ORDER BY h2.number DESC LIMIT 1
             )
             LEFT JOIN record_origins origin ON origin.id = h.origin_id
                AND origin.kind = 'status' AND origin.ticket_id = t.id AND origin.to_status = h.to_value
             WHERE t.trashed = 0 AND t.status = 'Done' AND h.to_value = 'Done'
               AND (h.sync_snapshot = 0 OR h.origin_id IS NULL OR origin.id IS NOT NULL)
               AND (origin.today_day = ?2 OR (origin.today_day IS NULL
                    AND julianday(COALESCE(origin.created_at, h.timestamp)) >= julianday(?1)))
               AND NOT EXISTS (
                   SELECT 1 FROM external_ownership o
                   WHERE o.ticket_id = t.id AND o.authority = 'external'
               )
             ORDER BY julianday(COALESCE(origin.created_at, h.timestamp)) DESC, t.reference",
        )?;
        let rows = statement.query_map(params![midnight.to_rfc3339(), day.to_string()], |row| {
            Ok((
                TodayCompletedTicket {
                    reference: row.get(0)?,
                    title: row.get(1)?,
                    agent: row.get(3)?,
                },
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut completed = Vec::new();
        for row in rows {
            let (ticket, timestamp, saved_day) = row?;
            if saved_day.is_some() {
                completed.push(ticket);
                continue;
            }
            let parsed = DateTime::parse_from_rfc3339(&timestamp)
                .map_err(|_| invalid("the completion time is invalid"))?;
            if today_date(parsed.with_timezone(&zone).naive_local())? == day {
                completed.push(ticket);
            }
        }
        Ok(completed)
    }
    pub fn today_desktop_rows(
        &self,
        bucket: TodayBucket,
        carry: bool,
        now: DateTime<impl TimeZone>,
    ) -> Result<Vec<TodayRow>, Error> {
        let promote = carry && bucket == TodayBucket::Date(self.today_day(now.clone())?);
        let TodayBucket::Date(day) = bucket else {
            return self.read(|_| self.read_today(bucket, carry));
        };
        let load = || -> Result<_, Error> {
            Ok((
                self.read_today(bucket, carry)?,
                self.today_reminder_rows(now.clone())?,
            ))
        };
        let visible = |date| date == day || (carry && date < day);
        let due = |row: &TodayRow| {
            row.reminder
                .as_ref()
                .is_some_and(|reminder| reminder.due && !reminder.promoted)
        };
        let order = |mut rows: Vec<TodayRow>,
                     reminders: Vec<(NaiveDate, TodayRow)>,
                     writer: Option<&Connection>|
         -> Result<_, Error> {
            let mut first_rank = rows
                .iter()
                .map(|row| row.todo.rank)
                .chain(reminders.iter().filter_map(|(_, row)| {
                    (row.todo.revision != row.todo.origin.created_at).then_some(row.todo.rank)
                }))
                .min()
                .unwrap_or_default();
            for (date, mut reminder) in reminders {
                if !visible(date) {
                    continue;
                }
                if let Some(connection) = writer
                    && due(&reminder)
                {
                    first_rank = first_rank.saturating_sub(RANK_STEP);
                    reminder.todo.rank = first_rank;
                    touch_reminder_rank(connection, &mut reminder.todo)?;
                    connection.execute(
                        "UPDATE today_reminder_order SET promoted = 1 WHERE revision = ?1",
                        [&reminder.todo.revision],
                    )?;
                    if let Some(joined) = joined_reminder(&mut rows, &reminder) {
                        joined.todo.rank = first_rank;
                        touch_todo(connection, &mut joined.todo)?;
                    }
                }
                join_reminder(&mut rows, reminder);
            }
            rows.sort_by_key(|row| {
                let unranked = row.reminder.as_ref().is_some_and(|reminder| {
                    reminder.standalone && row.todo.revision == reminder.due_at
                });
                (unranked, row.todo.rank)
            });
            if !carry {
                rows.sort_by_key(|row| row.reminder.is_none());
            }
            Ok(rows)
        };
        let (rows, reminders) = self.read(|_| load())?;
        if promote
            && reminders
                .iter()
                .any(|(date, row)| visible(*date) && due(row))
        {
            write_scope::run(&self.connection, |scope| {
                // Reminder dates and ranks may have changed since the read snapshot.
                let (rows, reminders) = load()?;
                order(rows, reminders, Some(scope))
            })
        } else {
            order(rows, reminders, None)
        }
    }

    fn today_reminder_rows(
        &self,
        now: DateTime<impl TimeZone>,
    ) -> Result<Vec<(NaiveDate, TodayRow)>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT t.id, r.due_at, COALESCE(o.rank, 0), COALESCE(o.revision, r.due_at), COALESCE(o.promoted, 0)
             FROM ticket_reminders r JOIN tickets t ON t.id = r.ticket_id
             LEFT JOIN today_reminder_order o ON o.ticket_id = t.id AND o.due_at = r.due_at
             WHERE r.person = ?1 AND t.trashed = 0 ORDER BY julianday(r.due_at), t.id",
        )?;
        let reminders = statement
            .query_map([crate::inbox::LOCAL_PERSON], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get::<_, String>(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        reminders
            .into_iter()
            .map(|(id, due_at, rank, revision, promoted)| {
                let parsed = DateTime::parse_from_rfc3339(&due_at)
                    .map_err(|_| invalid("the reminder time is invalid"))?;
                let date = today_date(parsed.with_timezone(&now.timezone()).naive_local())?;
                let target = TodayTarget::ticket(id.clone());
                let source = self.today_source(&target)?;
                let id = format!("reminder:{id}");
                Ok((
                    date,
                    TodayRow {
                        todo: TodayTodo {
                            id: id.clone(),
                            target,
                            source_title: Some(source.title.clone()),
                            note: None,
                            bucket: TodayBucket::Date(date),
                            rank,
                            origin: RecordOrigin {
                                id,
                                created_at: due_at.clone(),
                                actor: None,
                                agent_id: None,
                                device_label: None,
                                checkout_label: None,
                                channel: None,
                                source_label: None,
                                work_action: None,
                                outcome: None,
                            },
                            added_day: None,
                            seen_completion: None,
                            delegation: None,
                            updated_at: due_at.clone(),
                            revision,
                            deleted_at: None,
                        },
                        tick: None,
                        source,
                        reminder: Some(TodayReminder {
                            due: parsed.with_timezone(&now.timezone()) <= now,
                            due_at,
                            standalone: true,
                            promoted,
                        }),
                    },
                ))
            })
            .collect()
    }

    /// When the desktop changes an existing reminder's date, a joined to-do
    /// follows it. Removing the reminder leaves the to-do in place.
    pub(crate) fn set_desktop_reminder(
        &mut self,
        reference: &str,
        due_at: Option<&str>,
        zone: impl TimeZone,
    ) -> Result<(), Error> {
        let previous = self.reminder(reference)?;
        self.set_reminder(reference, due_at)?;
        let (Some(previous), Some(next)) = (previous, self.reminder(reference)?) else {
            return Ok(());
        };
        let reminder_day = |instant: &str| {
            let instant = DateTime::parse_from_rfc3339(instant)
                .map_err(|_| invalid("the reminder time is invalid"))?;
            today_date(instant.with_timezone(&zone).naive_local())
        };
        let before = reminder_day(&previous)?;
        let after = reminder_day(&next)?;
        if before == after {
            return Ok(());
        }
        let id = TodayTarget::ticket(self.today_ticket_id(reference)?).todo_id()?;
        let joined = load_todo(&self.connection, &id)?.is_some_and(|todo| {
            todo.bucket == TodayBucket::Date(before) && todo.deleted_at.is_none()
        }) && !load_tick(&self.connection, &id, before)?.is_some_and(|tick| tick.done);
        if joined {
            self.apply_today(TodayAction::Change {
                row: id,
                words: None,
                note: None,
                day: Some(TodayBucket::Date(after)),
                tomorrow: false,
                before: None,
                after: None,
            })?;
        }
        Ok(())
    }

    pub(crate) fn change_today_reminder(
        &mut self,
        change: TodayReminderChange,
        action: Option<TodayAction>,
    ) -> Result<Option<TodayChange>, Error> {
        if self.reminder(&change.reference)? != change.expected {
            return Err(invalid("the reminder changed before this action"));
        }
        let action = if change.tick_joined {
            let (Some(expected), None, None) = (&change.expected, &change.due_at, action) else {
                return Err(invalid(
                    "ticking a joined to-do requires dismissing its reminder",
                ));
            };
            let day = self.today_day(Local::now())?;
            let due = DateTime::parse_from_rfc3339(expected)
                .map_err(|_| invalid("the reminder time is invalid"))?;
            let bucket = TodayBucket::Date(today_date(due.with_timezone(&Local).naive_local())?);
            self.read_today(TodayBucket::Date(day), true)?
                .into_iter()
                .find(|row| {
                    row.source.reference.as_deref() == Some(change.reference.as_str())
                        && row.todo.bucket == bucket
                        && !row.source.trashed
                        && !row.tick.as_ref().is_some_and(|tick| tick.done)
                })
                .map(|row| TodayAction::Done {
                    row: row.todo.id,
                    day: Some(TodayBucket::Date(day)),
                    undo: false,
                })
        } else {
            action
        };
        self.set_reminder(&change.reference, change.due_at.as_deref())?;
        action.map(|action| self.apply_today(action)).transpose()
    }
}

fn joined_reminder<'a>(rows: &'a mut [TodayRow], reminder: &TodayRow) -> Option<&'a mut TodayRow> {
    rows.iter_mut().find(|row| {
        row.todo.target == reminder.todo.target
            && row.todo.bucket == reminder.todo.bucket
            && !row.tick.as_ref().is_some_and(|tick| tick.done)
    })
}

fn join_reminder(rows: &mut Vec<TodayRow>, reminder: TodayRow) {
    if let Some(row) = joined_reminder(rows, &reminder) {
        row.reminder = reminder.reminder.map(|reminder| TodayReminder {
            standalone: false,
            ..reminder
        });
    } else {
        rows.push(reminder);
    }
}

fn touch_reminder_rank(connection: &Connection, todo: &mut TodayTodo) -> Result<(), Error> {
    let TodayTarget::Record {
        kind: TodayRecordKind::Ticket,
        id,
    } = &todo.target
    else {
        return Err(invalid("a reminder must name a ticket"));
    };
    todo.revision = Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO today_reminder_order (ticket_id, due_at, rank, revision) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(ticket_id) DO UPDATE SET due_at = excluded.due_at, rank = excluded.rank,
             revision = excluded.revision,
             promoted = CASE WHEN today_reminder_order.due_at = excluded.due_at THEN promoted ELSE 0 END",
        params![id, todo.origin.created_at, todo.rank, todo.revision],
    )?;
    Ok(())
}

fn today_date(local: chrono::NaiveDateTime) -> Result<NaiveDate, Error> {
    local
        .checked_sub_signed(chrono::TimeDelta::hours(4))
        .map(|day| day.date())
        .ok_or_else(|| invalid("the local date is out of range"))
}

#[derive(Debug, Serialize)]
pub struct TodayPastDay {
    pub day: NaiveDate,
    pub rows: Vec<TodayRow>,
    pub completed_tickets: Vec<TodayCompletedTicket>,
}

#[derive(Debug, Serialize)]
pub struct TodayUpcomingDay {
    pub bucket: TodayBucket,
    pub rows: Vec<TodayRow>,
    pub runs: Vec<TodayScheduledRun>,
}

#[derive(Debug, Serialize)]
pub struct TodayScheduledRun {
    pub id: String,
    pub name: String,
    pub time: chrono::NaiveTime,
}

impl Workspace {
    /// Completed items retain the snapshot from the day they were ticked.
    pub fn today_past(
        &self,
        before: NaiveDate,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<TodayPastDay>, Error> {
        self.read(|_| {
            let before = before.to_string();
            let transitions = "SELECT t.id, t.reference, t.title,
                     COALESCE(o.today_day, date(h.timestamp, 'localtime', '-4 hours')) AS day,
                     COALESCE(h.editing_agent, o.actor) AS agent, h.to_value AS status,
                     julianday(h.timestamp) AS instant, h.origin_id, h.number, o.today_order, o.today_predecessor,
                     CASE WHEN h.number > 0 THEN h.number ELSE (
                         SELECT MAX(snapshot.number) FROM ticket_history snapshot
                         WHERE snapshot.origin_id = h.origin_id AND snapshot.ticket_id = h.ticket_id
                           AND snapshot.kind = 'status' AND snapshot.to_value = h.to_value
                     ) END AS observed_number
                 FROM visible_ticket_history h JOIN tickets t ON t.id = h.ticket_id
                 LEFT JOIN record_origins o ON o.id = h.origin_id AND o.ticket_id = t.id
                 WHERE h.kind = 'status' AND h.from_value <> h.to_value AND t.trashed = 0
                   AND (h.from_value = 'Done' OR h.to_value = 'Done')
                   AND NOT EXISTS (SELECT 1 FROM external_ownership e
                                   WHERE e.ticket_id = t.id AND e.authority = 'external')";
            // A snapshot without an origin can only be ordered by the observations on this device.
            let mut page = self.connection.prepare_cached(&format!(
                "WITH transitions AS ({transitions}), ordered AS (
                     SELECT *, CASE WHEN today_order IS NULL THEN instant ELSE
                         MAX(CASE WHEN today_order IS NOT NULL THEN instant END)
                             OVER (PARTITION BY id, day)
                     END AS order_instant, MAX(observed_number) OVER (PARTITION BY id, day) AS last_observed
                     FROM transitions WHERE day < ?1
                 ), superseded AS (
                     SELECT DISTINCT id, day, today_predecessor
                     FROM ordered WHERE today_predecessor IS NOT NULL
                 ), latest AS (
                     SELECT o.*, row_number() OVER (
                         PARTITION BY o.id, o.day ORDER BY s.today_predecessor IS NOT NULL
                             OR (o.origin_id IS NULL AND o.number < o.last_observed),
                             o.order_instant DESC, o.today_order DESC, o.origin_id DESC, o.number DESC
                     ) AS position
                     FROM ordered o LEFT JOIN superseded s ON s.id = o.id AND s.day = o.day
                         AND s.today_predecessor = o.origin_id
                 ), completions AS (
                     SELECT * FROM latest WHERE position = 1 AND status = 'Done'
                 ), page AS (
                     SELECT day FROM completions
                     UNION
                     SELECT day FROM today_ticks WHERE day < ?1 AND json_extract(payload, '$.done') = 1
                     ORDER BY day DESC LIMIT ?2 OFFSET ?3
                 )
                 SELECT page.day, c.reference, c.title, c.agent
                 FROM page LEFT JOIN completions c ON c.day = page.day
                 ORDER BY page.day DESC, c.instant DESC, c.origin_id DESC, c.number DESC"
            ))?;
            let mut curs = page.query(params![before, limit, offset])?;
            let mut days: Vec<(NaiveDate, Vec<TodayCompletedTicket>)> = Vec::new();
            while let Some(row) = curs.next()? {
                let day = parse_day(&row.get::<_, String>(0)?)?;
                if days.last().is_none_or(|(previous, _)| *previous != day) {
                    days.push((day, Vec::new()));
                }
                if let Some(reference) = row.get(1)?
                    && let Some((_, tickets)) = days.last_mut()
                {
                    tickets.push(TodayCompletedTicket {
                        reference,
                        title: row.get(2)?,
                        agent: row.get(3)?,
                    });
                }
            }
            let mut statement = self.connection.prepare_cached(
                "SELECT payload FROM today_ticks WHERE day = ?1 AND json_extract(payload, '$.done') = 1
                 ORDER BY json_extract(payload, '$.snapshot.rank'), todo_id",
            )?;
            days.into_iter().map(|(day, mut completed_tickets)| {
                    let ticks: Vec<TodayTick> = decode_rows(&mut statement, [day.to_string()])?;
                    let rows = ticks.into_iter()
                        .map(|tick| self.today_row(tick.snapshot.clone(), Some(tick)))
                        .collect::<Result<Vec<_>, _>>()?;
                    let references: std::collections::HashSet<_> = rows.iter()
                        .filter_map(|row| row.source.reference.as_deref()).collect();
                    completed_tickets.retain(|ticket| !references.contains(ticket.reference.as_str()));
                    Ok(TodayPastDay { day, rows, completed_tickets })
                })
                .collect()
        })
    }

    /// The next five days, the further dates with work, and Later.
    pub fn today_upcoming(
        &self,
        after: NaiveDate,
        now: DateTime<impl TimeZone>,
    ) -> Result<Vec<TodayUpcomingDay>, Error> {
        self.read(|_| {
            let mut days: std::collections::BTreeMap<NaiveDate, Vec<TodayRow>> = (1..=5)
                .filter_map(|offset| after.checked_add_days(chrono::Days::new(offset)))
                .map(|day| (day, Vec::new()))
                .collect();
            let mut statement = self.connection.prepare_cached(
                "SELECT payload FROM today_todos WHERE json_extract(payload, '$.deleted_at') IS NULL
                 AND (json_extract(payload, '$.bucket.date') > ?1 OR
                 json_extract(payload, '$.bucket.date') IS NULL)
                 ORDER BY json_extract(payload, '$.rank'), id",
            )?;
            let todos: Vec<TodayTodo> = decode_rows(&mut statement, [after.to_string()])?;
            let mut later = Vec::new();
            for todo in todos {
                match todo.bucket {
                    TodayBucket::Date(day) => {
                        let tick = load_tick(&self.connection, &todo.id, day)?;
                        days.entry(day)
                            .or_default()
                            .push(self.today_row(todo, tick)?);
                    }
                    TodayBucket::Later => later.push(self.today_row(todo, None)?),
                }
            }
            for (date, reminder) in self.today_reminder_rows(now)? {
                if date > after {
                    join_reminder(days.entry(date).or_default(), reminder);
                }
            }
            let automations = self.automations()?;
            let mut upcoming = days
                .into_iter()
                .map(|(day, mut rows)| {
                    rows.sort_by_key(|row| (row.reminder.is_none(), row.todo.rank));
                    use crate::automations::{Schedule, Trigger};
                    use chrono::Datelike;
                    let mut runs: Vec<_> = automations
                        .iter()
                        .filter(|automation| automation.enabled)
                        .filter_map(|automation| {
                            let Some(Trigger::Schedule {
                                schedule: Schedule::Weekly { time, weekdays },
                            }) = &automation.definition.trigger
                            else {
                                return None;
                            };
                            let time = crate::automation_schedule::time_of_day(time)?;
                            // A schedule before 04:00 belongs to the preceding Today.
                            let scheduled_date = if time < today_boundary() {
                                day.succ_opt()?
                            } else {
                                day
                            };
                            weekdays
                                .contains(&crate::automation_schedule::weekday(
                                    scheduled_date.weekday(),
                                ))
                                .then(|| TodayScheduledRun {
                                    id: automation.id.clone(),
                                    name: automation.definition.name.clone(),
                                    time,
                                })
                        })
                        .collect();
                    runs.sort_by(|a, b| (a.time, &a.name, &a.id).cmp(&(b.time, &b.name, &b.id)));
                    TodayUpcomingDay {
                        bucket: TodayBucket::Date(day),
                        rows,
                        runs,
                    }
                })
                .collect::<Vec<_>>();
            upcoming.push(TodayUpcomingDay {
                bucket: TodayBucket::Later,
                rows: later,
                runs: Vec::new(),
            });
            Ok(upcoming)
        })
    }
}

fn today_boundary() -> chrono::NaiveTime {
    chrono::NaiveTime::MIN + chrono::TimeDelta::hours(4)
}

fn decode_rows<T: DeserializeOwned>(
    statement: &mut rusqlite::Statement<'_>,
    params: impl rusqlite::Params,
) -> Result<Vec<T>, Error> {
    statement
        .query_map(params, |row| row.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}

fn read_todos(
    connection: &Connection,
    bucket: TodayBucket,
    carry: bool,
) -> Result<Vec<TodayTodo>, Error> {
    let (day, sql) = match bucket {
        TodayBucket::Date(day) if carry => (
            Some(day),
            "
            SELECT t.payload FROM today_todos t
            WHERE json_extract(t.payload, '$.deleted_at') IS NULL
              AND json_extract(t.payload, '$.bucket.date') <= ?1
              AND NOT EXISTS (
                SELECT 1 FROM today_ticks k WHERE k.todo_id = t.id AND k.day < ?1
                AND k.day >= json_extract(t.payload, '$.bucket.date')
                AND json_extract(k.payload, '$.done') = 1
              )",
        ),
        TodayBucket::Date(day) => (
            Some(day),
            "
            SELECT payload FROM today_todos WHERE json_extract(payload, '$.deleted_at') IS NULL
            AND json_extract(payload, '$.bucket.date') = ?1",
        ),
        TodayBucket::Later => (
            None,
            "
            SELECT payload FROM today_todos WHERE json_extract(payload, '$.deleted_at') IS NULL
            AND json_extract(payload, '$.bucket.date') IS ?1",
        ),
    };
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows: Vec<TodayTodo> = decode_rows(&mut statement, [day.map(|day| day.to_string())])?;
    rows.sort_by(|a, b| (a.rank, &a.id).cmp(&(b.rank, &b.id)));
    Ok(rows)
}

fn load_todo(connection: &Connection, id: &str) -> Result<Option<TodayTodo>, Error> {
    connection
        .query_row(
            "SELECT payload FROM today_todos WHERE id = ?1",
            [id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|row| serde_json::from_str(&row).map_err(Error::from))
        .transpose()
}

fn touch_todo(connection: &Connection, todo: &mut TodayTodo) -> Result<(), Error> {
    todo.updated_at = provenance::now(connection)?;
    todo.revision = Uuid::new_v4().to_string();
    save_todo(connection, todo)
}

fn save_todo(connection: &Connection, todo: &TodayTodo) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO today_todos(id, payload) VALUES (?1, ?2)
         ON CONFLICT(id) DO UPDATE SET payload = excluded.payload",
        params![todo.id, serde_json::to_string(todo)?],
    )?;
    Ok(())
}

fn load_tick(
    connection: &Connection,
    id: &str,
    day: NaiveDate,
) -> Result<Option<TodayTick>, Error> {
    connection
        .query_row(
            "SELECT payload FROM today_ticks WHERE todo_id = ?1 AND day = ?2",
            params![id, day.to_string()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|row| serde_json::from_str(&row).map_err(Error::from))
        .transpose()
}

fn tick_id(todo: &str, day: NaiveDate) -> String {
    const TICK_NAMESPACE: Uuid = Uuid::from_u128(0xf8f1b0df_9434_49c7_b886_bba79032e559);
    Uuid::new_v5(&TICK_NAMESPACE, format!("{todo}:{day}").as_bytes()).to_string()
}

fn save_tick(connection: &Connection, tick: &TodayTick) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO today_ticks(todo_id, day, payload, id) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(todo_id, day) DO UPDATE SET payload = excluded.payload",
        params![
            tick.todo_id,
            tick.day.to_string(),
            serde_json::to_string(tick)?,
            tick_id(&tick.todo_id, tick.day),
        ],
    )?;
    Ok(())
}

const RANK_STEP: i64 = 1024;

fn position(
    connection: &Connection,
    bucket: TodayBucket,
    id: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Result<i64, Error> {
    let mut rows = match (bucket, before.or(after)) {
        (TodayBucket::Date(day), None) => {
            let rows = open_today_todos(connection, day)?;
            let ranked_reminder = connection.query_row(
                "SELECT MAX(o.rank) FROM today_reminder_order o
                 JOIN ticket_reminders r ON r.ticket_id = o.ticket_id AND r.due_at = o.due_at
                 JOIN tickets t ON t.id = r.ticket_id
                 WHERE r.person = ?1 AND t.trashed = 0
                   AND date(r.due_at, 'localtime', '-4 hours') <= ?2",
                params![crate::inbox::LOCAL_PERSON, day.to_string()],
                |row| row.get::<_, Option<i64>>(0),
            )?;
            let tail = rows
                .iter()
                .filter(|todo| todo.id != id)
                .map(|todo| todo.rank)
                .max();
            if let Some(rank) = ranked_reminder.filter(|rank| tail.is_none_or(|tail| *rank > tail))
            {
                return rank
                    .checked_add(RANK_STEP)
                    .ok_or_else(|| invalid("the to-do cannot be moved to the end"));
            }
            rows
        }
        _ => read_todos(connection, bucket, false)?,
    };
    rows.retain(|todo| todo.id != id);
    let index = insertion_index(&rows, before, after)?;
    rank_at(connection, &mut rows, index).map(|(rank, _)| rank)
}

fn open_today_todos(connection: &Connection, day: NaiveDate) -> Result<Vec<TodayTodo>, Error> {
    let mut rows = read_todos(connection, TodayBucket::Date(day), true)?;
    let mut statement = connection.prepare_cached(
        "SELECT todo_id FROM today_ticks WHERE day = ?1 AND json_extract(payload, '$.done') = 1",
    )?;
    let done = statement
        .query_map([day.to_string()], |row| row.get::<_, String>(0))?
        .collect::<Result<std::collections::HashSet<_>, _>>()?;
    rows.retain(|todo| !done.contains(&todo.id));
    Ok(rows)
}

fn insertion_index(
    rows: &[TodayTodo],
    before: Option<&str>,
    after: Option<&str>,
) -> Result<usize, Error> {
    match before.or(after) {
        Some(anchor) => rows
            .iter()
            .position(|todo| todo.id == anchor)
            .map(|index| index + usize::from(after.is_some()))
            .ok_or_else(|| invalid("choose another to-do in this list")),
        None => Ok(rows.len()),
    }
}

fn rank_between(prior: Option<&TodayTodo>, next: Option<&TodayTodo>) -> Option<i64> {
    match (prior.map(|todo| todo.rank), next.map(|todo| todo.rank)) {
        (Some(lower), Some(upper)) if lower < upper.saturating_sub(1) => {
            Some(lower.midpoint(upper))
        }
        (Some(lower), None) => lower.checked_add(RANK_STEP),
        (None, Some(upper)) => upper.checked_sub(RANK_STEP),
        (None, None) => Some(0),
        _ => None,
    }
}

fn rank_at(
    connection: &Connection,
    rows: &mut [TodayTodo],
    index: usize,
) -> Result<(i64, bool), Error> {
    let prior = index.checked_sub(1).and_then(|offset| rows.get(offset));
    if let Some(rank) = rank_between(prior, rows.get(index)) {
        return Ok((rank, false));
    }

    // With no integer gap, renumber while leaving the visible order intact.
    for (offset, other) in rows.iter_mut().enumerate() {
        let slot = offset + usize::from(offset >= index);
        other.rank = slot as i64 * RANK_STEP;
        if other.id.starts_with("reminder:") {
            touch_reminder_rank(connection, other)?;
        } else {
            touch_todo(connection, other)?;
        }
    }
    Ok((index as i64 * RANK_STEP, true))
}
