//! Files of Current work, Finished work, Unused, and the ordered files of one home.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::{
    Attachment, AttachmentFamily, AttachmentHome, AttachmentHomePlan, Error, Workspace,
    attachment_home::{home_ctes, home_from_row},
    attachments::{ATTACHMENT_COLUMNS, attachment_row},
    document_links::DOCUMENT_MENTIONS,
    documents::OPEN_TICKET_STATUSES,
    embedded_attachments::destinations_in_order,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentBrowseRow {
    pub attachment: Attachment,
    pub family: AttachmentFamily,
    pub home: Option<AttachmentHome>,
    pub used_in: u32,
    pub legacy_drafts_pending: bool,
    pub opened: bool,
    pub last_opened_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentWorkGroup {
    pub plan: Option<AttachmentHomePlan>,
    pub files: Vec<AttachmentBrowseRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentCurrentWork {
    pub groups: Vec<AttachmentWorkGroup>,
    pub current: u32,
    pub finished: u32,
    pub unused: u32,
    pub unused_size_bytes: u64,
}

pub(crate) fn migrate_attachment_opens(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE attachment_opens (
             attachment_id TEXT PRIMARY KEY NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
             last_opened_at TEXT NOT NULL
         );",
    )?;
    Ok(())
}

impl Workspace {
    /// Record a file shown on this computer and return the time of this visit.
    /// Stills and reads ahead use the preview reads without calling this method.
    pub fn record_attachment_open(&self, workspace: &str, id: &str) -> Result<String, Error> {
        self.connection
            .query_row(
                "INSERT INTO attachment_opens (attachment_id, last_opened_at)
                 SELECT a.id, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 FROM attachments a JOIN attachment_workspace w ON w.singleton = 1
                 WHERE a.id = ?1 AND w.id = ?2 AND a.purge_state = 'retained'
                 ON CONFLICT(attachment_id) DO UPDATE SET last_opened_at = excluded.last_opened_at
                 RETURNING last_opened_at",
                params![id, workspace],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| {
                Error::Attachment("this file is no longer available in this workspace".into())
            })
    }

    /// Files classified by their live home, with Current work grouped by Plan.
    /// Counts and rows come from the same snapshot without inspecting stored bytes.
    pub fn current_work_attachments(&self) -> Result<AttachmentCurrentWork, Error> {
        let classified = classified();
        let usage = usage();
        let mut statement = self.connection.prepare(&format!(
            "WITH {classified}, totals AS (
                SELECT count(*) FILTER (WHERE bucket = 'current') AS current_count,
                       count(*) FILTER (WHERE bucket = 'finished') AS finished_count,
                       count(*) FILTER (WHERE bucket = 'unused') AS unused_count,
                       coalesce(sum(a.size_bytes) FILTER (WHERE bucket = 'unused'), 0) AS unused_size
                FROM classified_work w JOIN attachments a ON a.id = w.attachment_id
             ), shown AS (
                SELECT w.*,
                       row_number() OVER (PARTITION BY w.priority, w.source_id ORDER BY w.attachment_id) AS source_row
                FROM classified_work w WHERE bucket = 'current'
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, w.*, o.last_opened_at,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                    totals.*,
                    {ORDER_COLUMNS}
             FROM totals LEFT JOIN shown w ON 1
             LEFT JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             {ORDER_JOINS}"
        ))?;
        let mut rows = statement.query([])?;
        let mut work = AttachmentCurrentWork {
            groups: Vec::new(),
            current: 0,
            finished: 0,
            unused: 0,
            unused_size_bytes: 0,
        };
        let mut current = Vec::new();
        let mut source_positions = HashMap::new();
        while let Some(row) = rows.next()? {
            work.current = row.get("current_count")?;
            work.finished = row.get("finished_count")?;
            work.unused = row.get("unused_count")?;
            work.unused_size_bytes = row.get("unused_size")?;
            if work.current == 0 {
                break;
            }
            current.push(OrderedFile::read(row, &mut source_positions)?);
        }
        work.groups = group_work(current, &source_positions);
        Ok(work)
    }

    /// The complete set in the file's live home, in the order that home shows.
    /// An unused file has no set. This is a metadata read and works independently
    /// of the list's view, filters, and paging.
    pub fn attachment_home_set(&self, id: &str) -> Result<Vec<AttachmentBrowseRow>, Error> {
        let homes = home_ctes();
        let usage = usage();
        let mut statement = self.connection.prepare(&format!(
            "WITH attachment_ids AS (
                SELECT id FROM attachments WHERE quarantined = 0 AND purge_state = 'retained'
             ), {homes}, selected_home AS (
                SELECT ticket_id, document_id FROM attachment_homes WHERE attachment_id = ?1
             ), shown AS (
                SELECT w.*,
                       row_number() OVER (PARTITION BY w.priority, w.source_id ORDER BY w.attachment_id) AS source_row
                FROM attachment_homes w JOIN selected_home h
                  ON w.ticket_id IS h.ticket_id AND w.document_id IS h.document_id
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, w.*, o.last_opened_at,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                    {ORDER_COLUMNS}
             FROM shown w JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             {ORDER_JOINS}"
        ))?;
        let mut rows = statement.query([id])?;
        let mut files = Vec::new();
        let mut positions = HashMap::new();
        while let Some(row) = rows.next()? {
            files.push(OrderedFile::read(row, &mut positions)?);
        }
        sort_home(&mut files, &positions);
        Ok(files.into_iter().map(|file| file.row).collect())
    }

    pub fn finished_attachments_page(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.attachment_work_page("finished", limit, offset)
    }

    pub fn unused_attachments_page(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.attachment_work_page("unused", limit, offset)
    }

    fn attachment_work_page(
        &self,
        bucket: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        let classified = classified();
        let usage = usage();
        let mut statement = self.connection.prepare(&format!(
            "WITH {classified}, shown AS (
                SELECT w.*
                FROM classified_work w JOIN attachments a ON a.id = w.attachment_id
                WHERE bucket = ?1 ORDER BY a.added_at DESC, a.rowid DESC LIMIT ?2 OFFSET ?3
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, w.*, o.last_opened_at,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending
             FROM shown w JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             ORDER BY a.added_at DESC, a.rowid DESC"
        ))?;
        Ok(statement
            .query_map(params![bucket, limit.min(100), offset], browse_row)?
            .collect::<Result<_, _>>()?)
    }
}

// Include a Markdown source once even when it contains dozens of files.
const ORDER_COLUMNS: &str = "a.rowid AS added_order,
    CASE WHEN w.source_row = 1 AND w.priority > 0 THEN
        coalesce(d.body, n.brief, t.body)
    END AS source_markdown";
const ORDER_JOINS: &str = "LEFT JOIN documents d ON d.id = w.source_id AND w.priority IN (2, 3)
    LEFT JOIN activities n ON n.id = w.source_id AND w.priority = 2
    LEFT JOIN tickets t ON t.id = w.source_id AND w.priority = 1";

fn classified() -> String {
    let homes = home_ctes();
    format!(
        "attachment_ids AS (
             SELECT id FROM attachments WHERE quarantined = 0 AND purge_state = 'retained'
         ), {homes}, open_ticket_documents AS (
             SELECT DISTINCT m.target_id
             FROM {DOCUMENT_MENTIONS} m JOIN tickets t ON t.id = m.source_id
             WHERE t.trashed = 0 AND t.status IN ({OPEN_TICKET_STATUSES})
         ), classified_work AS (
             SELECT f.id AS attachment_id, h.ticket_id, h.document_id, h.reference, h.title, h.status,
                    h.plan_id, h.plan_name, h.plan_archived, h.spec,
                    h.priority, h.source_order, h.reference_order, h.source_id, h.source_uri,
                    CASE WHEN h.attachment_id IS NULL THEN 'unused'
                         WHEN h.plan_archived = 0 OR h.status IN ({OPEN_TICKET_STATUSES})
                              OR o.target_id IS NOT NULL THEN 'current'
                         ELSE 'finished'
                    END AS bucket
             FROM attachment_ids f LEFT JOIN attachment_homes h ON h.attachment_id = f.id
             LEFT JOIN open_ticket_documents o ON o.target_id = h.document_id
         )"
    )
}

pub(crate) fn usage() -> String {
    format!(
        "{}, usage_counts AS (
             SELECT attachment_id, count(*) AS used_in FROM attachment_protections GROUP BY attachment_id
         )",
        crate::attachment_retention::protection_cte("shown")
    )
}

pub(crate) fn browse_row(row: &Row<'_>) -> rusqlite::Result<AttachmentBrowseRow> {
    let has_home = row.get::<_, Option<String>>("ticket_id")?.is_some()
        || row.get::<_, Option<String>>("document_id")?.is_some();
    let attachment = attachment_row(row)?;
    let last_opened_at: Option<String> = row.get("last_opened_at")?;
    Ok(AttachmentBrowseRow {
        family: attachment.family(),
        attachment,
        home: has_home.then(|| home_from_row(row)).transpose()?,
        used_in: row.get("used_in")?,
        legacy_drafts_pending: row.get("legacy_drafts_pending")?,
        opened: last_opened_at.is_some(),
        last_opened_at,
    })
}

struct OrderedFile {
    row: AttachmentBrowseRow,
    added_order: i64,
    priority: u8,
    source_order: i64,
    reference_order: i64,
    source_id: String,
    source_uri: Option<String>,
}

impl OrderedFile {
    fn read(row: &Row<'_>, source_positions: &mut SourcePositions) -> rusqlite::Result<Self> {
        let source_id: String = row.get("source_id")?;
        if let Some(markdown) = row.get::<_, Option<String>>("source_markdown")? {
            let mut positions = HashMap::new();
            for (index, uri) in destinations_in_order(&markdown).enumerate() {
                positions.entry(uri).or_insert(index);
            }
            source_positions.insert(source_id.clone(), positions);
        }
        Ok(Self {
            row: browse_row(row)?,
            added_order: row.get("added_order")?,
            priority: row.get("priority")?,
            source_order: row.get("source_order")?,
            reference_order: row.get("reference_order")?,
            source_id,
            source_uri: row.get("source_uri")?,
        })
    }

    fn newest(&self) -> (Option<&str>, i64) {
        (self.row.attachment.added_at.as_deref(), self.added_order)
    }

    fn home(&self) -> Option<(&str, Option<&AttachmentHomePlan>)> {
        match self.row.home.as_ref()? {
            AttachmentHome::Ticket { id, plan, .. } | AttachmentHome::Document { id, plan, .. } => {
                Some((id, plan.as_ref()))
            }
        }
    }
}

type SourcePositions = HashMap<String, HashMap<String, usize>>;

fn sort_home(files: &mut [OrderedFile], positions: &SourcePositions) {
    files.sort_by(|left, right| {
        let markdown_position = |file: &OrderedFile| {
            file.source_uri.as_ref().and_then(|uri| {
                positions
                    .get(&file.source_id)
                    .and_then(|source| source.get(uri))
                    .copied()
            })
        };
        left.priority
            .cmp(&right.priority)
            .then_with(|| left.source_order.cmp(&right.source_order))
            .then_with(|| left.source_id.cmp(&right.source_id))
            .then_with(|| markdown_position(left).cmp(&markdown_position(right)))
            .then_with(|| left.added_order.cmp(&right.added_order))
            .then_with(|| left.reference_order.cmp(&right.reference_order))
    });
}

fn group_work(rows: Vec<OrderedFile>, positions: &SourcePositions) -> Vec<AttachmentWorkGroup> {
    let mut homes = HashMap::<String, Vec<OrderedFile>>::new();
    for file in rows {
        if let Some((id, _)) = file.home() {
            homes.entry(id.into()).or_default().push(file);
        }
    }
    let mut groups = HashMap::<Option<String>, Vec<Vec<OrderedFile>>>::new();
    for (_, mut files) in homes {
        let Some((_, plan)) = files.first().and_then(OrderedFile::home) else {
            continue;
        };
        let key = plan.map(|plan| plan.id.clone());
        sort_home(&mut files, positions);
        groups.entry(key).or_default().push(files);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    for (_, homes) in &mut groups {
        homes.sort_by(|left, right| {
            let newest_left = left.iter().map(OrderedFile::newest).max();
            let newest_right = right.iter().map(OrderedFile::newest).max();
            newest_right.cmp(&newest_left)
        });
    }
    groups.sort_by(|(left_key, left), (right_key, right)| {
        let newest_left = left
            .first()
            .into_iter()
            .flatten()
            .map(OrderedFile::newest)
            .max();
        let newest_right = right
            .first()
            .into_iter()
            .flatten()
            .map(OrderedFile::newest)
            .max();
        left_key
            .is_none()
            .cmp(&right_key.is_none())
            .then_with(|| newest_right.cmp(&newest_left))
    });
    groups
        .into_iter()
        .map(|(_, homes)| AttachmentWorkGroup {
            plan: homes
                .first()
                .and_then(|home| home.first())
                .and_then(OrderedFile::home)
                .and_then(|(_, plan)| plan.cloned()),
            files: homes.into_iter().flatten().map(|file| file.row).collect(),
        })
        .collect()
}
