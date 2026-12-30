use std::collections::BTreeMap;

use chrono::{DateTime, FixedOffset, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;

use super::{TodayTarget, TodayTick, TodayTodo, tick_id};
use crate::Error;
use crate::format::named::Migration;
use crate::sync::{RecordKind, capture};
use crate::sync_files::{SyncKind, SyncRecord, SyncValue, is_guid, text};

pub(super) const MIGRATION: Migration = Migration {
    id: "today.sync",
    requires: &["today-todos", "inbox.review-cycles"],
    apply: |tx| {
        tx.execute_batch(
            "ALTER TABLE today_ticks ADD COLUMN id TEXT;
             CREATE UNIQUE INDEX today_tick_sync_id ON today_ticks(id);
             ALTER TABLE inbox_review_decisions ADD COLUMN deferred_until TEXT;
             CREATE VIEW synced_review_decisions AS
                SELECT id, dismissed, changed_at, deferred_until
                FROM inbox_review_decisions WHERE length(id) = 36;",
        )?;
        let mut statement = tx.prepare("SELECT todo_id, day FROM today_ticks")?;
        let ticks = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (todo, day) in ticks {
            tx.execute(
                "UPDATE today_ticks SET id = ?1 WHERE todo_id = ?2 AND day = ?3",
                params![tick_id(&todo, super::parse_day(&day)?), todo, day],
            )?;
        }
        for (table, source, kind) in [
            ("today_todos", "today_todos", RecordKind::TodayTodo),
            ("today_ticks", "today_ticks", RecordKind::TodayTick),
            (
                "inbox_review_decisions",
                "synced_review_decisions",
                RecordKind::ReviewDecision,
            ),
        ] {
            capture::capture_table(tx, table, kind, "id")?;
            tx.execute(
                &format!(
                    "INSERT INTO sync_dirty(kind, id, mark)
                     SELECT ?1, id, (SELECT marks FROM sync_capture) FROM {source}
                     WHERE true ON CONFLICT(kind, id) DO NOTHING"
                ),
                [kind.as_str()],
            )?;
        }
        Ok(())
    },
    tables: &[],
};

pub(crate) fn owns(kind: SyncKind) -> bool {
    matches!(
        kind,
        SyncKind::TodayTodo | SyncKind::TodayTick | SyncKind::ReviewDecision
    )
}

pub(crate) fn read(c: &Connection, kind: SyncKind, id: &str) -> Result<Option<SyncRecord>, Error> {
    let fields = match kind {
        SyncKind::TodayTodo | SyncKind::TodayTick => {
            let sql = if kind == SyncKind::TodayTodo {
                "SELECT payload FROM today_todos WHERE id = ?1"
            } else {
                "SELECT payload FROM today_ticks WHERE id = ?1"
            };
            c.query_row(sql, [id], |row| row.get::<_, String>(0))
                .optional()?
                .map(|payload| BTreeMap::from([("body".into(), SyncValue::Text(payload))]))
        }
        SyncKind::ReviewDecision => c
            .query_row(
                "SELECT dismissed, changed_at, deferred_until FROM synced_review_decisions WHERE id = ?1",
                [id],
                |row| {
                    let mut fields = BTreeMap::from([
                        ("dismissed".into(), SyncValue::Flag(row.get(0)?)),
                        ("changed_at".into(), SyncValue::Text(row.get(1)?)),
                    ]);
                    if let Some(day) = row.get::<_, Option<String>>(2)? {
                        fields.insert("deferred_until".into(), SyncValue::Text(day));
                    }
                    Ok(fields)
                },
            )
            .optional()?,
        _ => return Err(invalid("expected a Today record")),
    };
    Ok(fields.map(|fields| SyncRecord {
        kind,
        id: id.into(),
        fields,
        parts: Vec::new(),
    }))
}

fn invalid(reason: &str) -> Error {
    Error::SyncFile(reason.into())
}

fn payload<T: DeserializeOwned>(record: &SyncRecord) -> Result<T, Error> {
    text(&record.fields, "body")
        .and_then(|body| serde_json::from_str(body).ok())
        .ok_or_else(|| invalid("the Today record has an invalid JSON body"))
}

fn time(value: &str) -> Result<DateTime<FixedOffset>, Error> {
    DateTime::parse_from_rfc3339(value)
        .map_err(|_| invalid("the Today record has an invalid timestamp"))
}

fn validate_todo(todo: &TodayTodo) -> Result<(), Error> {
    time(&todo.updated_at)?;
    time(&todo.origin.created_at)?;
    if let Some(deleted) = &todo.deleted_at {
        time(deleted)?;
    }
    if let Some(delegation) = &todo.delegation {
        time(&delegation.since)?;
    }
    match &todo.target {
        TodayTarget::Text { words } => {
            super::title(words).map_err(|_| invalid("the to-do has invalid text"))?;
        }
        TodayTarget::Record { id, .. } => {
            if !is_guid(id) || todo.id != todo.target.todo_id()? {
                return Err(invalid("the to-do has an invalid source identity"));
            }
        }
    }
    if let Some(note) = &todo.note {
        super::note_value(note).map_err(|_| invalid("the to-do has an invalid note"))?;
    }
    if !is_guid(&todo.id) || !is_guid(&todo.revision) || !is_guid(&todo.origin.id) {
        return Err(invalid("the to-do has an invalid identity or revision"));
    }
    if todo
        .seen_completion
        .as_deref()
        .is_some_and(|id| !is_guid(id))
    {
        return Err(invalid("the to-do names an invalid completion"));
    }
    Ok(())
}

pub(crate) fn validate(record: &SyncRecord) -> Result<(), Error> {
    match record.kind {
        SyncKind::TodayTodo => {
            let todo: TodayTodo = payload(record)?;
            if todo.id != record.id {
                return Err(invalid("the to-do's identity does not match its file"));
            }
            validate_todo(&todo)?;
        }
        SyncKind::TodayTick => {
            let tick: TodayTick = payload(record)?;
            if record.id != tick_id(&tick.todo_id, tick.day)
                || tick.todo_id != tick.snapshot.id
                || !is_guid(&tick.revision)
            {
                return Err(invalid("the tick has an invalid identity or revision"));
            }
            time(&tick.updated_at)?;
            validate_todo(&tick.snapshot)?;
        }
        SyncKind::ReviewDecision => {
            if text(&record.fields, "deferred_until").is_some_and(|day| {
                dismissed(record)
                    || !day
                        .parse::<NaiveDate>()
                        .is_ok_and(|date| date.to_string() == day)
            }) {
                return Err(invalid("the review decision has an invalid deferral"));
            }
        }
        _ => return Err(invalid("expected a Today record")),
    }
    Ok(())
}

fn dismissed(record: &SyncRecord) -> bool {
    record.fields.get("dismissed") == Some(&SyncValue::Flag(true))
}

pub(crate) fn apply(c: &Connection, record: &SyncRecord) -> Result<(), Error> {
    match record.kind {
        SyncKind::TodayTodo => {
            let todo: TodayTodo = payload(record)?;
            super::save_todo(c, &todo)?;
            if let TodayTarget::Record {
                kind: super::TodayRecordKind::Ticket,
                id,
            } = &todo.target
            {
                super::reconcile_today_ticket(c, id)?;
            }
        }
        SyncKind::TodayTick => {
            let tick: TodayTick = payload(record)?;
            if !tick.automatic
                || !super::load_tick(c, &tick.todo_id, tick.day)?
                    .is_some_and(|current| !current.automatic)
            {
                super::save_tick(c, &tick)?;
            }
        }
        SyncKind::ReviewDecision => {
            c.execute(
                "INSERT INTO inbox_review_decisions(id, dismissed, changed_at, deferred_until)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET dismissed = excluded.dismissed,
                   changed_at = excluded.changed_at, deferred_until = excluded.deferred_until",
                params![
                    record.id,
                    dismissed(record),
                    text(&record.fields, "changed_at"),
                    text(&record.fields, "deferred_until"),
                ],
            )?;
        }
        _ => return Err(invalid("expected a Today record")),
    }
    Ok(())
}

/// Newer edits win as units, with the revision (or decision contents) breaking ties.
/// Concurrent edits preserve a to-do against deletion. A deletion made after seeing
/// the edit still wins when the other side has no edit of its own.
pub(crate) fn merge<'a>(
    base: Option<&SyncRecord>,
    local: &'a SyncRecord,
    remote: &'a SyncRecord,
) -> Result<&'a SyncRecord, Error> {
    if local.kind == SyncKind::TodayTick {
        let ours: TodayTick = payload(local)?;
        let theirs: TodayTick = payload(remote)?;
        if ours.automatic != theirs.automatic {
            return Ok(if ours.automatic { remote } else { local });
        }
    }
    if local == remote || base == Some(local) {
        return Ok(remote);
    }
    if base == Some(remote) {
        return Ok(local);
    }
    let remote_wins = match local.kind {
        SyncKind::TodayTodo => {
            let ours: TodayTodo = payload(local)?;
            let theirs: TodayTodo = payload(remote)?;
            let ours = (
                ours.deleted_at.is_none(),
                time(&ours.updated_at)?,
                ours.revision,
            );
            let theirs = (
                theirs.deleted_at.is_none(),
                time(&theirs.updated_at)?,
                theirs.revision,
            );
            theirs >= ours
        }
        SyncKind::TodayTick => {
            let ours: TodayTick = payload(local)?;
            let theirs: TodayTick = payload(remote)?;
            (
                !theirs.automatic,
                time(&theirs.updated_at)?,
                theirs.revision,
            ) >= (!ours.automatic, time(&ours.updated_at)?, ours.revision)
        }
        SyncKind::ReviewDecision => {
            let key = |record: &'a SyncRecord| {
                Ok::<_, Error>((
                    time(text(&record.fields, "changed_at").unwrap_or_default())?,
                    dismissed(record),
                    text(&record.fields, "deferred_until"),
                ))
            };
            key(remote)? >= key(local)?
        }
        _ => return Err(invalid("expected a Today record")),
    };
    Ok(if remote_wins { remote } else { local })
}
