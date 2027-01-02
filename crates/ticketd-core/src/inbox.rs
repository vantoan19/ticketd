#[path = "inbox_review_cycles.rs"]
mod review_cycles;
pub use review_cycles::ReviewCycle;
pub(crate) use review_cycles::{
    dismissed_review_ticket_ids, report_author, resume as resume_review,
};

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};

const ENTRIES_TABLE: Table = Table::exported(
    "inbox_entries",
    "id, person, ticket_id, kind, from_value, to_value, timestamp, read, editing_agent",
    Moves,
)
.legacy_export_order(36);

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[
        ENTRIES_TABLE,
        Table::exported("ticket_follows", "person, ticket_id", Moves).legacy_export_order(34),
        Table::exported(
            "ticket_reminders",
            "person, ticket_id, due_at, delivered",
            Moves,
        )
        .legacy_export_order(35),
    ],
    migrations: &[
        review_cycles::MIGRATION,
        Migration {
            id: "inbox.standalone-run-attention",
            requires: &[],
            apply: migrate_run_attention,
            tables: &[ENTRIES_TABLE],
        },
    ],
};

use crate::{Error, Workspace};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// A stable scope for the one local person, independent of editing attribution.
pub(crate) const LOCAL_PERSON: &str = "local-person";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxEntry {
    pub id: i64,
    pub reference: String,
    pub title: String,
    pub kind: String,
    pub from_value: String,
    pub to_value: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_project_status: Option<crate::ProjectStatusRef>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_project_status: Option<crate::ProjectStatusRef>,
    pub timestamp: String,
    pub read: bool,
    pub editing_agent: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    /// True when the update this entry announces has since been deleted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_cycle: Option<ReviewCycle>,
    /// An unfinished Automation run still needs action even after being read.
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub run_needs_you: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The Inbox as its list and the sidebar count show it, read at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InboxAttention {
    /// Every entry, newest first.
    pub entries: Vec<InboxEntry>,
    /// Each ticket with an Inbox review entry: where it stands now, to guard decisions
    /// and to verify an Undo before restoring it to Needs you.
    pub reviews: Vec<ReviewState>,
    /// The reminder each ticket with a reminder entry has now.
    pub reminders: Vec<ReminderState>,
    /// Tickets where a command, Automation or another computer still owns work.
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub busy_tickets: Vec<String>,
    /// Live status for linked answers, independent of when the Chat last changed.
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub closed_chat_tickets: Vec<String>,
    /// To-dos with a closed or unavailable ticket, and deleted to-dos.
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub closed_today_todos: Vec<String>,
    /// To-dos whose current ticket is available and open.
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub open_today_ticket_todos: Vec<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs_info: Vec<NeedsInfoAttention>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NeedsInfoAttention {
    pub id: String,
    pub reference: String,
    pub title: String,
    pub visit: String,
    pub since: String,
    pub question: Option<String>,
    /// Who asked, and the saved Agent if it was one.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked_by: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewState {
    pub reference: String,
    pub status: crate::Status,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub latest_status_change: Option<crate::HistoryEntry>,
    /// The guarded-write number of the current local review transition.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_history_number: Option<i64>,
    /// The Inbox row proven to announce this transition.
    pub current_review_entry_id: Option<i64>,
    /// The transition signature when it can safely identify a saved Undo.
    pub current_review_transition: Option<crate::HistoryEntry>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReminderState {
    pub reference: String,
    pub due_at: String,
}

/// The read of each `InboxEntry`, up to its `WHERE`. A status update is written right after
/// the history row `h` it announces, which names the Project statuses of the change.
const ENTRIES: &str = "SELECT i.id, COALESCE(t.reference, ''), COALESCE(t.title, i.editing_agent, 'Automation run'), i.kind, i.from_value, i.to_value, i.timestamp, i.read, COALESCE(CASE WHEN o.agent_id IS NOT NULL THEN o.actor END, i.editing_agent),
        (i.kind = 'activity' AND NOT EXISTS (SELECT 1 FROM activities a WHERE a.id = i.from_value)),
        (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.from_status_id),
        (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.to_status_id),
        EXISTS (SELECT 1 FROM automation_runs r LEFT JOIN automations a ON a.id = r.automation_id
          WHERE i.kind = 'automation_run' AND r.id = i.from_value AND COALESCE(a.trashed, 0) = 0
          AND r.status = 'needs_attention' AND r.attention_cleared = 0) AS run_needs_you,
        i.ticket_id, o.agent_id
   FROM inbox_entries i LEFT JOIN tickets t ON t.id = i.ticket_id
   LEFT JOIN ticket_history h ON h.number =
        CASE WHEN i.kind = 'status' THEN (
             SELECT c.number FROM ticket_history c
              WHERE c.ticket_id = i.ticket_id AND c.kind = 'status' AND c.timestamp <= i.timestamp
                AND c.from_value = i.from_value AND c.to_value = i.to_value
              ORDER BY c.timestamp DESC, c.number DESC LIMIT 1) END
   LEFT JOIN record_origins o ON o.id = CASE WHEN i.kind = 'activity' THEN (
        SELECT a.id FROM record_origins a
        WHERE a.kind = 'activity' AND a.ticket_id = i.ticket_id AND a.record_id = i.from_value
        ORDER BY a.created_at, a.id LIMIT 1) ELSE h.origin_id END";

const ENTRIES_NO_PROJECT_STATUSES: &str = "SELECT i.id, COALESCE(t.reference, ''), COALESCE(t.title, i.editing_agent, 'Automation run'), i.kind, i.from_value, i.to_value, i.timestamp, i.read, COALESCE(CASE WHEN o.agent_id IS NOT NULL THEN o.actor END, i.editing_agent),
        (i.kind = 'activity' AND NOT EXISTS (SELECT 1 FROM activities a WHERE a.id = i.from_value)),
        NULL,
        NULL,
        EXISTS (SELECT 1 FROM automation_runs r LEFT JOIN automations a ON a.id = r.automation_id
          WHERE i.kind = 'automation_run' AND r.id = i.from_value AND COALESCE(a.trashed, 0) = 0
          AND r.status = 'needs_attention' AND r.attention_cleared = 0) AS run_needs_you,
        i.ticket_id, o.agent_id
   FROM inbox_entries i LEFT JOIN tickets t ON t.id = i.ticket_id
   LEFT JOIN record_origins o ON i.kind = 'activity' AND o.id = (
        SELECT a.id FROM record_origins a
        WHERE a.kind = 'activity' AND a.ticket_id = i.ticket_id AND a.record_id = i.from_value
        ORDER BY a.created_at, a.id LIMIT 1)";

fn entries_sql(connection: &Connection) -> Result<&'static str, Error> {
    let has_project_statuses: bool = connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM project_statuses)")?
        .query_row([], |row| row.get(0))?;
    Ok(if has_project_statuses {
        ENTRIES
    } else {
        ENTRIES_NO_PROJECT_STATUSES
    })
}

fn waiting_questions(connection: &Connection) -> Result<Vec<NeedsInfoAttention>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT t.id, t.reference, t.title, COALESCE(o.id, t.id),
                COALESCE(v.since, o.created_at, h.timestamp, ''),
                a.brief, question.actor, question.agent_id
           FROM tickets t
           LEFT JOIN ticket_history h ON h.number = (
               SELECT h.number FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'status'
                ORDER BY h.number DESC LIMIT 1)
           LEFT JOIN workflow_visit_details v ON v.number = h.number
           LEFT JOIN record_origins o ON o.id = COALESCE(
               CASE WHEN h.to_status_id IS t.project_status_id THEN COALESCE(v.visit_id, h.origin_id) END,
               {recovered}
           )
           LEFT JOIN record_origins question ON question.id = (
               SELECT asked.id FROM record_origins asked
                 JOIN activities said ON said.id = asked.record_id AND said.ticket_id = asked.ticket_id
                WHERE asked.kind = 'activity' AND asked.ticket_id = t.id
                  AND asked.workflow_outcome IS NOT NULL
                  AND json_extract(asked.workflow_outcome, '$.visit') = o.id
                ORDER BY asked.created_at DESC, asked.id LIMIT 1)
           LEFT JOIN activities a ON a.id = question.record_id AND a.ticket_id = question.ticket_id
          WHERE t.trashed = 0 AND t.project_status_id = '{}'
          ORDER BY t.number DESC",
        crate::statuses::NEEDS_INFO_STATUS_ID,
        recovered = crate::workflows::outcomes::waiting_origin_sql("t.id"),
    ))?;
    Ok(statement
        .query_map([], |row| {
            Ok(NeedsInfoAttention {
                id: row.get(0)?,
                reference: row.get(1)?,
                title: row.get(2)?,
                visit: row.get(3)?,
                since: row.get(4)?,
                question: row.get(5)?,
                asked_by: row.get(6)?,
                agent_id: row.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

fn inbox_attention_reviews_sql() -> String {
    let origin = crate::provenance::projection(
        crate::provenance::Kind::Status,
        "h.origin_id",
        "h.ticket_id",
    );
    format!(
        "WITH review_tickets AS MATERIALIZED (
             SELECT t.id, t.reference, t.status, t.number, t.project_id, t.project_status_id,
                    t.type_id
               FROM json_each(?1) j
               JOIN tickets t ON t.id = j.value
         ),
         latest_status AS (
             SELECT ticket_id, number, kind, from_value, to_value, timestamp, editing_agent, origin_id,
                    from_status_id, to_status_id
               FROM (
                 SELECT ticket_id, number, kind, from_value, to_value, timestamp, editing_agent, origin_id,
                        from_status_id, to_status_id,
                        ROW_NUMBER() OVER (PARTITION BY ticket_id ORDER BY timestamp DESC, number DESC) AS rn
                   FROM (
                     SELECT h.ticket_id, h.number, h.kind, h.from_value, h.to_value, h.timestamp, h.editing_agent,
                            CASE WHEN h.sync_snapshot = 0 THEN h.origin_id END AS origin_id,
                            h.from_status_id, h.to_status_id
                       FROM review_tickets t
                       JOIN ticket_history h ON h.number = (
                            SELECT h2.number
                              FROM ticket_history h2
                             WHERE h2.ticket_id = t.id
                               AND h2.kind = 'status'
                               AND h2.from_value <> h2.to_value
                               AND (h2.sync_snapshot = 0 OR NOT EXISTS (
                                    SELECT 1 FROM record_origins o
                                     WHERE o.id = h2.origin_id AND o.kind = 'status'
                                       AND o.ticket_id = h2.ticket_id AND o.to_status = h2.to_value))
                             ORDER BY h2.timestamp DESC, h2.number DESC
                             LIMIT 1
                       )
                     UNION ALL
                     SELECT o.ticket_id, -o.rowid AS number, 'status' AS kind,
                            o.from_status AS from_value, o.to_status AS to_value, o.created_at AS timestamp,
                            NULL AS editing_agent, o.id AS origin_id, o.from_status_id, o.to_status_id
                       FROM review_tickets t
                       JOIN record_origins o ON o.rowid = (
                            SELECT o2.rowid
                              FROM record_origins o2
                             WHERE o2.ticket_id = t.id
                               AND o2.kind = 'status'
                               AND o2.from_status <> o2.to_status
                               AND NOT EXISTS (
                                   SELECT 1 FROM ticket_history h
                                    WHERE h.origin_id = o2.id
                                      AND h.origin_id IS NOT NULL
                                      AND h.sync_snapshot = 0)
                             ORDER BY o2.created_at DESC, o2.rowid ASC
                             LIMIT 1
                       )
                   )
               )
              WHERE rn = 1
         )
         SELECT t.reference, t.status, h.kind, h.from_value, h.to_value, h.timestamp, h.editing_agent, {origin},
                (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.from_status_id),
                (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.to_status_id),
                {}
           FROM review_tickets t
           LEFT JOIN latest_status h ON h.ticket_id = t.id
          ORDER BY t.number DESC",
        crate::statuses::ref_sql("t")
    )
}

fn entry_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<InboxEntry> {
    Ok(InboxEntry {
        id: row.get(0)?,
        reference: row.get::<_, String>(1)?,
        title: row.get(2)?,
        kind: row.get(3)?,
        from_value: row.get(4)?,
        to_value: row.get(5)?,
        timestamp: row.get(6)?,
        read: row.get(7)?,
        editing_agent: row.get(8)?,
        agent_id: row.get(14)?,
        deleted: row.get(9)?,
        review_cycle: None,
        from_project_status: row.get(10)?,
        to_project_status: row.get(11)?,
        run_needs_you: row.get(12)?,
    })
}

/// An Inbox entry for a review transition.
const REVIEW_ENTRY: &str = "i.kind = 'status' AND i.to_value = 'In review'";

struct StatusTransition {
    number: i64,
    fields: crate::HistoryEntry,
    sync_snapshot: bool,
}

struct ReviewIdentity {
    number: i64,
    entry_id: Option<i64>,
    transition: Option<crate::HistoryEntry>,
}

fn review_states(
    connection: &Connection,
    entries: &[InboxEntry],
    review_ticket_ids: &std::collections::BTreeSet<String>,
) -> Result<Vec<ReviewState>, Error> {
    if review_ticket_ids.is_empty() {
        return Ok(Vec::new());
    }
    let review_ids_json = serde_json::to_string(review_ticket_ids)?;
    let identities = review_identities(connection, entries, &review_ids_json)?;
    let mut statement = connection.prepare_cached(&inbox_attention_reviews_sql())?;
    statement
        .query_map([review_ids_json], |row| {
            let latest_status_change = match row.get::<_, Option<String>>(2)? {
                Some(kind) => Some(crate::HistoryEntry {
                    origin: crate::provenance::projected(row, 7)?,
                    kind,
                    from_value: row.get(3)?,
                    to_value: row.get(4)?,
                    timestamp: row.get(5)?,
                    editing_agent: row.get(6)?,
                    from_project_status: row.get(8)?,
                    to_project_status: row.get(9)?,
                    from_agent: None,
                    to_agent: None,
                    from_type: None,
                    to_type: None,
                    field: None,
                }),
                None => None,
            };
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                latest_status_change,
                row.get::<_, Option<crate::ProjectStatusRef>>(10)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(
            |(reference, status, latest_status_change, project_status)| {
                let identity = identities.get(&reference);
                Ok(ReviewState {
                    status: status.parse()?,
                    project_status,
                    latest_status_change,
                    status_history_number: identity.map(|identity| identity.number),
                    current_review_entry_id: identity.and_then(|identity| identity.entry_id),
                    current_review_transition: identity
                        .and_then(|identity| identity.transition.clone()),
                    reference,
                })
            },
        )
        .collect::<Result<Vec<_>, Error>>()
}

fn review_identities(
    connection: &Connection,
    entries: &[InboxEntry],
    review_ids_json: &str,
) -> Result<HashMap<String, ReviewIdentity>, Error> {
    let mut inbox_by_ticket: HashMap<&str, Vec<&InboxEntry>> = HashMap::new();
    for entry in entries.iter().rev().filter(|entry| entry.kind == "status") {
        inbox_by_ticket
            .entry(&entry.reference)
            .or_default()
            .push(entry);
    }
    let mut statement = connection.prepare_cached(
        "SELECT t.id, t.reference, h.number, h.from_value, h.to_value, h.timestamp, h.editing_agent, h.sync_snapshot
           FROM json_each(?1) j
           JOIN tickets t ON t.id = j.value
           JOIN ticket_history h ON h.ticket_id = t.id
          WHERE h.kind = 'status' AND t.status = 'In review'
          ORDER BY h.number",
    )?;
    let mut ticket_ids: HashMap<String, String> = HashMap::new();
    let mut history_by_ticket: HashMap<String, Vec<StatusTransition>> = HashMap::new();
    // The newest status row, a move within a kind included: what guards a decision.
    let mut newest: HashMap<String, i64> = HashMap::new();
    let mut rows = statement.query([review_ids_json])?;
    while let Some(row) = rows.next()? {
        let ticket_id: String = row.get(0)?;
        let reference: String = row.get(1)?;
        let number: i64 = row.get(2)?;
        let from_value: String = row.get(3)?;
        let to_value: String = row.get(4)?;
        newest.insert(reference.clone(), number);
        if from_value == to_value {
            continue;
        }
        ticket_ids.entry(reference.clone()).or_insert(ticket_id);
        history_by_ticket
            .entry(reference)
            .or_default()
            .push(StatusTransition {
                number,
                fields: crate::HistoryEntry {
                    origin: None,
                    from_project_status: None,
                    to_project_status: None,
                    from_agent: None,
                    to_agent: None,
                    from_type: None,
                    to_type: None,
                    field: None,
                    kind: "status".into(),
                    from_value,
                    to_value,
                    timestamp: row.get(5)?,
                    editing_agent: row.get(6)?,
                },
                sync_snapshot: row.get(7)?,
            });
    }
    drop(rows);
    drop(statement);

    struct QualifyingReview {
        reference: String,
        ticket_id: String,
        current: StatusTransition,
        fallback_entry_id: Option<i64>,
        transition: Option<crate::HistoryEntry>,
        number: i64,
    }
    let mut qualifying: Vec<QualifyingReview> = Vec::new();
    let mut probe_targets: Vec<(&str, &str, i64)> = Vec::new();
    for (reference, history) in history_by_ticket {
        let Some(current) = history.last() else {
            continue;
        };
        if current.sync_snapshot
            || current.fields.to_value != "In review"
            || history
                .windows(2)
                .any(|rows| rows[0].fields.to_value != rows[1].fields.from_value)
        {
            continue;
        }

        // The Inbox status rows are a subsequence of raw history: each was written
        // after its history row in the same transaction. The earliest possible
        // matches prove ownership only when the final match reaches the current
        // number. Missed notifications and clock changes cannot make an earlier
        // row own a later transition.
        let mut remaining = history.iter().filter(|row| !row.sync_snapshot);
        let mut matched = None;
        for entry in inbox_by_ticket
            .get(reference.as_str())
            .into_iter()
            .flatten()
        {
            let Some(row) = remaining.find(|row| {
                row.fields.from_value == entry.from_value
                    && row.fields.to_value == entry.to_value
                    && row.fields.editing_agent == entry.editing_agent
            }) else {
                matched = None;
                break;
            };
            matched = Some((row.number, entry.id));
        }
        let fallback_entry_id = matched
            .filter(|(number, _)| *number == current.number)
            .map(|(_, id)| id);
        // Existing Undo records store the transition fields, so expose that
        // signature only when it identifies this one raw history row.
        let transition = (!history
            .iter()
            .any(|row| row.number != current.number && row.fields == current.fields))
        .then(|| current.fields.clone());
        let number = newest.get(&reference).copied().unwrap_or(current.number);
        let ticket_id = ticket_ids.remove(&reference).unwrap_or_default();
        let current = StatusTransition {
            number: current.number,
            fields: current.fields.clone(),
            sync_snapshot: current.sync_snapshot,
        };
        qualifying.push(QualifyingReview {
            reference,
            ticket_id,
            current,
            fallback_entry_id,
            transition,
            number,
        });
    }
    for review in &qualifying {
        probe_targets.push((
            review.ticket_id.as_str(),
            review.current.fields.timestamp.as_str(),
            review.current.number,
        ));
    }
    let mut probed: HashMap<String, i64> = HashMap::new();
    if !probe_targets.is_empty() {
        let targets_json = serde_json::to_string(&probe_targets)?;
        let mut stmt = connection.prepare_cached(&format!(
            "SELECT json_extract(j.value, '$[0]'), i.id
               FROM json_each(?1) j
               JOIN workspace_events e
                 ON e.ticket_id = json_extract(j.value, '$[0]')
                AND e.at = json_extract(j.value, '$[1]')
                AND e.type = 'ticket.status_changed'
                AND json_extract(e.current, '$._inbox_review[0]') = json_extract(j.value, '$[2]')
               JOIN inbox_entries i
                 ON i.id = json_extract(e.current, '$._inbox_review[1]')
                AND i.ticket_id = e.ticket_id AND i.person = ?2 AND {REVIEW_ENTRY}",
        ))?;
        let mut rows = stmt.query(params![targets_json, LOCAL_PERSON])?;
        while let Some(row) = rows.next()? {
            probed.entry(row.get(0)?).or_insert(row.get(1)?);
        }
    }

    let mut identities = HashMap::with_capacity(qualifying.len());
    for review in qualifying {
        let entry_id = probed
            .get(&review.ticket_id)
            .copied()
            .or(review.fallback_entry_id);
        identities.insert(
            review.reference,
            ReviewIdentity {
                number: review.number,
                entry_id,
                transition: review.transition,
            },
        );
    }
    Ok(identities)
}

pub(crate) fn migrate(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch("CREATE TABLE ticket_follows (person TEXT NOT NULL, ticket_id TEXT NOT NULL REFERENCES tickets(id), PRIMARY KEY(person, ticket_id)); CREATE TABLE inbox_entries (id INTEGER PRIMARY KEY AUTOINCREMENT, person TEXT NOT NULL, ticket_id TEXT NOT NULL REFERENCES tickets(id), kind TEXT NOT NULL, from_value TEXT NOT NULL, to_value TEXT NOT NULL, timestamp TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')), read INTEGER NOT NULL DEFAULT 0); CREATE INDEX inbox_person_id ON inbox_entries(person, id DESC);")?;
    Ok(())
}

fn migrate_run_attention(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE inbox_entries_with_runs (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           person TEXT NOT NULL,
           ticket_id TEXT REFERENCES tickets(id) CHECK (ticket_id IS NOT NULL OR kind = 'automation_run'),
           kind TEXT NOT NULL,
           from_value TEXT NOT NULL,
           to_value TEXT NOT NULL,
           timestamp TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
           read INTEGER NOT NULL DEFAULT 0,
           editing_agent TEXT
         );
         INSERT INTO inbox_entries_with_runs
           SELECT id, person, ticket_id, kind, from_value, to_value, timestamp, read, editing_agent
           FROM inbox_entries;
         INSERT INTO sqlite_sequence (name, seq)
           SELECT 'inbox_entries_with_runs', seq FROM sqlite_sequence
           WHERE name = 'inbox_entries' AND NOT EXISTS (
               SELECT 1 FROM sqlite_sequence WHERE name = 'inbox_entries_with_runs'
           );
         UPDATE sqlite_sequence SET seq = MAX(seq, COALESCE(
             (SELECT seq FROM sqlite_sequence WHERE name = 'inbox_entries'), 0
         )) WHERE name = 'inbox_entries_with_runs';
         DROP TABLE inbox_entries;
         ALTER TABLE inbox_entries_with_runs RENAME TO inbox_entries;
         CREATE INDEX inbox_person_id ON inbox_entries(person, id DESC);",
    )?;
    crate::automation_endings::clear_deliberate_stops(tx)?;
    crate::automation_runs::announce(tx)
}

pub(crate) fn migrate_reminders(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch("CREATE TABLE ticket_reminders (person TEXT NOT NULL, ticket_id TEXT NOT NULL REFERENCES tickets(id), due_at TEXT NOT NULL, delivered INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(person, ticket_id));")?;
    Ok(())
}

pub(crate) fn is_acting_local_person(connection: &Connection) -> Result<bool, Error> {
    let local: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'acting_person')
                AND NOT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'origin_command_line')",
        )?
        .query_row([], |row| row.get(0))?;
    Ok(local && crate::events::actor(connection)?.is_none())
}

pub(crate) fn record(
    connection: &Connection,
    ticket_id: &str,
    kind: &str,
    from: &str,
    to: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let agent = crate::history::clean_agent(agent);
    // A connection acting as the local person never notifies them of their own
    // unattributed changes; changes attributed to an agent or a source still do.
    connection
        .prepare_cached("INSERT INTO inbox_entries (person, ticket_id, kind, from_value, to_value, editing_agent) SELECT person, ticket_id, ?2, ?3, ?4, ?5 FROM ticket_follows WHERE ticket_id = ?1 AND (?5 IS NOT NULL OR NOT EXISTS (SELECT 1 FROM sqlite_temp_master WHERE name = 'acting_person'))")?
        .execute(params![ticket_id, kind, from, to, agent])?;
    Ok(())
}

pub(crate) struct ReviewNotificationBoundary {
    event_id: i64,
    entry_id: i64,
}

impl ReviewNotificationBoundary {
    pub(crate) fn capture(connection: &Connection) -> Result<Self, Error> {
        Ok(connection
            .prepare_cached(
                "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'workspace_events'), 0),
                        COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'inbox_entries'), 0)",
            )?
            .query_row([], |row| {
                Ok(Self { event_id: row.get(0)?, entry_id: row.get(1)? })
            })?)
    }

    pub(crate) fn record(
        self,
        connection: &Connection,
        ticket: &str,
        from: &str,
        agent: Option<&str>,
        status_ids: (Option<&str>, Option<&str>),
    ) -> Result<i64, Error> {
        let event: Option<(i64, String)> = connection
            .prepare_cached(
                "SELECT id, at FROM workspace_events
                 WHERE id > ?2 AND ticket_id = ?1 AND type = 'ticket.status_changed'",
            )?
            .query_row(params![ticket, self.event_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        // The status history and event describe the same instant. The indexed
        // timestamp finds candidates; the two stored numbers prove the match.
        let history_number = crate::history::record_status_at(
            connection,
            ticket,
            from,
            "In review",
            agent,
            event.as_ref().map(|(_, at)| at.as_str()),
            status_ids,
        )?;
        if let Some((event, _)) = event {
            connection.prepare_cached(&format!(
                "UPDATE workspace_events SET current = json_set(current, '$._inbox_review', json_array(?5, i.id))
                 FROM inbox_entries i WHERE workspace_events.id = ?1
                   AND i.id > ?2 AND i.ticket_id = ?3 AND i.person = ?4 AND {REVIEW_ENTRY}",
            ))?.execute(params![event, self.entry_id, ticket, LOCAL_PERSON, history_number])?;
        }
        Ok(history_number)
    }
}

pub(crate) fn remove_activity_entries(
    connection: &Connection,
    ticket_id: &str,
    activity_id: &str,
) -> Result<(), Error> {
    connection
        .prepare_cached(
            "DELETE FROM inbox_entries WHERE ticket_id = ?1 AND kind = 'activity' AND from_value = ?2",
        )?
        .execute(params![ticket_id, activity_id])?;
    Ok(())
}

/// Makes the local person follow a ticket; following twice changes nothing.
pub(crate) fn follow(connection: &rusqlite::Connection, ticket_id: &str) -> Result<(), Error> {
    connection
        .prepare_cached("INSERT OR IGNORE INTO ticket_follows (person, ticket_id) VALUES (?1, ?2)")?
        .execute(params![LOCAL_PERSON, ticket_id])?;
    Ok(())
}

/// A reminder time as stored: a whole-second UTC instant, so stored times compare
/// correctly as text. Sub-second parts are dropped, and a leap second (`23:59:60`) reads
/// as the second before it.
fn parse_reminder_time(value: &str) -> Result<String, Error> {
    use chrono::{Datelike, Timelike, format::ParseErrorKind};
    let invalid = |reason: String| Error::InvalidReminderTime(reason);
    let instant = chrono::DateTime::parse_from_rfc3339(value).map_err(|error| {
        invalid(match error.kind() {
            ParseErrorKind::OutOfRange | ParseErrorKind::Impossible => {
                format!("'{value}' is not a valid date and time")
            }
            _ if chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").is_ok() => {
                format!(
                    "'{value}' has no UTC offset; add one, for example {value}Z or {value}+07:00"
                )
            }
            _ => format!(
                "'{value}' is not an RFC 3339 time with an offset, for example 2030-01-01T09:00:00Z or 2030-01-01T09:00:00+07:00"
            ),
        })
    })?;
    let utc = instant.with_timezone(&chrono::Utc);
    if !(0..=9999).contains(&utc.year()) {
        return Err(invalid(format!(
            "'{value}' is outside the years 0000 to 9999"
        )));
    }
    let whole = utc.with_nanosecond(0).unwrap_or(utc);
    Ok(whole.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// Schedule (`Some`) or remove (`None`) the local person's reminder, and answer the one
/// already delivered. Returns whether the ticket had a reminder before.
fn store_reminder(
    scope: &Connection,
    ticket_id: &str,
    due_at: Option<&str>,
) -> Result<bool, Error> {
    let existed: bool = scope
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM ticket_reminders WHERE person = ?1 AND ticket_id = ?2)",
        )?
        .query_row(params![LOCAL_PERSON, ticket_id], |row| row.get(0))?;
    scope
        .prepare_cached("DELETE FROM today_reminder_order WHERE ticket_id = ?1")?
        .execute([ticket_id])?;
    // Snoozing or dismissing answers the reminder already delivered, so it
    // must not keep claiming to be due in the inbox.
    scope
        .prepare_cached(
            "UPDATE inbox_entries SET read = 1 WHERE person = ?1 AND ticket_id = ?2 AND kind = 'reminder' AND read = 0",
        )?
        .execute(params![LOCAL_PERSON, ticket_id])?;
    if let Some(due_at) = due_at {
        scope
            .prepare_cached("INSERT INTO ticket_reminders (person, ticket_id, due_at, delivered) VALUES (?1, ?2, ?3, 0) ON CONFLICT(person, ticket_id) DO UPDATE SET due_at = excluded.due_at, delivered = 0")?
            .execute(params![LOCAL_PERSON, ticket_id, due_at])?;
    } else {
        scope
            .prepare_cached("DELETE FROM ticket_reminders WHERE person = ?1 AND ticket_id = ?2")?
            .execute(params![LOCAL_PERSON, ticket_id])?;
    }
    Ok(existed)
}

impl Workspace {
    /// Marks this connection as the local person using the desktop.
    /// Their unattributed changes skip their Inbox and mark their own Plan updates read.
    pub fn act_as_local_person(&mut self) -> Result<(), Error> {
        if self.acting_local_person {
            return Ok(());
        }
        self.connection
            .execute_batch("CREATE TEMP TABLE IF NOT EXISTS acting_person (x INTEGER)")?;
        self.acting_local_person = true;
        Ok(())
    }
    /// Return the scheduled instant in UTC, independent of following.
    pub fn reminder(&self, reference: &str) -> Result<Option<String>, Error> {
        self.read(|_| {
            let id = crate::relationships::id(&self.connection, reference)?;
            Ok(self
                .connection
                .prepare_cached(
                    "SELECT due_at FROM ticket_reminders WHERE person = ?1 AND ticket_id = ?2",
                )?
                .query_row(params![LOCAL_PERSON, id], |row| row.get(0))
                .optional()?)
        })
    }

    /// Set, reschedule or dismiss a reminder. Every set schedules a new occurrence.
    /// Dismissing a ticket that has no reminder changes nothing; use
    /// [`Workspace::dismiss_reminder`] to learn whether there was one.
    pub fn set_reminder(&mut self, reference: &str, due_at: Option<&str>) -> Result<(), Error> {
        let due_at = due_at.map(parse_reminder_time).transpose()?;
        // A reminder is the person's own, so a ticket in Trash may have one.
        crate::write_scope::run(&self.connection, |scope| {
            let ticket_id = scope.even_if_trashed(reference)?;
            store_reminder(scope, &ticket_id, due_at.as_deref())?;
            Ok(())
        })
    }

    /// Move the ticket's existing reminder to a later time. A ticket without a reminder,
    /// or a time that is not after the current one, is refused: snoozing postpones, it
    /// neither creates a reminder nor brings one forward.
    pub fn snooze_reminder(&mut self, reference: &str, due_at: &str) -> Result<(), Error> {
        let due_at = parse_reminder_time(due_at)?;
        crate::write_scope::run(&self.connection, |scope| {
            let ticket_id = scope.even_if_trashed(reference)?;
            let current: Option<String> = scope
                .query_row(
                    "SELECT due_at FROM ticket_reminders WHERE person = ?1 AND ticket_id = ?2",
                    params![LOCAL_PERSON, ticket_id],
                    |row| row.get(0),
                )
                .optional()?;
            let current = current.ok_or_else(|| Error::NoReminder(reference.to_owned()))?;
            // Stored times are whole-second UTC, but a reminder from an older version may
            // not be, so compare instants rather than strings.
            let is_later = chrono::DateTime::parse_from_rfc3339(&current)
                .map(|current| chrono::DateTime::parse_from_rfc3339(&due_at).ok() > Some(current))
                .unwrap_or(true);
            if !is_later {
                return Err(Error::SnoozeNotLater {
                    reference: reference.to_owned(),
                    current,
                });
            }
            store_reminder(scope, &ticket_id, Some(&due_at))?;
            Ok(())
        })
    }

    /// Remove the ticket's reminder. Returns whether there was one to remove.
    pub fn dismiss_reminder(&mut self, reference: &str) -> Result<bool, Error> {
        crate::write_scope::run(&self.connection, |scope| {
            let ticket_id = scope.even_if_trashed(reference)?;
            store_reminder(scope, &ticket_id, None)
        })
    }

    pub fn is_following(&self, reference: &str) -> Result<bool, Error> {
        self.read(|_| {
            let id = crate::relationships::id(&self.connection, reference)?;
            Ok(self
                .connection
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM ticket_follows WHERE person = ?1 AND ticket_id = ?2)",
                )?
                .query_row(params![LOCAL_PERSON, id], |row| row.get(0))?)
        })
    }
    pub fn set_following(&mut self, reference: &str, following: bool) -> Result<(), Error> {
        // Following is the person's own, so a ticket in Trash may be followed.
        crate::write_scope::run(&self.connection, |scope| {
            let id = scope.even_if_trashed(reference)?;
            if following {
                follow(scope, &id)?;
            } else {
                scope
                    .prepare_cached(
                        "DELETE FROM ticket_follows WHERE person = ?1 AND ticket_id = ?2",
                    )?
                    .execute(params![LOCAL_PERSON, id])?;
            }
            Ok(())
        })
    }
    /// Turn reminders that have come due into inbox entries. Reads never do this: the
    /// reminder poll (the desktop) and the inbox command (the CLI) call it. Insertion and
    /// marking delivered commit together, so each reminder is delivered once, including
    /// across processes. It takes the write lock only when a reminder is due.
    pub fn deliver_due_reminders(&mut self) -> Result<(), Error> {
        // Checked with the same comparison the delivery makes, so the two cannot disagree.
        let due: bool = self.connection.prepare_cached("SELECT EXISTS(SELECT 1 FROM ticket_reminders WHERE person = ?1 AND delivered = 0 AND julianday(due_at) <= julianday('now'))")?.query_row([LOCAL_PERSON], |row| row.get(0))?;
        if !due {
            return Ok(());
        }
        let _delivery = tracing::info_span!("reminder_delivery").entered();
        crate::write_scope::run(&self.connection, |scope| {
            let now: String =
                scope.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |row| {
                    row.get(0)
                })?;
            scope.execute("INSERT INTO inbox_entries (person, ticket_id, kind, from_value, to_value) SELECT person, ticket_id, 'reminder', '', due_at FROM ticket_reminders WHERE person = ?1 AND delivered = 0 AND julianday(due_at) <= julianday(?2)", params![LOCAL_PERSON, now])?;
            scope.execute("UPDATE ticket_reminders SET delivered = 1 WHERE person = ?1 AND delivered = 0 AND julianday(due_at) <= julianday(?2)", params![LOCAL_PERSON, now])?;
            Ok(())
        })
    }
    /// How long until the next undelivered reminder comes due: zero when one already
    /// has, `None` when none is set. The desktop sleeps this long before delivering.
    pub fn next_reminder_due_in(&self) -> Result<Option<std::time::Duration>, Error> {
        let seconds: Option<f64> = self.connection.prepare_cached("SELECT MIN((julianday(due_at) - julianday('now')) * 86400.0) FROM ticket_reminders WHERE person = ?1 AND delivered = 0")?.query_row([LOCAL_PERSON], |row| row.get(0))?;
        Ok(seconds.map(|seconds| std::time::Duration::from_secs_f64(seconds.max(0.0))))
    }
    pub fn inbox(&self, limit: u32, offset: u32) -> Result<Vec<InboxEntry>, Error> {
        self.inbox_page(limit, offset, false)
    }
    /// Read newest-first inbox entries. With `unread_only`, the filter applies before
    /// paging so every page holds only unread entries.
    pub fn inbox_page(
        &self,
        limit: u32,
        offset: u32,
        unread_only: bool,
    ) -> Result<Vec<InboxEntry>, Error> {
        let entries_query = entries_sql(&self.connection)?;
        let mut stmt = self.connection.prepare_cached(&format!("{entries_query} WHERE i.person = ?1 AND (?4 = 0 OR i.read = 0) ORDER BY i.id DESC LIMIT ?2 OFFSET ?3"))?;
        let entries = stmt
            .query_map(
                params![LOCAL_PERSON, limit.min(100), offset, unread_only],
                entry_from_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    /// Every Inbox entry, newest first, along with review state and active reminders.
    /// A fixed number of queries, however long the Inbox is.
    pub fn inbox_attention(&self) -> Result<InboxAttention, Error> {
        self.read_inbox_attention(false)
    }

    /// Native badges need current review cycles, outstanding runs and delivered
    /// reminders. They never open historical entries or undo a review decision.
    pub fn inbox_badge_attention(&self) -> Result<InboxAttention, Error> {
        self.read_inbox_attention(true)
    }

    fn read_inbox_attention(&self, badges_only: bool) -> Result<InboxAttention, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let entries_query = entries_sql(connection)?;
            let filter = if badges_only {
                "AND ((i.kind = 'reminder' AND EXISTS (
                    SELECT 1 FROM ticket_reminders r WHERE r.person = i.person
                    AND r.ticket_id = i.ticket_id AND r.due_at = i.to_value))
                  OR (i.kind = 'automation_run' AND run_needs_you))"
            } else {
                ""
            };
            let mut statement = connection.prepare_cached(&format!(
                "{entries_query} WHERE i.person = ?1 {filter} ORDER BY i.id DESC"
            ))?;
            let mut entries = Vec::new();
            let mut review_ticket_ids: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            let mut reminder_ticket_ids: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            let mut rows = statement.query([LOCAL_PERSON])?;
            while let Some(row) = rows.next()? {
                let entry = entry_from_row(row)?;
                if !badges_only && let Some(ticket_id) = row.get::<_, Option<String>>(13)? {
                    if entry.kind == "status" && entry.to_value == "In review" {
                        review_ticket_ids.insert(ticket_id);
                    } else if entry.kind == "reminder" {
                        reminder_ticket_ids.insert(ticket_id);
                    }
                }
                entries.push(entry);
            }
            drop(rows);
            drop(statement);

            let mut reviews = if badges_only {
                Vec::new()
            } else {
                review_states(connection, &entries, &review_ticket_ids)?
            };
            review_cycles::overlay(connection, &mut entries, &mut reviews)?;
            // The badge query has already matched delivered entries to their active due time.
            let reminders = if badges_only || reminder_ticket_ids.is_empty() {
                Vec::new()
            } else {
                let reminder_ids_json = serde_json::to_string(&reminder_ticket_ids)?;
                let mut statement = connection.prepare_cached(
                    "SELECT t.reference, r.due_at
                       FROM json_each(?2) j
                       JOIN ticket_reminders r ON r.ticket_id = j.value AND r.person = ?1
                       JOIN tickets t ON t.id = r.ticket_id
                      ORDER BY t.number DESC",
                )?;
                statement
                    .query_map(params![LOCAL_PERSON, reminder_ids_json], |row| {
                        Ok(ReminderState {
                            reference: row.get(0)?,
                            due_at: row.get(1)?,
                        })
                    })?
                    .collect::<Result<_, _>>()?
            };
            let busy_tickets = self.today_non_chat_work()?;
            let mut statement = connection.prepare_cached(
                "SELECT DISTINCT t.reference FROM chat_links l JOIN tickets t ON t.id = l.target_id
                 WHERE l.kind = 'ticket' AND (t.trashed = 1 OR t.status NOT IN ('Todo', 'In progress'))"
            )?;
            let closed_chat_tickets = statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            let mut statement = connection.prepare_cached(
                "SELECT todo.id, json_extract(todo.payload, '$.deleted_at') IS NULL
                         AND t.id IS NOT NULL AND t.trashed = 0 AND t.status IN ('Todo', 'In progress')
                 FROM (SELECT DISTINCT todo_id FROM today_chat_starts WHERE chat_id IS NOT NULL) start
                 JOIN today_todos todo ON todo.id = start.todo_id
                 LEFT JOIN tickets t ON json_extract(todo.payload, '$.target.type') = 'record'
                    AND json_extract(todo.payload, '$.target.kind') = 'ticket'
                    AND t.id = json_extract(todo.payload, '$.target.id')
                 WHERE json_extract(todo.payload, '$.deleted_at') IS NOT NULL
                    OR (json_extract(todo.payload, '$.target.type') = 'record'
                        AND json_extract(todo.payload, '$.target.kind') = 'ticket')
                 ORDER BY todo.id",
            )?;
            let mut closed_today_todos = Vec::new();
            let mut open_today_ticket_todos = Vec::new();
            for result in statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            })? {
                let (id, open) = result?;
                if open {
                    open_today_ticket_todos.push(id);
                } else {
                    closed_today_todos.push(id);
                }
            }
            let needs_info = waiting_questions(connection)?;
            Ok(InboxAttention {
                needs_info,
                entries,
                reviews,
                reminders,
                busy_tickets,
                closed_chat_tickets,
                closed_today_todos,
                open_today_ticket_todos,
            })
        })
    }
    /// The person who wrote an update is not told about it: drop the inbox
    /// entries that update produced for them.
    pub fn discard_inbox_for_own_update(&mut self, activity_id: &str) -> Result<(), Error> {
        self.connection
            .prepare_cached(
                "DELETE FROM inbox_entries WHERE person = ?1 AND kind = 'activity' AND from_value = ?2",
            )?
            .execute(params![LOCAL_PERSON, activity_id])?;
        Ok(())
    }
    pub fn set_inbox_read(&mut self, ids: &[i64], read: bool) -> Result<(), Error> {
        if ids.is_empty() {
            return Ok(());
        }
        if ids.len() > 100 {
            return Err(Error::InvalidBatch(
                "at most 100 inbox entries may be changed at once".into(),
            ));
        }
        let non_negative: Vec<i64> = ids.iter().copied().filter(|id| *id >= 0).collect();
        let non_negative_json = (!non_negative.is_empty())
            .then(|| serde_json::to_string(&non_negative))
            .transpose()?;
        crate::write_scope::run(&self.connection, |scope| {
            // An entry can disappear after it was listed (its Activity or Automation run
            // is deleted), and marking it is then a no-op. An ID that was never issued
            // is a mistake, and nothing changes when any ID is one.
            if let Some(ids_json) = non_negative_json.as_deref() {
                let valid: std::collections::HashSet<i64> = scope
                    .prepare_cached(
                        "SELECT j.value FROM json_each(?2) j
                          WHERE EXISTS(SELECT 1 FROM inbox_entries WHERE person = ?1 AND id = j.value)
                             OR j.value BETWEEN 1 AND COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'inbox_entries'), 0)",
                    )?
                    .query_map(params![LOCAL_PERSON, ids_json], |row| row.get(0))?
                    .collect::<Result<_, _>>()?;
                for id in &non_negative {
                    if !valid.contains(id) {
                        return Err(Error::InboxEntryNotFound(*id));
                    }
                }
                scope
                    .prepare_cached(
                        "UPDATE inbox_entries SET read = ?1
                          WHERE person = ?2 AND id IN (SELECT value FROM json_each(?3))",
                    )?
                    .execute(params![read, LOCAL_PERSON, ids_json])?;
            }
            for id in ids {
                if *id < 0 {
                    review_cycles::set_read(scope, *id, read)?;
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_attention_reviews_query_uses_indexes_without_scanning_history_or_origins() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let sql = format!("EXPLAIN QUERY PLAN {}", inbox_attention_reviews_sql());
        let mut stmt = workspace.connection.prepare(&sql).unwrap();
        let plans: Vec<String> = stmt
            .query_map(["[\"ticket-1\"]"], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for detail in &plans {
            assert!(
                !detail.contains("SCAN ticket_history") && !detail.contains("SCAN h2"),
                "unexpected ticket_history scan in plan: {plans:#?}"
            );
            assert!(
                !detail.contains("SCAN record_origins") && !detail.contains("SCAN o2"),
                "unexpected record_origins scan in plan: {plans:#?}"
            );
        }
    }
}
