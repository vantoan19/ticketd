use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::format::{ChangeToken::Moves, Table, named::Migration};
use crate::{Error, HistoryEntry, InboxEntry, ReviewState, Workspace};

pub(super) const MIGRATION: Migration = Migration {
    id: "inbox.review-cycles",
    requires: &["statuses.record-origin-ids"],
    apply: migrate,
    tables: &[
        Table::exported("inbox_review_settings", "id, imported_before", Moves),
        Table::exported(
            "inbox_review_decisions",
            "id, dismissed, changed_at, deferred_until",
            Moves,
        ),
        Table::exported("inbox_review_reads", "id, read", Moves),
        Table::exported("inbox_review_resumptions", "number, origin_id", Moves),
    ],
};

fn migrate(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE inbox_review_settings (
           id INTEGER PRIMARY KEY CHECK(id = 1), imported_before TEXT NOT NULL);
         INSERT INTO inbox_review_settings SELECT 1, strftime('%Y-%m-%dT%H:%M:%fZ','now')
           WHERE EXISTS (SELECT 1 FROM tickets WHERE status = 'In review');
         CREATE TABLE inbox_review_decisions (
           id TEXT PRIMARY KEY, dismissed INTEGER NOT NULL, changed_at TEXT NOT NULL);
         CREATE TABLE inbox_review_reads (id TEXT PRIMARY KEY, read INTEGER NOT NULL);
         CREATE TABLE inbox_review_resumptions (number INTEGER PRIMARY KEY, origin_id TEXT NOT NULL);
         CREATE INDEX inbox_current_review_history ON ticket_history(ticket_id, number DESC)
           WHERE kind = 'status' AND from_value <> to_value;",
    )?;
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCycle {
    pub id: String,
    pub plan_id: Option<String>,
    pub plan_name: Option<String>,
    pub started_at: Option<String>,
    pub deferred_until: Option<String>,
}

/// What waits for the person: tickets In review, and tickets at a status the person
/// gave to themselves that somebody else brought there.
///
/// The raw row `h` began the current stay. For a status nobody set up that is the last
/// change of kind; for one with a holder or outcomes it is the current visit, which a
/// move inside one kind also begins. Its origin `o` gives a portable identity even if
/// its metadata arrives after the ticket.
fn current(connection: &Connection) -> Result<String, Error> {
    let step = crate::statuses::shown_sql("t");
    // SQLite builds these lists once for a statement. A Workspace without them asks no
    // ticket which status shows it.
    const SET_UP: &str = "SELECT status_id FROM workflow_steps WHERE who IS NOT NULL
        UNION ALL SELECT status_id FROM workflow_outcomes WHERE outcomes <> '[]'";
    const HELD: &str = "SELECT status_id FROM workflow_steps
        WHERE json_extract(who, '$.kind') IN ('holder', 'agent', 'nobody')";
    let any = |list: &str| {
        connection
            .prepare_cached(&format!("SELECT EXISTS({list})"))?
            .query_row([], |row| row.get::<_, bool>(0))
    };
    let moved_within = if any(SET_UP)? {
        format!("OR c.from_status_id IS NOT c.to_status_id AND {step} IN ({SET_UP})")
    } else {
        String::new()
    };
    let not_held = if any(HELD)? {
        held_sql(connection, &step, HELD)?
    } else {
        String::new()
    };
    let waiting = waiting_sql(connection, &step)?;
    Ok(format!(
        "
    FROM tickets t
    JOIN ticket_history h ON h.number = (
        SELECT c.number FROM ticket_history c WHERE c.ticket_id = t.id AND c.kind = 'status'
          AND (c.from_value <> c.to_value
            {moved_within})
        ORDER BY c.number DESC LIMIT 1)
    LEFT JOIN inbox_review_resumptions r ON r.number = h.number
    LEFT JOIN workflow_visit_details v ON v.number = h.number
    LEFT JOIN record_origins o ON o.id = COALESCE(r.origin_id, v.visit_id, h.origin_id)
      AND o.kind = 'status' AND o.ticket_id = t.id AND o.to_status = t.status
    WHERE {waiting} AND t.trashed = 0 AND h.to_value = t.status
      {not_held}
      AND (o.channel = 'command_line' OR o.channel = 'automation'
        OR (o.actor IS NOT NULL AND o.actor NOT IN ('Person', 'local-person'))
        OR (h.editing_agent IS NOT NULL AND h.editing_agent <> 'local-person')
        -- A blocker that got Done brought it, not the person's own move.
        OR json_extract(o.workflow_outcome, '$.waited') IS NOT NULL)"
    ))
}

/// Leaves out the tickets shown by a step that another holds. A ticket that names no
/// status shows its kind's default, so it is looked up only for a kind whose default
/// step is held.
fn held_sql(connection: &Connection, step: &str, held: &str) -> Result<String, Error> {
    let default = crate::statuses::default_sql("s.project_id", "s.kind");
    let kinds = connection
        .prepare_cached(&format!(
            "SELECT DISTINCT s.kind FROM project_statuses s
              WHERE s.trashed = 0 AND s.id IN ({held}) AND s.id IS {default}"
        ))?
        .query_map([], |row| {
            row.get::<_, String>(0).map(|kind| format!("'{kind}'"))
        })?
        .collect::<Result<Vec<_>, _>>()?
        .join(", ");
    let by_default = if kinds.is_empty() {
        String::new()
    } else {
        format!("WHEN t.status IN ({kinds}) THEN COALESCE({step}, '') NOT IN ({held})")
    };
    Ok(format!(
        "AND CASE WHEN t.project_status_id IS NOT NULL
            THEN t.project_status_id NOT IN ({held}) {by_default} ELSE 1 END"
    ))
}

/// Which tickets may wait. A status the person gave to themselves narrows the read to
/// its kind, and to the tickets that name it unless their kind's default shows it.
fn waiting_sql(connection: &Connection, step: &str) -> Result<String, Error> {
    const YOURS: &str = "SELECT status_id FROM workflow_steps
        WHERE json_extract(who, '$.kind') = 'you'";
    let default = crate::statuses::default_sql("s.project_id", "s.kind");
    let mut statement = connection.prepare_cached(&format!(
        "SELECT s.kind, MAX(s.id IS {default}) FROM project_statuses s
          WHERE s.trashed = 0 AND s.kind IN ('Todo', 'In progress') AND s.id IN ({YOURS})
          GROUP BY s.kind"
    ))?;
    let mut kinds = Vec::new();
    let mut implicit = false;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        kinds.push(format!("'{}'", row.get::<_, String>(0)?));
        implicit |= row.get::<_, bool>(1)?;
    }
    if kinds.is_empty() {
        return Ok("t.status = 'In review'".into());
    }
    let kinds = kinds.join(", ");
    let shown = if implicit {
        step
    } else {
        "t.project_status_id"
    };
    Ok(format!(
        "t.status IN ('In review', {kinds})
          AND (t.status = 'In review' OR {shown} IN ({YOURS}))"
    ))
}

const ID: &str = "COALESCE(o.id, t.id || ':' || h.number)";
const ENTRY_NUMBER: &str = "COALESCE((SELECT MIN(original.number) FROM ticket_history original
    WHERE original.ticket_id = t.id AND original.origin_id = o.id), h.number)";

/// A guarded inverse of a review decision reopens the same request.
pub(crate) fn resume(connection: &Connection, ticket: &str, decision: i64) -> Result<(), Error> {
    connection
        .prepare_cached(
            "INSERT INTO inbox_review_resumptions(number, origin_id)
        SELECT (SELECT MAX(number) FROM ticket_history WHERE ticket_id = ?1 AND kind = 'status'),
            COALESCE(r.origin_id, h.origin_id)
        FROM ticket_history d
        JOIN ticket_history h ON h.number = (SELECT c.number FROM ticket_history c
            WHERE c.ticket_id = d.ticket_id AND c.kind = 'status' AND c.number < d.number
              AND c.from_value <> c.to_value ORDER BY c.number DESC LIMIT 1)
        LEFT JOIN inbox_review_resumptions r ON r.number = h.number
        WHERE d.number = ?2 AND d.ticket_id = ?1 AND d.from_value = 'In review'
            AND d.to_value IN ('Done', 'In progress') AND h.to_value = 'In review'
            AND COALESCE(r.origin_id, h.origin_id) IS NOT NULL
            AND EXISTS (SELECT 1 FROM request_outcomes decision
              WHERE (json_extract(decision.request, '$.operation') = 'change_ticket'
                     AND json_extract(decision.request, '$.patch.expected_status') = 'In review'
                     AND json_extract(decision.request, '$.patch.status') = 'Done'
                     AND json_extract(decision.outcome, '$.value.id') = ?1
                     AND json_extract(decision.outcome, '$.value.status_history_number') = ?2)
                 OR (json_extract(decision.request, '$.operation') = 'send_back'
                     AND json_extract(decision.outcome, '$.value.ticket.id') = ?1
                     AND json_extract(decision.outcome, '$.value.status_history_number') = ?2))",
        )?
        .execute(params![ticket, decision])?;
    Ok(())
}

pub(super) fn overlay(
    connection: &Connection,
    entries: &mut Vec<InboxEntry>,
    reviews: &mut Vec<ReviewState>,
) -> Result<(), Error> {
    let mut stmt = connection.prepare_cached(&format!(
        "SELECT {ID}, {ENTRY_NUMBER}, t.reference, t.title,
            CASE WHEN t.status = 'In review' THEN t.plan_id END,
            (SELECT p.name FROM plans p WHERE p.id = t.plan_id AND t.status = 'In review'),
            COALESCE(o.from_status, h.from_value), COALESCE(o.created_at, h.timestamp),
            COALESCE(o.actor, h.editing_agent, 'Command line'),
            COALESCE((SELECT read FROM inbox_review_reads WHERE id = {ID}),
                julianday(COALESCE(o.created_at, h.timestamp)) <
                COALESCE(julianday((SELECT imported_before FROM inbox_review_settings WHERE id = 1)), 0)),
            COALESCE((SELECT dismissed FROM inbox_review_decisions WHERE id = {ID}), 0),
            (SELECT MAX(n.number) FROM ticket_history n WHERE n.ticket_id = t.id AND n.kind = 'status'),
            (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s
                WHERE s.id = COALESCE(o.from_status_id, h.from_status_id)),
            {},
            (SELECT w.timestamp FROM ticket_history w WHERE w.ticket_id = t.id AND w.kind = 'status'
              AND w.number < {ENTRY_NUMBER} AND w.to_value = 'In progress' AND w.from_value <> w.to_value
              ORDER BY w.number DESC LIMIT 1),
            (SELECT i.id FROM workspace_events e
              JOIN inbox_entries i ON i.id = json_extract(e.current, '$._inbox_review[1]')
              WHERE e.ticket_id = t.id AND e.type = 'ticket.status_changed'
                AND e.at = COALESCE(o.created_at, h.timestamp)
                AND json_extract(e.current, '$._inbox_review[0]') = {ENTRY_NUMBER}
                AND i.ticket_id = t.id AND i.person = 'local-person'),
            (SELECT deferred_until FROM inbox_review_decisions WHERE id = {ID}),
            o.agent_id, t.status
         {}",
        crate::statuses::ref_sql("t"),
        current(connection)?,
    ))?;
    let review_indexes: std::collections::HashMap<_, _> = reviews
        .iter()
        .enumerate()
        .map(|(index, review)| (review.reference.clone(), index))
        .collect();
    let entry_indexes: std::collections::HashMap<_, _> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.id, index))
        .collect();
    let mut dismissed_entries = std::collections::HashSet::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let cycle = ReviewCycle {
            id: row.get(0)?,
            plan_id: row.get(4)?,
            plan_name: row.get(5)?,
            started_at: row.get(14)?,
            deferred_until: row.get(16)?,
        };
        let number: i64 = row.get(1)?;
        let reference: String = row.get(2)?;
        let review = review_indexes
            .get(&reference)
            .map(|&index| &mut reviews[index]);
        let receipt_entry: Option<i64> = row.get(15)?;
        let existing_entry = review
            .as_ref()
            .and_then(|state| state.current_review_entry_id)
            .or(receipt_entry)
            .and_then(|id| entry_indexes.get(&id).copied());
        let dismissed: bool = row.get(10)?;
        if dismissed {
            if let Some(index) = existing_entry {
                dismissed_entries.insert(entries[index].id);
            }
            if let Some(state) = review {
                state.current_review_entry_id = None;
            }
            continue;
        }
        let mut entry = InboxEntry {
            id: -number,
            reference: reference.clone(),
            title: row.get(3)?,
            kind: "status".into(),
            from_value: row.get(6)?,
            to_value: row.get(18)?,
            from_project_status: row.get(12)?,
            to_project_status: row.get(13)?,
            timestamp: row.get(7)?,
            read: row.get(9)?,
            editing_agent: row.get(8)?,
            agent_id: row.get(17)?,
            deleted: false,
            review_cycle: Some(cycle),
            run_needs_you: false,
        };
        let history = HistoryEntry {
            origin: None,
            kind: entry.kind.clone(),
            from_value: entry.from_value.clone(),
            to_value: entry.to_value.clone(),
            timestamp: entry.timestamp.clone(),
            editing_agent: entry.editing_agent.clone(),
            from_project_status: entry.from_project_status.clone(),
            to_project_status: entry.to_project_status.clone(),
            from_agent: None,
            to_agent: None,
            from_type: None,
            to_type: None,
            field: None,
        };
        let entry_id = if let Some(index) = existing_entry {
            let existing = &mut entries[index];
            existing.review_cycle = entry.review_cycle.take();
            existing.agent_id = entry.agent_id;
            if existing.editing_agent.is_none() {
                existing.editing_agent.clone_from(&entry.editing_agent);
            }
            existing.id
        } else {
            let id = entry.id;
            entries.push(entry);
            id
        };
        let state = ReviewState {
            reference,
            status: history.to_value.parse()?,
            project_status: history.to_project_status.clone(),
            latest_status_change: Some(history.clone()),
            status_history_number: row.get(11)?,
            current_review_entry_id: Some(entry_id),
            current_review_transition: Some(history),
        };
        if let Some(review) = review {
            review.current_review_entry_id = Some(entry_id);
            review.status_history_number = state.status_history_number;
            if review.current_review_transition.is_none() {
                review.current_review_transition = state.current_review_transition;
            }
        } else {
            reviews.push(state);
        }
    }
    entries.retain(|entry| !dismissed_entries.contains(&entry.id));
    if entries.iter().any(|entry| entry.id < 0) {
        entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
    }
    Ok(())
}

pub(crate) fn report_author(
    connection: &Connection,
    ticket: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT COALESCE(o.actor, h.editing_agent) {} AND t.id = ?1",
            current(connection)?,
        ))?
        .query_row([ticket], |row| row.get(0))
        .optional()?
        .flatten())
}

pub(crate) fn dismissed_review_ticket_ids(
    connection: &Connection,
) -> Result<std::collections::HashSet<String>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT t.id {} AND EXISTS (
            SELECT 1 FROM inbox_review_decisions WHERE id = {ID} AND dismissed = 1)",
        current(connection)?,
    ))?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(super) fn set_read(connection: &Connection, id: i64, read: bool) -> Result<(), Error> {
    let cycle: Option<String> = connection
        .prepare_cached(&format!(
            "SELECT {ID} {} AND {ENTRY_NUMBER} = ?1",
            current(connection)?,
        ))?
        .query_row([id.saturating_neg()], |row| row.get(0))
        .optional()?;
    if let Some(cycle) = cycle {
        connection.execute(
            "INSERT INTO inbox_review_reads(id, read) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET read = excluded.read",
            params![cycle, read],
        )?;
    }
    Ok(())
}

enum ReviewDecision {
    Open,
    Dismissed,
    Deferred(NaiveDate),
}

impl ReviewDecision {
    fn fields(self) -> (bool, Option<String>) {
        match self {
            Self::Open => (false, None),
            Self::Dismissed => (true, None),
            Self::Deferred(day) => (false, Some(day.to_string())),
        }
    }
}

impl Workspace {
    /// Dismiss or restore the named review cycles. A changed cycle is never affected.
    pub fn set_reviews_dismissed(&mut self, ids: &[String], dismissed: bool) -> Result<(), Error> {
        if dismissed {
            self.set_review_decisions(ids, ReviewDecision::Dismissed, None)
        } else {
            self.set_review_decisions(ids, ReviewDecision::Open, Some(ReviewDecision::Dismissed))
        }
    }

    /// Hide a review from Today until the supplied date. It stays in the Inbox.
    pub fn set_reviews_deferred(
        &mut self,
        ids: &[String],
        until: Option<NaiveDate>,
    ) -> Result<(), Error> {
        self.set_review_decisions(
            ids,
            until.map_or(ReviewDecision::Open, ReviewDecision::Deferred),
            None,
        )
    }

    /// Take back a deferral only if the same cycle is still deferred to that date.
    pub fn undo_reviews_deferred(
        &mut self,
        ids: &[String],
        expected: NaiveDate,
    ) -> Result<(), Error> {
        self.set_review_decisions(
            ids,
            ReviewDecision::Open,
            Some(ReviewDecision::Deferred(expected)),
        )
    }

    fn set_review_decisions(
        &mut self,
        ids: &[String],
        decision: ReviewDecision,
        expected: Option<ReviewDecision>,
    ) -> Result<(), Error> {
        if ids.is_empty() || ids.len() > 100 || ids.iter().any(|id| id.len() > 100) {
            return Err(Error::InvalidBatch(
                "supply 1 to 100 review cycle ids".into(),
            ));
        }
        crate::write_scope::run(&self.connection, |scope| {
            let current = current(scope)?;
            let mut stmt = scope.prepare_cached(&format!(
                "INSERT INTO inbox_review_decisions(id, dismissed, changed_at, deferred_until)
                 SELECT {ID}, ?2, strftime('%Y-%m-%dT%H:%M:%fZ','now'), ?3 {current} AND {ID} = ?1
                   AND (?4 IS NULL OR EXISTS (SELECT 1 FROM inbox_review_decisions
                       WHERE id = ?1 AND dismissed = ?4 AND deferred_until IS ?5))
                 ON CONFLICT(id) DO UPDATE SET dismissed = excluded.dismissed,
                   changed_at = excluded.changed_at, deferred_until = excluded.deferred_until
                 WHERE inbox_review_decisions.dismissed IS NOT excluded.dismissed
                    OR inbox_review_decisions.deferred_until IS NOT excluded.deferred_until"
            ))?;
            let (dismissed, until) = decision.fields();
            let (expected_dismissed, expected_until) = expected.map_or((None, None), |decision| {
                let (dismissed, until) = decision.fields();
                (Some(dismissed), until)
            });
            for id in ids.iter().collect::<std::collections::BTreeSet<_>>() {
                let changed = stmt.execute(params![
                    id,
                    dismissed,
                    until,
                    expected_dismissed,
                    expected_until
                ])?;
                if expected_dismissed.is_some() && changed == 0 {
                    return Err(Error::TodayUndoChanged);
                }
            }
            Ok(())
        })
    }
}
