use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported(
    "activities",
    "number, id, ticket_id, brief, reported_at, updated_at, editing_agent, supporting_document_id",
    Moves,
)
.legacy_export_order(30)]);

use crate::{
    Error, RecordOrigin, TicketWorkAction,
    provenance::{self, Kind},
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub id: String,
    pub ticket_id: String,
    pub brief: String,
    pub reported_at: String,
    pub updated_at: String,
    pub editing_agent: Option<String>,
    #[serde(default)]
    pub supporting_document_id: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<RecordOrigin>,
}
/// Who a record belongs to: one ticket or one Plan. The rules for updates, evidence and
/// Details Documents are written once and read the owner's tables from here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordOwner {
    Ticket,
    Plan,
}

impl RecordOwner {
    /// The column of `documents` that points at the update a Details Document came from.
    fn origin_column(self) -> &'static str {
        match self {
            Self::Ticket => "originating_activity_id",
            Self::Plan => "originating_plan_update_id",
        }
    }
}

/// Creates the Details Document of an update and returns its id. A Plan's Document has no
/// origin record: Plan records carry only `editing_agent`.
pub(crate) fn create_details_document(
    tx: &Connection,
    owner: RecordOwner,
    update_id: &str,
    body: &str,
    agent: Option<&str>,
) -> Result<String, Error> {
    let id = Uuid::new_v4().to_string();
    tx.prepare_cached("INSERT INTO entities (id, kind) VALUES (?1, 'document')")?
        .execute([&id])?;
    let created_at: String = tx
        .prepare_cached(&format!(
            "INSERT INTO documents (id, body, {}) VALUES (?1, ?2, ?3) RETURNING created_at",
            owner.origin_column()
        ))?
        .query_row(params![id, body, update_id], |row| row.get(0))?;
    if owner == RecordOwner::Ticket {
        let origin = RecordOrigin::capture(tx, created_at, agent, Some("Activity"))?;
        provenance::save(tx, Kind::Document, &id, None, &origin, None)?;
    }
    crate::document_links::index_body(tx, &id, body)?;
    Ok(id)
}

/// An existing Document an update may link: it must exist and not be in Trash.
pub(crate) fn linkable_document(tx: &Connection, id: &str) -> Result<(), Error> {
    let trashed: Option<bool> = tx
        .prepare_cached("SELECT trashed FROM documents WHERE id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?;
    match trashed {
        None => Err(Error::DocumentNotFound(id.to_owned())),
        Some(true) => Err(Error::DocumentTrashed(id.to_owned())),
        Some(false) => Ok(()),
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ActivityPatch {
    pub brief: Option<String>,
    pub editing_agent: Option<String>,
}
pub(crate) fn migrate(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch("CREATE TABLE notes (number INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, ticket_id TEXT NOT NULL REFERENCES tickets(id), content TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')), updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')), editing_agent TEXT);")?;
    Ok(())
}
fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Activity> {
    Ok(Activity {
        id: row.get(0)?,
        ticket_id: row.get(1)?,
        brief: row.get(2)?,
        reported_at: row.get(3)?,
        updated_at: row.get(4)?,
        editing_agent: row.get(5)?,
        supporting_document_id: row.get(6)?,
        origin: provenance::projected(row, 7)?,
    })
}
pub(crate) fn get(conn: &Connection, ticket: &str, id: &str) -> Result<Activity, Error> {
    let origin = provenance::projection(Kind::Activity, "a.id", "a.ticket_id");
    conn.prepare_cached(&format!("SELECT id, ticket_id, brief, reported_at, updated_at, editing_agent, supporting_document_id, {origin} FROM activities a WHERE ticket_id = ?1 AND id = ?2"))?
        .query_row(params![ticket, id], row)
        .optional()?
        .ok_or_else(|| Error::ActivityNotFound(id.to_owned()))
}
/// True when a brief has no visible text: only whitespace, zero-width characters,
/// or Markdown whitespace entities such as `&#x20;` and `&nbsp;`.
pub(crate) fn is_blank_brief(brief: &str) -> bool {
    let mut rest = brief;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix('&')
            && let Some(end) = tail.find(';').filter(|end| *end <= 10)
        {
            let name = &tail[..end];
            let decoded = match name {
                "nbsp" | "ensp" | "emsp" | "thinsp" | "ZeroWidthSpace" | "NewLine" | "Tab" => {
                    Some(' ')
                }
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .map(|hex| u32::from_str_radix(hex, 16))
                    .or_else(|| name.strip_prefix('#').map(|dec| dec.parse::<u32>()))
                    .and_then(Result::ok)
                    .and_then(char::from_u32),
            };
            if decoded.is_some_and(is_invisible) {
                rest = &tail[end + 1..];
                continue;
            }
            return false;
        }
        let mut chars = rest.chars();
        let ch = chars.next().unwrap_or(' ');
        if !is_invisible(ch) {
            return false;
        }
        rest = chars.as_str();
    }
    true
}
fn is_invisible(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}'
        )
}
pub(crate) fn add(
    conn: &Connection,
    ticket: &str,
    brief: &str,
    agent: Option<&str>,
) -> Result<Activity, Error> {
    add_with_work_action(conn, ticket, brief, agent, None, None)
}

pub(crate) fn add_with_work_action(
    conn: &Connection,
    ticket: &str,
    brief: &str,
    agent: Option<&str>,
    work_action: Option<TicketWorkAction>,
    // The saved Agent an entry that ticketd writes itself speaks of.
    of_agent: Option<&str>,
) -> Result<Activity, Error> {
    if is_blank_brief(brief) {
        return Err(Error::EmptyActivityBrief);
    }
    let agent = crate::history::clean_agent(agent);
    let id = Uuid::new_v4().to_string();
    let (reported_at, updated_at): (String, String) = conn
        .prepare_cached(
            "INSERT INTO activities (id, ticket_id, brief, editing_agent)
             VALUES (?1, ?2, ?3, ?4) RETURNING reported_at, updated_at",
        )?
        .query_row(params![id, ticket, brief, agent], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    let mut origin = RecordOrigin::capture(conn, reported_at.clone(), agent, None)?;
    origin.work_action = work_action;
    if origin.agent_id.is_none() {
        origin.agent_id = of_agent.map(str::to_owned);
    }
    provenance::save(conn, Kind::Activity, &id, Some(ticket), &origin, None)?;
    crate::document_links::index_new_activity(conn, &id, ticket, brief)?;
    Ok(Activity {
        id,
        ticket_id: ticket.to_owned(),
        brief: brief.to_owned(),
        reported_at,
        updated_at,
        editing_agent: agent.map(str::to_owned),
        supporting_document_id: None,
        origin: Some(origin),
    })
}
pub(crate) fn edit(
    conn: &Connection,
    ticket: &str,
    id: &str,
    patch: ActivityPatch,
) -> Result<(Activity, bool), Error> {
    if patch
        .brief
        .as_ref()
        .is_some_and(|brief| is_blank_brief(brief))
    {
        return Err(Error::EmptyActivityBrief);
    }
    let editing_agent = crate::history::clean_agent(patch.editing_agent.as_deref());
    // Saving what is already stored changes nothing, so it must not move `updated_at` either.
    let current = get(conn, ticket, id)?;
    let brief_changed = patch
        .brief
        .as_ref()
        .is_some_and(|brief| *brief != current.brief);
    if !brief_changed
        && editing_agent.is_none_or(|agent| current.editing_agent.as_deref() == Some(agent))
    {
        return Ok((current, false));
    }
    let changed = conn
        .prepare_cached("UPDATE activities SET brief = COALESCE(?1, brief), editing_agent = COALESCE(?2, editing_agent), updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE ticket_id = ?3 AND id = ?4")?
        .execute(params![patch.brief, editing_agent, ticket, id])?;
    if changed == 0 {
        return Err(Error::ActivityNotFound(id.to_owned()));
    }
    let activity = get(conn, ticket, id)?;
    crate::document_links::index_activity(conn, id, &activity.brief)?;
    Ok((activity, brief_changed))
}
pub(crate) fn delete(conn: &Connection, ticket: &str, id: &str) -> Result<(), Error> {
    if conn
        .prepare_cached("DELETE FROM activities WHERE ticket_id = ?1 AND id = ?2")?
        .execute(params![ticket, id])?
        == 0
    {
        return Err(Error::ActivityNotFound(id.to_owned()));
    }
    Ok(())
}
pub(crate) fn read(
    conn: &Connection,
    ticket: &str,
    limit: u32,
    offset: u32,
) -> Result<Vec<Activity>, Error> {
    let origin = provenance::projection(Kind::Activity, "a.id", "a.ticket_id");
    let mut statement = conn.prepare_cached(&format!("SELECT id, ticket_id, brief, reported_at, updated_at, editing_agent, supporting_document_id, {origin} FROM activities a WHERE ticket_id = ?1 ORDER BY number LIMIT ?2 OFFSET ?3"))?;
    Ok(statement
        .query_map(params![ticket, limit.clamp(1, 100), offset], row)?
        .collect::<Result<Vec<_>, _>>()?)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Bounded latest authored progress. Fetch the Activity by ID for the full brief.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestUpdate {
    pub activity_id: String,
    pub supporting_document_id: Option<String>,
    pub brief: UpdateBrief,
    pub reported_at: String,
    pub updated_at: String,
    pub editing_agent: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<RecordOrigin>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateBrief {
    pub text: String,
    pub truncated: bool,
}

impl UpdateBrief {
    /// The start of `brief` a list or rail shows: its first 1024 characters.
    pub(crate) fn of(brief: &str) -> Self {
        let mut chars = brief.chars();
        let text = chars.by_ref().take(1024).collect();
        Self {
            text,
            truncated: chars.next().is_some(),
        }
    }
}

// Shared by single-ticket and batched list reads. A work start describes
// the new attempt and must not replace the Ticket's last reported progress.
pub(crate) const PROGRESS_ELIGIBILITY: &str = "AND NOT EXISTS (SELECT 1 FROM record_origins o WHERE o.kind = 'activity' AND o.record_id = a.id AND o.ticket_id = a.ticket_id AND o.work_action = 'start')";

pub(crate) fn latest(conn: &Connection, ticket: &str) -> Result<Option<LatestUpdate>, Error> {
    let origin = provenance::projection(Kind::Activity, "a.id", "a.ticket_id");
    Ok(conn.prepare_cached(&format!("SELECT id, brief, reported_at, updated_at, editing_agent, supporting_document_id, {origin} FROM activities a WHERE ticket_id = ?1 {PROGRESS_ELIGIBILITY} ORDER BY number DESC LIMIT 1"))?.query_row([ticket], |row| {
        Ok(LatestUpdate { activity_id: row.get(0)?, supporting_document_id: row.get(5)?, brief: UpdateBrief::of(&row.get::<_, String>(1)?), reported_at: row.get(2)?, updated_at: row.get(3)?, editing_agent: row.get(4)?, origin: provenance::projected(row, 6)? })
    }).optional()?)
}

pub(crate) fn latest_review_report(
    conn: &Connection,
    ticket: &str,
) -> Result<Option<LatestUpdate>, Error> {
    let report = eligible_review_report(
        conn,
        "a.reported_at > COALESCE((
             SELECT MAX(ts) FROM (
                 SELECT (
                     SELECT h.timestamp FROM ticket_history h
                     WHERE h.ticket_id = ?1 AND h.kind = 'status' AND h.from_value <> h.to_value
                       AND h.from_value IN ('In review', 'Done', 'Canceled', 'Duplicate')
                       AND (h.sync_snapshot = 0 OR NOT EXISTS (
                           SELECT 1 FROM record_origins o WHERE o.id = h.origin_id AND o.kind = 'status'
                            AND o.ticket_id = h.ticket_id AND o.to_status = h.to_value
                       ))
                     ORDER BY h.timestamp DESC, h.number DESC LIMIT 1
                 ) AS ts
                 UNION ALL
                 SELECT (
                     SELECT o.created_at FROM record_origins o
                     WHERE o.ticket_id = ?1 AND o.kind = 'status' AND o.from_status <> o.to_status
                       AND o.from_status IN ('In review', 'Done', 'Canceled', 'Duplicate')
                       AND NOT EXISTS (
                           SELECT 1 FROM ticket_history h
                           WHERE h.origin_id = o.id AND h.origin_id IS NOT NULL AND h.sync_snapshot = 0
                       )
                     ORDER BY o.created_at DESC, o.rowid ASC LIMIT 1
                 ) AS ts
             )
         ), '')",
        [ticket],
    )?;
    match report {
        Some(report) => Ok(Some(report)),
        None => latest(conn, ticket),
    }
}

/// The Inbox may show a report only inside the proven current review cycle.
pub(crate) fn inbox_review_report(
    conn: &Connection,
    ticket: &str,
    review_number: i64,
) -> Result<Option<LatestUpdate>, Error> {
    let Some((boundary, undone_intervals)) = review_event_window(conn, ticket, review_number)?
    else {
        return Ok(None);
    };
    eligible_review_report(
        conn,
        "(?4 IS NULL OR COALESCE(a.editing_agent, (SELECT o.actor FROM record_origins o
             WHERE o.kind = 'activity' AND o.record_id = a.id AND o.ticket_id = a.ticket_id)) = ?4)
         AND ((?2 = 0 AND ?3 = '[]') OR a.id IN (
             SELECT json_extract(e.current, '$.id') FROM workspace_events e
             WHERE e.ticket_id = ?1 AND e.type = 'activity.created'
               AND e.id > ?2 AND e.actor != 'workspace_sync'
               AND NOT EXISTS (SELECT 1 FROM json_each(?3) undone
                   WHERE e.id BETWEEN json_extract(undone.value, '$[0]') AND json_extract(undone.value, '$[1]'))
         ))",
        params![
            ticket,
            boundary,
            serde_json::to_string(&undone_intervals)?,
            crate::inbox::report_author(conn, ticket)?
        ],
    )
}

type ReviewEventWindow = (i64, Vec<(i64, i64)>);

fn review_event_window(
    conn: &Connection,
    ticket: &str,
    review_number: i64,
) -> Result<Option<ReviewEventWindow>, Error> {
    let mut history = conn.prepare_cached(
        "SELECT number, from_value, to_value FROM ticket_history
         WHERE ticket_id = ?1 AND kind = 'status' ORDER BY number",
    )?;
    let status_row = |row: &rusqlite::Row<'_>| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    };
    let mut history = history
        .query_map([ticket], status_row)?
        .collect::<Result<Vec<_>, _>>()?;
    if history.last().is_none_or(|row| row.0 != review_number) {
        return Ok(None);
    }
    // A move within a kind neither ends a review cycle nor starts one. Only the
    // guard above counts it.
    let numbers: Vec<i64> = history.iter().map(|row| row.0).collect();
    history.retain(|row| row.1 != row.2);
    let Some(review_number) = history.last().map(|row| row.0) else {
        return Ok(None);
    };
    // A decision is guarded by the newest number at the time, a move included.
    let before = |number: i64| {
        numbers
            .iter()
            .rfind(|earlier| **earlier < number)
            .copied()
            .unwrap_or(0)
    };

    let mut cycle = history.as_slice();
    let mut undos = Vec::new();
    while let [earlier @ .., original, decision, restored] = cycle
        && original.2 == "In review"
        && decision.1 == "In review"
        && decision.2 == restored.1
        && restored.2 == "In review"
        && matches!(decision.2.as_str(), "Done" | "In progress")
        && confirmed_review_undo(conn, ticket, before(decision.0), decision.0, restored.0)?
    {
        undos.push((decision.0, restored.0));
        cycle = &cycle[..earlier.len() + 1];
    }
    let reset = cycle.iter().rfind(|row| {
        matches!(
            row.1.as_str(),
            "In review" | "Done" | "Canceled" | "Duplicate"
        )
    });
    if reset.is_none() {
        // A synced origin can supply history that has no local raw row.
        let imported_reset: bool = conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM record_origins o
                    WHERE o.ticket_id = ?1 AND o.kind = 'status'
                      AND o.from_status IN ('In review', 'Done', 'Canceled', 'Duplicate')
                      AND NOT EXISTS (
                          SELECT 1 FROM ticket_history h
                          WHERE h.origin_id = o.id AND h.origin_id IS NOT NULL AND h.sync_snapshot = 0
                      ))",
            )?
            .query_row([ticket], |row| row.get(0))?;
        if imported_reset {
            return Ok(None);
        }
        if undos.is_empty() {
            return Ok(Some((0, Vec::new())));
        }
    }
    let mut events = conn.prepare_cached(
        "SELECT id, json_extract(previous, '$.status'), json_extract(current, '$.status')
         FROM workspace_events WHERE ticket_id = ?1 AND type = 'ticket.status_changed'
           AND json_extract(previous, '$.status') IS NOT json_extract(current, '$.status')
         ORDER BY id",
    )?;
    let events = events
        .query_map([ticket], status_row)?
        .collect::<Result<Vec<_>, _>>()?;
    // The event log and raw history each order transitions without wall clocks.
    // Each boundary event must match the same history row in both directions,
    // even when the event log has missing or expired rows.
    let mut forward = history.iter();
    let mut earliest_matches = Vec::with_capacity(events.len());
    for event in &events {
        let Some(row) = forward.find(|row| row.1 == event.1 && row.2 == event.2) else {
            return Ok(None);
        };
        earliest_matches.push(row.0);
    }
    if earliest_matches.last() != Some(&review_number) {
        return Ok(None);
    }
    let mut backward = history.iter().rev();
    let mut boundaries = std::collections::HashMap::new();
    for (earliest, event) in earliest_matches.into_iter().zip(events.iter()).rev() {
        let Some(row) = backward.find(|row| row.1 == event.1 && row.2 == event.2) else {
            return Ok(None);
        };
        if row.0 == earliest {
            boundaries.insert(row.0, event.0);
        }
    }
    let start = match reset {
        Some(reset) => boundaries.get(&reset.0).copied(),
        None => Some(0),
    };
    let undone_intervals = undos
        .into_iter()
        .map(|(decision, restored)| {
            Some((*boundaries.get(&decision)?, *boundaries.get(&restored)?))
        })
        .collect::<Option<Vec<_>>>();
    Ok(start.zip(undone_intervals))
}

fn confirmed_review_undo(
    conn: &Connection,
    ticket: &str,
    original: i64,
    decision: i64,
    restored: i64,
) -> Result<bool, Error> {
    // The guarded inverse of Move to Done and the dedicated Undo Send back both
    // save receipts. A bare transition back into review starts another cycle.
    // Pre-filter on the small `request` column via `instr` before touching the large
    // `outcome` JSON payload.
    Ok(conn.prepare_cached(
        "SELECT EXISTS (
            SELECT 1 FROM request_outcomes undo
            WHERE (
                (instr(undo.request, 'undo_send_back') > 0
                    AND json_extract(undo.request, '$.operation') = 'undo_send_back'
                    AND json_extract(undo.outcome, '$.value.id') = ?1
                    AND json_extract(undo.outcome, '$.value.status_history_number') = ?4
                    AND EXISTS (
                        SELECT 1 FROM request_outcomes sent
                        WHERE sent.id = json_extract(undo.request, '$.send_request_id')
                          AND json_extract(sent.request, '$.expected_status_history_number') = ?2
                          AND json_extract(sent.outcome, '$.value.status_history_number') = ?3
                          AND json_extract(sent.outcome, '$.value.ticket.id') = ?1
                    ))
                OR (instr(undo.request, 'change_ticket') > 0
                    AND instr(undo.request, 'In review') > 0
                    AND instr(undo.request, 'Done') > 0
                    AND json_extract(undo.request, '$.operation') = 'change_ticket'
                    AND json_extract(undo.request, '$.patch.status') = 'In review'
                    AND json_extract(undo.request, '$.patch.expected_status') = 'Done'
                    AND json_extract(undo.request, '$.patch.expected_status_history_number') = ?3
                    AND json_extract(undo.outcome, '$.value.id') = ?1
                    AND json_extract(undo.outcome, '$.value.status_history_number') = ?4
                    AND EXISTS (
                        SELECT 1 FROM request_outcomes done
                        WHERE instr(done.request, 'change_ticket') > 0
                          AND instr(done.request, 'Done') > 0
                          AND instr(done.request, 'In review') > 0
                          AND json_extract(done.request, '$.operation') = 'change_ticket'
                          AND json_extract(done.request, '$.patch.status') = 'Done'
                          AND json_extract(done.request, '$.patch.expected_status') = 'In review'
                          AND json_extract(done.request, '$.patch.expected_status_history_number') = ?2
                          AND json_extract(done.outcome, '$.value.id') = ?1
                          AND json_extract(done.outcome, '$.value.status_history_number') = ?3
                    ))
            )
        )",
    )?.query_row(params![ticket, original, decision, restored], |row| row.get(0))?)
}

fn eligible_review_report(
    conn: &Connection,
    within_cycle: &str,
    parameters: impl rusqlite::Params,
) -> Result<Option<LatestUpdate>, Error> {
    // A work start or partial progress should not hide a finished or ordinary report.
    let origin = provenance::projection(Kind::Activity, "a.id", "a.ticket_id");
    Ok(conn
        .prepare_cached(&format!(
            "SELECT a.id, a.brief, a.reported_at, a.updated_at, a.editing_agent, a.supporting_document_id, {origin}
             FROM activities a
             WHERE a.ticket_id = ?1 AND {within_cycle}
               AND NOT EXISTS (
                   SELECT 1 FROM record_origins o
                   WHERE o.kind = 'activity' AND o.record_id = a.id AND o.ticket_id = a.ticket_id
                     AND o.work_action IN ('start', 'progress')
               )
             ORDER BY a.reported_at DESC, a.id DESC LIMIT 1"
        ))?
        .query_row(parameters, |row| {
            Ok(LatestUpdate {
                activity_id: row.get(0)?,
                brief: UpdateBrief::of(&row.get::<_, String>(1)?),
                reported_at: row.get(2)?,
                updated_at: row.get(3)?,
                editing_agent: row.get(4)?,
                supporting_document_id: row.get(5)?,
                origin: provenance::projected(row, 6)?,
            })
        })
        .optional()?)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A note's reporting time and attribution for list and rail summaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedUpdate {
    pub activity_id: String,
    pub reported_at: String,
    pub editing_agent: Option<String>,
}

pub(crate) fn migrate_updates(tx: &Transaction<'_>) -> Result<(), Error> {
    for (table, column, kind) in [
        ("tickets", "updated_at", "TEXT"),
        ("source_sync", "discovery_matches", "INTEGER"),
    ] {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |row| row.get(0),
        )?;
        if !exists {
            tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    tx.execute_batch("
        UPDATE tickets SET updated_at = (SELECT MAX(time) FROM (
            SELECT timestamp AS time FROM ticket_history WHERE ticket_id = tickets.id
            UNION ALL SELECT updated_at FROM notes WHERE ticket_id = tickets.id
            UNION ALL SELECT external_updated_at FROM source_sync WHERE ticket_id = tickets.id)) WHERE updated_at IS NULL;
        CREATE TRIGGER IF NOT EXISTS ticket_created_time AFTER INSERT ON tickets BEGIN
            UPDATE tickets SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = NEW.id;
        END;
        CREATE TRIGGER IF NOT EXISTS ticket_changed_time AFTER UPDATE OF title, body, status, project_id, plan_id, trashed ON tickets
        WHEN OLD.title IS NOT NEW.title OR OLD.body IS NOT NEW.body OR OLD.status IS NOT NEW.status OR OLD.project_id IS NOT NEW.project_id OR OLD.plan_id IS NOT NEW.plan_id OR OLD.trashed IS NOT NEW.trashed BEGIN
            UPDATE tickets SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = NEW.id;
        END;
        CREATE TRIGGER IF NOT EXISTS ticket_history_time AFTER INSERT ON ticket_history WHEN NEW.kind NOT IN ('source_unavailable', 'publication_unresolved') BEGIN
            UPDATE tickets SET updated_at = CASE WHEN updated_at IS NULL OR updated_at < NEW.timestamp THEN NEW.timestamp ELSE updated_at END WHERE id = NEW.ticket_id;
        END;
        CREATE TRIGGER IF NOT EXISTS note_created_time AFTER INSERT ON notes BEGIN
            UPDATE tickets SET updated_at = NEW.created_at WHERE id = NEW.ticket_id;
        END;
        CREATE TRIGGER IF NOT EXISTS note_changed_time AFTER UPDATE ON notes BEGIN
            UPDATE tickets SET updated_at = NEW.updated_at WHERE id = NEW.ticket_id;
        END;
        CREATE TRIGGER IF NOT EXISTS note_deleted_time AFTER DELETE ON notes BEGIN
            UPDATE tickets SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = OLD.ticket_id;
        END;
        INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, timestamp, editing_agent)
        SELECT a.ticket_id, 'publication_unresolved', a.id, a.destination, a.updated_at, NULL FROM publication_attempts a
        WHERE a.status = 'unresolved' AND NOT EXISTS (SELECT 1 FROM ticket_history h WHERE h.ticket_id = a.ticket_id AND h.kind = 'publication_unresolved' AND h.from_value = a.id);
        INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, timestamp, editing_agent)
        SELECT i.ticket_id, 'source_import', '', i.display, i.linked_at, i.provider FROM external_identities i
        WHERE i.origin = 'imported' AND NOT EXISTS (SELECT 1 FROM ticket_history h WHERE h.ticket_id = i.ticket_id AND h.kind = 'source_import');
        INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, timestamp, editing_agent)
        SELECT s.ticket_id, 'source_unavailable', '', s.last_error_code, s.failing_since, i.provider FROM source_sync s JOIN external_identities i ON i.ticket_id = s.ticket_id
        WHERE s.failing_since IS NOT NULL AND s.last_error_code IN ('not_found', 'unauthenticated', 'forbidden', 'unavailable', 'protocol') AND NOT EXISTS (SELECT 1 FROM ticket_history h WHERE h.ticket_id = s.ticket_id AND h.kind = 'source_unavailable' AND h.timestamp = s.failing_since);")?;
    Ok(())
}

pub(crate) fn newest(
    conn: &Connection,
    ticket: &str,
    limit: u32,
    offset: u32,
) -> Result<Vec<ActivityFeedEntry>, Error> {
    let origin = provenance::projection(Kind::Activity, "a.id", "a.ticket_id");
    let mut statement = conn.prepare_cached(&format!("SELECT id, ticket_id, brief, reported_at, updated_at, editing_agent, supporting_document_id, {origin} FROM activities a WHERE ticket_id = ?1 ORDER BY reported_at DESC, number DESC LIMIT ?2 OFFSET ?3"))?;
    Ok(statement
        .query_map(params![ticket, limit.clamp(1, 100), offset], row)?
        .map(|activity| activity.map(|activity| ActivityFeedEntry::Authored { activity }))
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn count(conn: &Connection, ticket: &str) -> Result<u32, Error> {
    Ok(conn
        .prepare_cached("SELECT COUNT(*) FROM activities WHERE ticket_id = ?1")?
        .query_row([ticket], |row| row.get(0))?)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One item in a ticket's chronological activity feed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActivityFeedEntry {
    Authored { activity: Activity },
    Automatic { id: i64, event: crate::HistoryEntry },
}

pub(crate) fn feed(
    conn: &Connection,
    ticket: &str,
    limit: u32,
    offset: u32,
) -> Result<Vec<ActivityFeedEntry>, Error> {
    let activity_origin = provenance::projection(Kind::Activity, "a.id", "a.ticket_id");
    let status_origin = provenance::projection(Kind::Status, "page.origin_id", "?1");
    let field = crate::fields::history_sql("page");
    let type_names = crate::history::type_names_sql("page");
    let mut statement = conn.prepare_cached(&format!(
        "WITH page AS MATERIALIZED (
            SELECT * FROM (
                SELECT 1 AS is_activity, a.number AS seq, NULL AS kind, a.reported_at,
                       NULL AS editing_agent, NULL AS from_value, NULL AS to_value,
                       NULL AS origin_id, NULL AS from_status_id, NULL AS to_status_id
                  FROM activities a
                 WHERE a.ticket_id = ?1
                 ORDER BY a.reported_at DESC, a.number DESC
                 LIMIT (?2 + ?3)
            )
            UNION ALL
            SELECT * FROM (
                SELECT 0 AS is_activity, h.number AS seq, h.kind, h.timestamp AS reported_at,
                       h.editing_agent, h.from_value, h.to_value,
                       CASE WHEN h.sync_snapshot = 0 THEN h.origin_id END AS origin_id,
                       h.from_status_id, h.to_status_id
                  FROM ticket_history h
                 WHERE h.ticket_id = ?1
                   AND (h.sync_snapshot = 0 OR NOT EXISTS (
                       SELECT 1 FROM record_origins o WHERE o.id = h.origin_id AND o.kind = 'status'
                        AND o.ticket_id = h.ticket_id AND o.to_status = h.to_value
                   ))
                 ORDER BY h.timestamp DESC, h.number DESC
                 LIMIT (?2 + ?3)
            )
            UNION ALL
            SELECT * FROM (
                SELECT 0 AS is_activity, -o.rowid AS seq, 'status' AS kind, o.created_at AS reported_at,
                       NULL AS editing_agent, o.from_status AS from_value, o.to_status AS to_value,
                       o.id AS origin_id, o.from_status_id, o.to_status_id
                  FROM record_origins o
                 WHERE o.ticket_id = ?1 AND o.kind = 'status'
                   AND NOT EXISTS (
                       SELECT 1 FROM ticket_history h
                        WHERE h.origin_id = o.id AND h.origin_id IS NOT NULL AND h.sync_snapshot = 0
                   )
                 ORDER BY o.created_at DESC, o.rowid ASC
                 LIMIT (?2 + ?3)
            )
            ORDER BY reported_at DESC, is_activity DESC, seq DESC
            LIMIT ?2 OFFSET ?3
        )
        SELECT page.is_activity,
               page.seq,
               CASE WHEN page.is_activity = 1 THEN a.id ELSE page.kind END,
               a.brief,
               page.reported_at,
               a.updated_at,
               CASE WHEN page.is_activity = 1 THEN a.editing_agent ELSE page.editing_agent END,
               page.from_value,
               page.to_value,
               a.supporting_document_id,
               CASE WHEN page.is_activity = 1 THEN {activity_origin}
                    WHEN page.origin_id IS NOT NULL THEN {status_origin} END,
               CASE WHEN page.is_activity = 0 AND page.from_status_id IS NOT NULL THEN
                   (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = page.from_status_id)
               END,
               CASE WHEN page.is_activity = 0 AND page.to_status_id IS NOT NULL THEN
                   (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = page.to_status_id)
               END,
               CASE WHEN page.is_activity = 0 AND page.kind = 'assigned_agent' THEN
                   (SELECT name FROM automation_agents ag WHERE ag.id = page.from_value)
               END,
               CASE WHEN page.is_activity = 0 AND page.kind = 'assigned_agent' THEN
                   (SELECT name FROM automation_agents ag WHERE ag.id = page.to_value)
               END,
               CASE WHEN page.is_activity = 0 THEN {field} END,
               {type_names}
          FROM page
          LEFT JOIN activities a ON page.is_activity = 1 AND a.number = page.seq
         ORDER BY page.reported_at DESC, page.is_activity DESC, page.seq DESC"
    ))?;
    Ok(statement
        .query_map(
            params![ticket, i64::from(limit.clamp(1, 100)), i64::from(offset)],
            |row| {
                if row.get::<_, i64>(0)? == 1 {
                    Ok(ActivityFeedEntry::Authored {
                        activity: Activity {
                            id: row.get(2)?,
                            ticket_id: ticket.to_owned(),
                            brief: row.get(3)?,
                            reported_at: row.get(4)?,
                            updated_at: row.get(5)?,
                            editing_agent: row.get(6)?,
                            supporting_document_id: row.get(9)?,
                            origin: provenance::projected(row, 10)?,
                        },
                    })
                } else {
                    Ok(ActivityFeedEntry::Automatic {
                        id: row.get(1)?,
                        event: crate::HistoryEntry {
                            kind: row.get(2)?,
                            from_value: row.get(7)?,
                            to_value: row.get(8)?,
                            timestamp: row.get(4)?,
                            origin: provenance::projected(row, 10)?,
                            editing_agent: row.get(6)?,
                            from_project_status: row.get(11)?,
                            to_project_status: row.get(12)?,
                            from_agent: row.get(13)?,
                            to_agent: row.get(14)?,
                            field: row.get(15)?,
                            from_type: row.get(16)?,
                            to_type: row.get(17)?,
                        },
                    })
                }
            },
        )?
        .collect::<Result<Vec<_>, _>>()?)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The first update an agent wrote, for Set up ticketd's "An agent has picked
/// up a ticket" step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentUpdate {
    pub reference: String,
    pub editing_agent: String,
    pub reported_at: String,
}

/// The oldest Activity (by insertion) that has an author name, which is how an
/// agent's write differs from a person's. It stops at the first match.
pub(crate) fn first_by_agent(conn: &Connection) -> Result<Option<AgentUpdate>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT t.reference, a.editing_agent, a.reported_at FROM activities a JOIN tickets t ON t.id = a.ticket_id WHERE a.editing_agent IS NOT NULL AND a.editing_agent != '' ORDER BY a.number LIMIT 1",
        )?
        .query_row([], |row| {
            Ok(AgentUpdate {
                reference: row.get(0)?,
                editing_agent: row.get(1)?,
                reported_at: row.get(2)?,
            })
        })
        .optional()?)
}
