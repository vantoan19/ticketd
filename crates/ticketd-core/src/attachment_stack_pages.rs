use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};

use crate::{
    AttachmentBrowseRow, AttachmentBrowseType, Error, LibraryTagFilter, TagCollection, Workspace,
    attachment_current_work::{classified, usage},
    attachment_library::ATTACHMENT_TAGS_COLUMN,
    attachments::ATTACHMENT_COLUMNS,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentStackScope {
    Recent,
    Finished,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentStackPage {
    pub rows: Vec<AttachmentBrowseRow>,
    pub next_offset: Option<u32>,
}

impl Workspace {
    /// Page by files and stack representatives, then return every matching
    /// member of the stacks on the page.
    pub fn attachment_stack_page(
        &self,
        scope: AttachmentStackScope,
        file_type: AttachmentBrowseType,
        limit: u32,
        offset: u32,
        filter: &LibraryTagFilter,
    ) -> Result<AttachmentStackPage, Error> {
        self.prepare_discovery()?;
        let limit = limit.min(100);
        let mut values = vec![
            file_type.key().to_owned().into(),
            limit.into(),
            offset.into(),
        ];
        let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
        let (sources, eligible, day, deferred_labels) = match scope {
            AttachmentStackScope::Recent => (
                format!(
                    "attachment_ids AS MATERIALIZED (
                        SELECT a.id FROM attachments a
                        WHERE a.quarantined = 0 AND a.purge_state = 'retained'
                          AND (?1 = 'all' OR attachment_browse_type(a.original_filename) = ?1){tags}
                     ), {}",
                    crate::attachment_home::home_key_ctes()
                ),
                "SELECT f.id AS attachment_id, h.ticket_id, h.document_id
                 FROM attachment_ids f LEFT JOIN attachment_home_keys h ON h.attachment_id = f.id",
                "date(a.added_at, 'localtime')",
                true,
            ),
            AttachmentStackScope::Finished => (
                classified(&tags),
                "SELECT * FROM classified_work WHERE bucket = 'finished'",
                "NULL",
                false,
            ),
        };
        let usage = usage();
        let sql = if deferred_labels {
            let heading = crate::documents::HEADING;
            let shown = crate::statuses::ref_sql("t");
            format!(
                "WITH {sources}, eligible AS (
                    SELECT w.*, {day} AS stack_day, a.added_at, a.rowid AS added_order,
                           count(*) OVER (PARTITION BY w.ticket_id, w.document_id, {day}) AS stack_size,
                           row_number() OVER (
                               PARTITION BY w.ticket_id, w.document_id, {day}
                               ORDER BY a.added_at DESC, a.rowid DESC
                           ) AS stack_position
                    FROM ({eligible}) w JOIN attachments a ON a.id = w.attachment_id
                 ), candidates AS (
                    SELECT * FROM eligible
                    WHERE stack_position = 1 OR stack_size < 4
                       OR (ticket_id IS NULL AND document_id IS NULL)
                    ORDER BY added_at DESC, added_order DESC LIMIT ?2 + 1 OFFSET ?3
                 ), page AS (
                    SELECT * FROM candidates ORDER BY added_at DESC, added_order DESC LIMIT ?2
                 ), stack_keys AS (
                    SELECT DISTINCT ticket_id, document_id, stack_day
                    FROM page WHERE stack_size >= 4 AND (ticket_id IS NOT NULL OR document_id IS NOT NULL)
                 ), shown AS MATERIALIZED (
                    SELECT e.* FROM eligible e
                    WHERE e.attachment_id IN (SELECT attachment_id FROM page)
                       OR EXISTS (
                            SELECT 1 FROM stack_keys p
                            WHERE e.ticket_id IS p.ticket_id AND e.document_id IS p.document_id
                              AND e.stack_day IS p.stack_day
                        )
                 ), {usage}
                 SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN},
                        w.attachment_id, w.ticket_id, w.document_id, t.reference,
                        CASE WHEN w.ticket_id IS NOT NULL OR w.document_id IS NOT NULL
                             THEN coalesce(t.title, {heading}) END AS title,
                        t.status, {shown} AS project_status, p.id AS plan_id, p.name AS plan_name, p.archived AS plan_archived,
                        coalesce(p.spec_document_id = d.id, 0) AS spec,
                        o.last_opened_at, pdf.pages AS pdf_pages,
                        coalesce(u.used_in, 0) AS used_in,
                        (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                        (SELECT count(*) FROM candidates) > ?2 AS has_more
                 FROM shown w JOIN attachments a ON a.id = w.attachment_id
                 LEFT JOIN tickets t ON t.id = w.ticket_id
                 LEFT JOIN documents d ON d.id = w.document_id
                 LEFT JOIN plans p ON p.id = coalesce(t.plan_id, (
                     SELECT id FROM (
                         SELECT dp.id, dp.archived, coalesce(dp.spec_document_id = d.id, 0) AS spec, dp.name
                         FROM plan_documents pd JOIN plans dp ON dp.id = pd.plan_id
                         WHERE pd.document_id = d.id
                     )
                     ORDER BY archived, spec DESC, name, id LIMIT 1
                 ))
                 LEFT JOIN usage_counts u ON u.attachment_id = a.id
                 LEFT JOIN attachment_opens o ON o.attachment_id = a.id
                 LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
                 ORDER BY w.added_at DESC, w.added_order DESC"
            )
        } else {
            format!(
                "WITH {sources}, eligible AS (
                    SELECT w.*, {day} AS stack_day, a.added_at, a.rowid AS added_order,
                           count(*) OVER (PARTITION BY w.ticket_id, w.document_id, {day}) AS stack_size,
                           row_number() OVER (
                               PARTITION BY w.ticket_id, w.document_id, {day}
                               ORDER BY a.added_at DESC, a.rowid DESC
                           ) AS stack_position
                    FROM ({eligible}) w JOIN attachments a ON a.id = w.attachment_id
                 ), candidates AS (
                    SELECT * FROM eligible
                    WHERE stack_position = 1 OR stack_size < 4
                       OR (ticket_id IS NULL AND document_id IS NULL)
                    ORDER BY added_at DESC, added_order DESC LIMIT ?2 + 1 OFFSET ?3
                 ), page AS (
                    SELECT * FROM candidates ORDER BY added_at DESC, added_order DESC LIMIT ?2
                 ), stack_keys AS (
                    SELECT DISTINCT ticket_id, document_id, stack_day
                    FROM page WHERE stack_size >= 4 AND (ticket_id IS NOT NULL OR document_id IS NOT NULL)
                 ), shown AS MATERIALIZED (
                    SELECT e.* FROM eligible e
                    WHERE e.attachment_id IN (SELECT attachment_id FROM page)
                       OR EXISTS (
                            SELECT 1 FROM stack_keys p
                            WHERE e.ticket_id IS p.ticket_id AND e.document_id IS p.document_id
                              AND e.stack_day IS p.stack_day
                        )
                 ), {usage}
                 SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN},
                        w.*, o.last_opened_at, pdf.pages AS pdf_pages,
                        coalesce(u.used_in, 0) AS used_in,
                        (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                        (SELECT count(*) FROM candidates) > ?2 AS has_more
                 FROM shown w JOIN attachments a ON a.id = w.attachment_id
                 LEFT JOIN usage_counts u ON u.attachment_id = a.id
                 LEFT JOIN attachment_opens o ON o.attachment_id = a.id
                 LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
                 ORDER BY w.added_at DESC, w.added_order DESC"
            )
        };
        let mut statement = self.connection.prepare_cached(&sql)?;
        let mut read = statement.query(params_from_iter(values))?;
        let mut page = AttachmentStackPage {
            rows: Vec::new(),
            next_offset: None,
        };
        while let Some(row) = read.next()? {
            if page.rows.is_empty() && row.get("has_more")? {
                page.next_offset = Some(offset.saturating_add(limit));
            }
            page.rows.push(Self::browse_row(row)?);
        }
        Ok(page)
    }
}
