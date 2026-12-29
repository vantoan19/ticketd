use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, Row, types::Type};
use serde::{Deserialize, Serialize};

use crate::{Error, Status, Workspace, documents::HEADING};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentHomePlan {
    pub id: String,
    pub name: String,
    pub archived: bool,
}

/// The live ticket or Document where a file belongs in Files.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AttachmentHome {
    Ticket {
        id: String,
        reference: String,
        title: String,
        status: Status,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_status: Option<crate::ProjectStatusRef>,
        plan: Option<AttachmentHomePlan>,
    },
    Document {
        id: String,
        title: String,
        plan: Option<AttachmentHomePlan>,
        spec: bool,
    },
}

impl Workspace {
    /// Owner labels for a page of file candidates. Prefer the established Ticket home,
    /// then a live direct Plan and the Document home.
    pub fn attachment_owner_labels(&self, ids: &[&str]) -> Result<BTreeMap<String, String>, Error> {
        let ids = serde_json::to_string(ids)?;
        let homes = home_ctes();
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH attachment_ids(id) AS MATERIALIZED (SELECT DISTINCT value FROM json_each(?1)), {homes}
             SELECT f.id, COALESCE(h.reference,
                 (SELECT p.name FROM plan_attachments pa JOIN plans p ON p.id = pa.plan_id
                  WHERE pa.attachment_id = f.id AND p.archived = 0
                  ORDER BY pa.rowid LIMIT 1),
                 h.title) AS owner_label
             FROM attachment_ids f LEFT JOIN attachment_homes h ON h.attachment_id = f.id
             WHERE owner_label IS NOT NULL"
        ))?;
        Ok(statement
            .query_map([&ids], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?)
    }

    /// The live home of a file, if any. For cleanup eligibility, use
    /// [`attachment_usage`](Self::attachment_usage).
    pub fn attachment_home(&self, id: &str) -> Result<Option<AttachmentHome>, Error> {
        Ok(self
            .connection
            .prepare_cached(attachment_home_sql())?
            .query_row([id], home_from_row)
            .optional()?)
    }
}

fn attachment_home_sql() -> &'static str {
    static SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SQL.get_or_init(|| {
        let homes = home_ctes();
        format!("WITH attachment_ids(id) AS (SELECT ?1), {homes} SELECT * FROM attachment_homes")
    })
}

/// One home per used attachment in the caller's `attachment_ids(id)` CTE.
/// The winning reference is retained alongside its home for ordering files within a home.
/// Reference rowids preserve addition order even when a reference has no recorded date.
/// The cross joins start from the caller's files: SQLite would rather walk every Ticket.
pub(crate) fn home_key_ctes() -> &'static str {
    "home_embeds AS MATERIALIZED (
         SELECT a.attachment_id, a.source_id, a.uri, a.rowid AS reference_order
         FROM attachment_ids f CROSS JOIN embedded_attachments a ON a.attachment_id = f.id
     ), home_embed_resolved AS MATERIALIZED (
         SELECT a.attachment_id, a.source_id, a.uri, a.reference_order,
                t.id AS direct_ticket_id,
                n.ticket_id AS activity_ticket_id, n.rowid AS activity_order,
                d.id AS doc_id,
                (COALESCE(d.originating_activity_id, d.originating_plan_update_id) IS NULL OR d.kept = 1) AS doc_kept
         FROM home_embeds a
         LEFT JOIN tickets t ON t.id = a.source_id AND t.trashed = 0
         LEFT JOIN activities n ON n.id = a.source_id
         LEFT JOIN documents d ON d.id = a.source_id AND d.trashed = 0
     ), home_candidates AS (
         SELECT a.attachment_id, t.id AS ticket_id, NULL AS document_id, 0 AS priority,
                a.rowid AS reference_order, 0 AS source_order, t.id AS source_id, NULL AS source_uri
         FROM attachment_ids f
         CROSS JOIN ticket_attachments a ON a.attachment_id = f.id
         CROSS JOIN tickets t ON t.id = a.ticket_id AND t.trashed = 0
         UNION ALL
         SELECT a.attachment_id, a.direct_ticket_id, NULL, 1, a.reference_order, 0, a.source_id, a.uri
         FROM home_embed_resolved a WHERE a.direct_ticket_id IS NOT NULL
         UNION ALL
         SELECT a.attachment_id, t.id, NULL, 2, a.reference_order, a.activity_order, a.source_id, a.uri
         FROM home_embed_resolved a
         CROSS JOIN tickets t ON t.id = a.activity_ticket_id AND t.trashed = 0
         WHERE a.activity_ticket_id IS NOT NULL
         UNION ALL
         SELECT a.attachment_id, t.id, NULL, 2, a.reference_order, n.rowid, a.source_id, a.uri
         FROM home_embed_resolved a
         CROSS JOIN activities n ON n.supporting_document_id = a.doc_id
         CROSS JOIN tickets t ON t.id = n.ticket_id AND t.trashed = 0
         WHERE a.doc_id IS NOT NULL
         UNION ALL
         SELECT a.attachment_id, NULL, a.doc_id, 3, a.reference_order, 0, a.source_id, a.uri
         FROM home_embed_resolved a
         WHERE a.doc_id IS NOT NULL AND a.doc_kept = 1
     ), ranked_attachment_homes AS (
         SELECT *, row_number() OVER (
             PARTITION BY attachment_id ORDER BY priority, reference_order, source_order
         ) AS rank
         FROM home_candidates
     ), attachment_home_keys AS (
         SELECT attachment_id, ticket_id, document_id, priority, reference_order, source_order, source_id, source_uri
         FROM ranked_attachment_homes WHERE rank = 1
     )"
}

pub(crate) fn home_ctes() -> String {
    let keys = home_key_ctes();
    let shown = crate::statuses::ref_sql("t");
    format!(
        "{keys}, attachment_homes AS MATERIALIZED (
             SELECT h.attachment_id, h.ticket_id, h.document_id, t.reference,
                    coalesce(t.title, {HEADING}) AS title, t.status, {shown} AS project_status,
                    p.id AS plan_id, p.name AS plan_name, p.archived AS plan_archived,
                    coalesce(p.spec_document_id = d.id, 0) AS spec,
                    h.priority, h.reference_order, h.source_order, h.source_id, h.source_uri
             FROM attachment_home_keys h
             LEFT JOIN tickets t ON t.id = h.ticket_id
             LEFT JOIN documents d ON d.id = h.document_id
             LEFT JOIN plans p ON p.id = coalesce(t.plan_id, (
                 SELECT id FROM (
                     SELECT dp.id, dp.archived, coalesce(dp.spec_document_id = d.id, 0) AS spec, dp.name
                     FROM plan_documents pd JOIN plans dp ON dp.id = pd.plan_id
                     WHERE pd.document_id = d.id
                 )
                 ORDER BY archived, spec DESC, name, id LIMIT 1
             ))
         )"
    )
}

pub(crate) fn home_from_row(row: &Row<'_>) -> rusqlite::Result<AttachmentHome> {
    let plan = match row.get("plan_id")? {
        Some(id) => Some(AttachmentHomePlan {
            id,
            name: row.get("plan_name")?,
            archived: row.get("plan_archived")?,
        }),
        None => None,
    };
    let title = row.get("title")?;
    if let Some(id) = row.get("ticket_id")? {
        let status_index = row.as_ref().column_index("status")?;
        let status = row
            .get::<_, String>(status_index)?
            .parse()
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(status_index, Type::Text, Box::new(error))
            })?;
        Ok(AttachmentHome::Ticket {
            id,
            reference: row.get("reference")?,
            title,
            status,
            project_status: row.get("project_status")?,
            plan,
        })
    } else {
        Ok(AttachmentHome::Document {
            id: row.get("document_id")?,
            title,
            plan,
            spec: row.get("spec")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_home_starts_from_file_index_without_scanning_tickets_or_documents() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let sql = format!("EXPLAIN QUERY PLAN {}", attachment_home_sql());
        let steps = workspace
            .connection
            .prepare(&sql)
            .unwrap()
            .query_map(["any-file-id"], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let forbidden = [
            "SCAN tickets",
            "SCAN documents",
            "SCAN activities",
            "SCAN t ",
            "SCAN d ",
            "SCAN n ",
            "tickets_recent",
            "tickets_trashed_status",
        ];
        assert!(
            steps.iter().any(|step| step.contains(
                "SEARCH a USING INDEX embedded_attachments_by_attachment (attachment_id=?)"
            )),
            "expected attachment_home to look up embedded_attachments by attachment_id:\n{}",
            steps.join("\n")
        );
        assert!(
            !steps
                .iter()
                .any(|step| forbidden.iter().any(|needle| step.contains(needle))),
            "expected attachment_home to start from home_embeds/index instead of scanning tickets or documents:\n{}",
            steps.join("\n")
        );
    }
}
