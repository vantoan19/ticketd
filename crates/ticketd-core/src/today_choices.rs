use rusqlite::params;
use serde::Serialize;

use super::{TodayRecordKind, TodayTarget};
use crate::{Error, Status, Workspace, readiness};

#[derive(Debug, Serialize)]
pub struct TodayChoice {
    pub target: TodayTarget,
    pub title: String,
    pub reference: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TodayChoices {
    pub items: Vec<TodayChoice>,
    pub has_more: bool,
}

impl Workspace {
    /// The ordered, unclaimed work shown by Choose tickets and the CLI.
    pub fn today_ready(&self, offset: u32, limit: u32) -> Result<TodayChoices, Error> {
        let limit = limit.clamp(1, 100);
        let sql = format!(
            "WITH candidates AS (
               SELECT t.id, t.title, t.reference, t.status, t.number, p.name AS plan,
                   COALESCE((SELECT MIN(e.at) FROM workspace_events e
                             WHERE e.ticket_id = t.id AND e.type = 'ticket.created'),
                            (SELECT MIN(h.timestamp) FROM visible_ticket_history h
                             WHERE h.ticket_id = t.id)) AS created,
                   (SELECT MAX(h.timestamp) FROM dependencies d
                    JOIN visible_ticket_history h ON h.ticket_id = d.blocker_id
                    WHERE d.dependent_id = t.id AND h.kind = 'status' AND h.to_value = 'Done') AS unblocked,
                   EXISTS(SELECT 1 FROM today_todos later
                          WHERE json_extract(later.payload, '$.target.kind') = 'ticket'
                            AND json_extract(later.payload, '$.target.id') = t.id
                            AND json_extract(later.payload, '$.deleted_at') IS NULL
                            AND json_extract(later.payload, '$.bucket.date') IS NULL) AS is_later,
                   ROW_NUMBER() OVER (PARTITION BY p.id ORDER BY
                       (SELECT COUNT(*) FROM dependencies d JOIN tickets dependent ON dependent.id = d.dependent_id
                        WHERE d.blocker_id = t.id AND dependent.plan_id = p.id AND dependent.trashed = 0
                          AND dependent.status <> 'Done') DESC, t.number) AS plan_order
               FROM tickets t
               LEFT JOIN plans p ON p.id = t.plan_id AND p.archived = 0
                   AND EXISTS(SELECT 1 FROM tickets member WHERE member.plan_id = p.id AND member.trashed = 0
                              AND julianday(member.updated_at) >= julianday('now', '-7 days'))
               WHERE t.trashed = 0 AND t.status IN ('Todo', 'In progress')
                   {}
                   AND NOT EXISTS(SELECT 1 FROM today_todos x
                                  WHERE json_extract(x.payload, '$.target.kind') = 'ticket'
                                    AND json_extract(x.payload, '$.target.id') = t.id
                                    AND json_extract(x.payload, '$.deleted_at') IS NULL
                                    AND json_extract(x.payload, '$.bucket.date') IS NOT NULL)
                   AND NOT EXISTS(SELECT 1 FROM ticket_reminders r
                                  WHERE r.ticket_id = t.id AND julianday(r.due_at) > julianday('now'))
             ), reasons AS (
               SELECT *, COALESCE(unblocked, created) AS ready_since,
                      CASE WHEN is_later THEN 4
                           WHEN status = 'In progress' THEN 0
                           WHEN julianday(COALESCE(unblocked, created)) >= julianday('now', '-7 days') THEN 1
                           WHEN plan IS NOT NULL AND plan_order = 1 THEN 2
                           ELSE 3 END AS priority
               FROM candidates
             )
             SELECT id, title, reference, CASE priority
                 WHEN 0 THEN 'In progress · Nobody on it'
                 WHEN 1 THEN 'Ready since ' || substr(ready_since, 1, 10)
                 WHEN 2 THEN 'Next in ' || plan
                 WHEN 4 THEN 'Later'
                 ELSE COALESCE('Added on ' || substr(created, 1, 10), 'Ready') END
             FROM reasons
             ORDER BY priority, CASE WHEN priority = 1 THEN ready_since END DESC, number DESC
             LIMIT ?1 OFFSET ?2",
            available_ticket_sql(),
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        let items = statement
            .query_map(params![limit + 1, offset], |row| {
                Ok(TodayChoice {
                    target: TodayTarget::ticket(row.get::<_, String>(0)?),
                    title: row.get(1)?,
                    reference: row.get(2)?,
                    reason: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(page(items, limit))
    }

    /// Search open records across the workspace, with tickets first.
    pub fn today_find(
        &self,
        query: &str,
        tickets_only: bool,
        offset: u32,
        limit: u32,
    ) -> Result<TodayChoices, Error> {
        let limit = limit.clamp(1, 100);
        let connection = &self.connection;
        let sql = format!(
            "WITH records AS (
                 SELECT 0 AS kind, t.id, t.title, t.reference,
                     (SELECT 'Waiting for ' || group_concat(b.reference, ', ') FROM dependencies d
                      JOIN tickets b ON b.id = d.blocker_id
                      WHERE d.dependent_id = t.id AND {}) AS reason
                 FROM tickets t WHERE t.trashed = 0 AND t.status IN ('{}', '{}', '{}')
                 UNION ALL SELECT 1, id, name, NULL, 'Plan' FROM plans WHERE archived = 0 AND NOT ?2
                 UNION ALL SELECT 2, id, COALESCE(title, 'Chat'), NULL, 'Chat' FROM chats WHERE trashed = 0 AND archived = 0 AND NOT ?2
                 UNION ALL SELECT 3, d.id, {}, NULL, 'Document' FROM documents d WHERE d.trashed = 0 AND NOT ?2
                 UNION ALL SELECT 4, id, title, NULL, 'Artifact' FROM artifacts WHERE archived = 0 AND NOT ?2
                 UNION ALL SELECT 5, id, name, NULL, 'Whiteboard' FROM boards WHERE trashed = 0 AND NOT ?2
             )
             SELECT kind, id, title, reference, reason FROM records
             WHERE instr(lower(title), lower(?1)) > 0 OR instr(lower(reference), lower(?1)) > 0
             ORDER BY kind, lower(reference) IS lower(?1) DESC, lower(title), id
             LIMIT ?3 OFFSET ?4",
            readiness::unresolved_sql("b.status"),
            Status::Todo, Status::InProgress, Status::InReview, crate::documents::HEADING,
        );
        let mut statement = connection.prepare_cached(&sql)?;
        let kinds = [
            TodayRecordKind::Ticket,
            TodayRecordKind::Plan,
            TodayRecordKind::Chat,
            TodayRecordKind::Document,
            TodayRecordKind::Artifact,
            TodayRecordKind::Whiteboard,
        ];
        let items = statement
            .query_map(
                params![query.trim(), tickets_only, limit + 1, offset],
                |row| {
                    let kind: usize = row.get(0)?;
                    let kind = kinds
                        .get(kind)
                        .copied()
                        .ok_or(rusqlite::Error::InvalidQuery)?;
                    Ok(TodayChoice {
                        target: TodayTarget::Record {
                            kind,
                            id: row.get(1)?,
                        },
                        title: row.get(2)?,
                        reference: row.get(3)?,
                        reason: row.get(4)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(page(items, limit))
    }
}

fn page(mut items: Vec<TodayChoice>, limit: u32) -> TodayChoices {
    let has_more = items.len() > limit as usize;
    items.truncate(limit as usize);
    TodayChoices { items, has_more }
}

pub(super) fn available_ticket_sql() -> String {
    format!(
        "AND NOT {}
         AND NOT EXISTS(SELECT 1 FROM dependencies d JOIN tickets b ON b.id = d.blocker_id
                        WHERE d.dependent_id = t.id AND {})
         AND {}
         AND NOT EXISTS(SELECT 1 FROM today_todos x
                        WHERE json_extract(x.payload, '$.target.kind') = 'ticket'
                          AND json_extract(x.payload, '$.target.id') = t.id
                          AND json_extract(x.payload, '$.deleted_at') IS NULL
                          AND json_type(x.payload, '$.delegation') = 'object'
                          AND COALESCE(json_extract(x.payload, '$.delegation.answered'), 0) = 0)",
        crate::source::held_sql("t.id"),
        readiness::unresolved_sql("b.status"),
        idle_ticket_sql("NULL", "NULL", "NULL"),
    )
}

// The expressions are SQL literals or parameters supplied by the caller.
pub(super) fn idle_ticket_sql(own: &str, earlier: &str, collaborator: &str) -> String {
    format!(
        "NOT EXISTS(SELECT 1 FROM automation_runs a
                    WHERE a.ticket_id = t.id AND a.status IN ('queued', 'running'))
         AND NOT EXISTS(SELECT 1 FROM chat_links l
                        JOIN chats c ON c.id = l.chat_id AND c.trashed = 0 AND c.archived = 0
                        JOIN chat_turns turn ON turn.chat_id = c.id AND turn.state = 'active'
                        LEFT JOIN chat_ticket_starts s ON s.chat_id = c.id
                        WHERE l.kind = 'ticket' AND l.target_id = t.id
                          AND c.id IS NOT {own} AND c.id IS NOT {earlier}
                          AND ({collaborator} IS NULL OR s.agent_id IS NULL OR s.agent_id = {collaborator}))
         AND NOT EXISTS(SELECT 1 FROM ticket_work_attempts w
                        LEFT JOIN chat_turns turn ON turn.id = w.turn_id AND turn.state = 'active'
                        LEFT JOIN chat_sub_agent_runs run ON run.id = w.sub_agent_run_id AND run.state = 'running'
                        LEFT JOIN chat_ticket_starts s ON s.chat_id = w.chat_id
                        WHERE w.ticket_id = t.id AND w.state = 'working'
                          AND w.chat_id IS NOT {own} AND w.chat_id IS NOT {earlier}
                          AND ({collaborator} IS NULL OR s.agent_id IS NULL OR s.agent_id = {collaborator})
                          AND (run.id IS NOT NULL OR (w.sub_agent_run_id IS NULL AND turn.id IS NOT NULL)))
         AND NOT EXISTS(SELECT 1 FROM record_origins o
                        WHERE o.ticket_id = t.id AND t.status = 'In progress'
                          AND o.channel = 'command_line' AND o.actor IS NOT NULL
                          AND o.actor COLLATE NOCASE NOT IN ('local-person', 'person')
                          AND julianday(o.created_at) > julianday('now', '-12 hours'))"
    )
}
