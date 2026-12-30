use rusqlite::{Connection, Row, params};
use serde::Serialize;

use crate::{Error, ProjectStatusRef, Status, Workspace};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanActivity {
    pub reference: String,
    pub title: String,
    pub timestamp: String,
    pub editing_agent: Option<String>,
    #[serde(flatten)]
    pub change: PlanActivityChange,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanActivityChange {
    Status {
        from: Status,
        to: Status,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        from_project_status: Option<ProjectStatusRef>,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        to_project_status: Option<ProjectStatusRef>,
    },
    Joined,
    Update {
        brief: String,
    },
}

impl Workspace {
    /// Newest status changes, joins and authored updates across the Plan's current members.
    /// The response contains at most 100 events with at most 1024 characters of each brief.
    pub fn plan_activity(&self, id: &str, limit: u32) -> Result<Vec<PlanActivity>, Error> {
        self.read_plan_activity(id, limit, false)
    }

    /// The same events, keeping only each member's latest change before applying the limit.
    pub fn latest_plan_activity(&self, id: &str, limit: u32) -> Result<Vec<PlanActivity>, Error> {
        self.read_plan_activity(id, limit, true)
    }

    fn read_plan_activity(
        &self,
        id: &str,
        limit: u32,
        latest_per_ticket: bool,
    ) -> Result<Vec<PlanActivity>, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            crate::plans::get(tx, id)?;
            read_plan_activity(tx, id, limit, latest_per_ticket)
        })
    }
}

const LATEST_ACTIVITY_AT_SQL: &str = "SELECT
    MAX((
        SELECT timestamp FROM ticket_history
        WHERE ticket_id = t.id AND (kind = 'status' OR (kind = 'plan' AND to_value = ?1))
        ORDER BY timestamp DESC, number DESC LIMIT 1
    )),
    MAX((
        SELECT MAX(reported_at) FROM activities
        WHERE ticket_id = t.id
    ))
FROM tickets t
WHERE t.plan_id = ?1 AND t.trashed = 0";

pub(crate) fn latest_activity_at(conn: &Connection, id: &str) -> Result<Option<String>, Error> {
    let mut stmt = conn.prepare_cached(LATEST_ACTIVITY_AT_SQL)?;
    let (history_max, activity_max): (Option<String>, Option<String>) =
        stmt.query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(match (history_max, activity_max) {
        (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
        (a, b) => a.or(b),
    })
}

const LATEST_PLAN_ACTIVITY_SQL: &str = "WITH members AS MATERIALIZED (
    SELECT id, reference, title
    FROM tickets
    WHERE plan_id = ?1 AND trashed = 0
), candidates AS (
    SELECT m.id, m.reference, m.title, h.kind, h.timestamp, h.editing_agent,
           h.from_value, h.to_value, NULL AS brief, 0 AS authored, h.number,
           h.from_status_id, h.to_status_id
    FROM members m
    JOIN ticket_history h ON h.number = (
        SELECT number FROM ticket_history
        WHERE ticket_id = m.id AND (kind = 'status' OR (kind = 'plan' AND to_value = ?1))
        ORDER BY timestamp DESC, number DESC LIMIT 1
    )
    UNION ALL
    SELECT m.id, m.reference, m.title, 'update', a.reported_at, a.editing_agent,
           NULL, NULL, substr(a.brief, 1, 1024), 1, a.number, NULL, NULL
    FROM members m
    JOIN activities a ON a.number = (
        SELECT number FROM activities
        WHERE ticket_id = m.id
        ORDER BY reported_at DESC, number DESC LIMIT 1
    )
), ranked AS (
    SELECT *, row_number() OVER (
        PARTITION BY id ORDER BY timestamp DESC, authored DESC, number DESC
    ) AS member_order
    FROM candidates
), top_events AS MATERIALIZED (
    SELECT reference, title, timestamp, editing_agent, kind, from_value, to_value, brief,
           authored, number, from_status_id, to_status_id
    FROM ranked
    WHERE member_order = 1
    ORDER BY timestamp DESC, authored DESC, number DESC
    LIMIT ?2
)
SELECT reference, title, timestamp, editing_agent, kind, from_value, to_value, brief,
    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = from_status_id),
    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = to_status_id)
FROM top_events
ORDER BY timestamp DESC, authored DESC, number DESC";

const PLAN_ACTIVITY_SQL: &str = "WITH members AS MATERIALIZED (
    SELECT id, reference, title
    FROM tickets
    WHERE plan_id = ?1 AND trashed = 0
), top_events AS MATERIALIZED (
    SELECT reference, title, timestamp, editing_agent, kind, from_value, to_value, brief,
           authored, number, from_status_id, to_status_id
    FROM (
        SELECT m.reference, m.title, h.kind, h.timestamp, h.editing_agent,
               h.from_value, h.to_value, NULL AS brief, 0 AS authored, h.number,
               h.from_status_id, h.to_status_id
        FROM members m
        JOIN ticket_history h ON h.ticket_id = m.id
        WHERE h.kind = 'status' OR (h.kind = 'plan' AND h.to_value = ?1)
        UNION ALL
        SELECT m.reference, m.title, 'update' AS kind, a.reported_at AS timestamp, a.editing_agent,
               NULL AS from_value, NULL AS to_value, substr(a.brief, 1, 1024) AS brief,
               1 AS authored, a.number, NULL AS from_status_id, NULL AS to_status_id
        FROM members m
        JOIN activities a ON a.ticket_id = m.id
    )
    ORDER BY timestamp DESC, authored DESC, number DESC
    LIMIT ?2
)
SELECT reference, title, timestamp, editing_agent, kind, from_value, to_value, brief,
    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = from_status_id),
    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = to_status_id)
FROM top_events
ORDER BY timestamp DESC, authored DESC, number DESC";

fn read_plan_activity(
    conn: &Connection,
    id: &str,
    limit: u32,
    latest_per_ticket: bool,
) -> Result<Vec<PlanActivity>, Error> {
    let limit = limit.min(100);
    if limit == 0 {
        return Ok(Vec::new());
    }
    let sql = if latest_per_ticket {
        LATEST_PLAN_ACTIVITY_SQL
    } else {
        PLAN_ACTIVITY_SQL
    };
    let mut stmt = conn.prepare_cached(sql)?;
    Ok(stmt
        .query_map(params![id, limit], read_event)?
        .collect::<Result<Vec<_>, _>>()?)
}

fn read_event(row: &Row<'_>) -> rusqlite::Result<PlanActivity> {
    let change = match row.get_ref(4)?.as_str()? {
        "status" => PlanActivityChange::Status {
            from: read_status(row, 5)?,
            to: read_status(row, 6)?,
            from_project_status: row.get(8)?,
            to_project_status: row.get(9)?,
        },
        "plan" => PlanActivityChange::Joined,
        "update" => PlanActivityChange::Update { brief: row.get(7)? },
        kind => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid Plan activity kind: {kind}"),
                )
                .into(),
            ));
        }
    };
    Ok(PlanActivity {
        reference: row.get(0)?,
        title: row.get(1)?,
        timestamp: row.get(2)?,
        editing_agent: row.get(3)?,
        change,
    })
}

fn read_status(row: &Row<'_>, column: usize) -> rusqlite::Result<Status> {
    row.get::<_, String>(column)?.parse().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_activity_queries_do_not_scan_history_or_activities() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("plan_activity.sqlite3")).unwrap();
        for (name, sql) in [
            ("all", PLAN_ACTIVITY_SQL),
            ("latest", LATEST_PLAN_ACTIVITY_SQL),
        ] {
            let mut stmt = workspace
                .connection
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
            let details: Vec<String> = stmt
                .query_map(params!["plan-1", 50u32], |row| row.get(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let plan = details.join("\n");
            assert!(
                !plan.contains("SCAN ticket_history"),
                "{name} query scanned ticket_history:\n{plan}"
            );
            assert!(
                !plan.contains("SCAN activities"),
                "{name} query scanned activities:\n{plan}"
            );
        }
        let mut stmt = workspace
            .connection
            .prepare(&format!("EXPLAIN QUERY PLAN {LATEST_ACTIVITY_AT_SQL}"))
            .unwrap();
        let details: Vec<String> = stmt
            .query_map(["plan-1"], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let plan = details.join("\n");
        assert!(
            !plan.contains("SCAN ticket_history"),
            "latest_activity_at scanned ticket_history:\n{plan}"
        );
        assert!(
            !plan.contains("SCAN activities"),
            "latest_activity_at scanned activities:\n{plan}"
        );
        assert!(
            !plan.contains("SCAN tickets"),
            "latest_activity_at scanned tickets:\n{plan}"
        );
    }
}
