//! Files of Current work, Finished work, Unused, and the ordered files of one home.

use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "attachment_opens",
        "device-local file viewing history",
        Unchanged,
    ),
    Table::omitted(
        "attachment_pdf_pages",
        "page counts derived from local PDF previews",
        Moves,
    ),
]);

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use rusqlite::{OptionalExtension, Row, Transaction, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{
    Attachment, AttachmentBrowseType, AttachmentFamily, AttachmentHome, AttachmentHomePlan,
    AttachmentKind, AttachmentState, Error, LibraryTagFilter, Status, TagCollection, Workspace,
    attachment_home::{home_ctes, home_from_row},
    attachment_library::{
        ATTACHMENT_IS_UNUSED, ATTACHMENT_IS_USED, ATTACHMENT_TAGS_COLUMN, attachment_tags_from_row,
    },
    attachments::{ATTACHMENT_COLUMNS, attachment_row},
    document_links::document_linked_tickets_from,
    documents::OPEN_TICKET_STATUSES,
    embedded_attachments::destinations_in_order,
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentBrowseRow {
    pub attachment: Attachment,
    #[serde(default)]
    pub tags: Vec<String>,
    pub family: AttachmentFamily,
    pub pdf_pages: Option<u32>,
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

/// Current work for the navigator. A folded stack carries its three stills
/// in `files` and enough metadata to keep its count, order and unread state.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct AttachmentCurrentWorkNavigator {
    pub groups: Vec<AttachmentNavigatorGroup>,
    pub current: u32,
    pub finished: u32,
    pub unused: u32,
    pub unused_size_bytes: u64,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct AttachmentNavigatorGroup {
    pub plan: Option<AttachmentHomePlan>,
    pub files: Vec<AttachmentBrowseRow>,
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(as = "Option<Vec<AttachmentCurrentStack>>", optional)
    )]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<AttachmentCurrentStack>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folded_count: Option<u32>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct AttachmentCurrentStack {
    pub source: AttachmentHome,
    pub members: Vec<AttachmentStackMember>,
    pub newest: Option<String>,
    pub has_tags: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct AttachmentStackMember {
    pub id: String,
    pub unread: bool,
    pub local: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AttachmentFilesSearch {
    pub names: Vec<AttachmentBrowseRow>,
    pub homes: Vec<AttachmentSearchStack>,
    pub names_count: u32,
    pub work_count: u32,
}

/// The selected home or Plan, independent of any file that opened its contact sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum AttachmentContactSheetSource {
    Ticket(String),
    Document(String),
    Plan(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentSearchStack {
    pub source: AttachmentSearchSource,
    pub files: Vec<AttachmentBrowseRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AttachmentSearchSource {
    Ticket {
        id: String,
        reference: String,
        title: String,
        status: Status,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_status: Option<crate::ProjectStatusRef>,
        plan: Option<AttachmentHomePlan>,
    },
    Plan {
        id: String,
        title: String,
    },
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

pub(crate) fn migrate_attachment_pdf_pages(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE attachment_pdf_pages (
             attachment_id TEXT PRIMARY KEY NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
             pages INTEGER NOT NULL CHECK (pages > 0)
         );",
    )?;
    crate::change_token::track(tx, "attachment_pdf_pages")
}

impl Workspace {
    /// Record a file shown on this computer and return the time of this visit.
    /// Stills and reads ahead use the preview reads without calling this method.
    pub fn record_attachment_open(&mut self, workspace: &str, id: &str) -> Result<String, Error> {
        self.connection
            .prepare_cached(
                "INSERT INTO attachment_opens (attachment_id, last_opened_at)
                 SELECT a.id, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 FROM attachments a JOIN attachment_workspace w ON w.singleton = 1
                 WHERE a.id = ?1 AND w.id = ?2 AND a.purge_state = 'retained'
                 ON CONFLICT(attachment_id) DO UPDATE SET last_opened_at = excluded.last_opened_at
                 RETURNING last_opened_at",
            )?
            .query_row(params![id, workspace], |row| row.get(0))
            .optional()?
            .ok_or_else(|| {
                Error::Attachment("this file is no longer available in this workspace".into())
            })
    }

    /// Remember a count from a successful local PDF preview. Snapshot identifiers
    /// are immutable, so subsequent previews need not write the measurement again.
    pub fn record_attachment_pdf_pages(
        &mut self,
        workspace: &str,
        id: &str,
        pages: u32,
    ) -> Result<(), Error> {
        if pages == 0 {
            return Err(Error::Attachment(
                "a PDF must have at least one page".into(),
            ));
        }
        self.connection
            .prepare_cached(
                "INSERT INTO attachment_pdf_pages (attachment_id, pages)
                 SELECT a.id, ?3 FROM attachments a JOIN attachment_workspace w ON w.singleton = 1
                 WHERE a.id = ?1 AND w.id = ?2 AND a.purge_state = 'retained'
                   AND a.kind = 'local_snapshot' AND attachment_browse_type(a.original_filename) = 'pdfs'
                 ON CONFLICT(attachment_id) DO NOTHING",
            )?
            .execute(params![id, workspace, pages])?;
        Ok(())
    }

    /// Files classified by their live home, with Current work grouped by Plan.
    /// Counts and rows come from the same read without reading the stored bytes.
    pub fn current_work_attachments(&self) -> Result<AttachmentCurrentWork, Error> {
        self.current_work_attachments_of_type(AttachmentBrowseType::All)
    }

    pub fn current_work_attachments_of_type(
        &self,
        file_type: AttachmentBrowseType,
    ) -> Result<AttachmentCurrentWork, Error> {
        self.current_work_attachments_filtered(file_type, &LibraryTagFilter::default())
    }

    pub fn current_work_attachments_filtered(
        &self,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
    ) -> Result<AttachmentCurrentWork, Error> {
        self.read_current_work(file_type, filter, &mut CurrentWorkFolds::default())
    }

    /// Send ordinary rows and stack stills in the same order as Current work.
    /// Tag grouping renders individual rows, so it requests the complete view.
    pub fn current_work_attachment_navigator(
        &self,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
        include_stack_members: bool,
    ) -> Result<AttachmentCurrentWorkNavigator, Error> {
        self.current_work_attachment_navigator_with_folds(
            file_type,
            filter,
            include_stack_members,
            &[],
        )
    }

    /// Folded Plan groups and Open tickets (`None`) return their header count only.
    pub fn current_work_attachment_navigator_with_folds(
        &self,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
        include_stack_members: bool,
        folded_groups: &[Option<String>],
    ) -> Result<AttachmentCurrentWorkNavigator, Error> {
        let mut folds = CurrentWorkFolds {
            closed: if include_stack_members {
                HashSet::new()
            } else {
                folded_groups.iter().map(Option::as_deref).collect()
            },
            ..Default::default()
        };
        let work = self.read_current_work(file_type, filter, &mut folds)?;
        let mut groups: Vec<_> = work
            .groups
            .into_iter()
            .map(|group| {
                if include_stack_members {
                    AttachmentNavigatorGroup {
                        plan: group.plan,
                        files: group.files,
                        stacks: Vec::new(),
                        folded_count: None,
                    }
                } else {
                    Self::compact_work_group(group)
                }
            })
            .collect();
        folds.merge_into(&mut groups);
        Ok(AttachmentCurrentWorkNavigator {
            groups,
            current: work.current,
            finished: work.finished,
            unused: work.unused,
            unused_size_bytes: work.unused_size_bytes,
        })
    }

    fn compact_work_group(group: AttachmentWorkGroup) -> AttachmentNavigatorGroup {
        let mut files = Vec::new();
        let mut stacks = Vec::new();
        for home in group.files.chunk_by(|left, right| left.home == right.home) {
            if let Some(source) = home[0].home.as_ref().filter(|_| home.len() >= 4) {
                stacks.push(AttachmentCurrentStack {
                    source: source.clone(),
                    members: home
                        .iter()
                        .map(|row| AttachmentStackMember {
                            id: row.attachment.id.clone(),
                            unread: !row.opened,
                            local: row.attachment.kind == AttachmentKind::LocalSnapshot,
                        })
                        .collect(),
                    newest: home
                        .iter()
                        .filter_map(|row| row.attachment.added_at.as_ref())
                        .max()
                        .cloned(),
                    has_tags: home.iter().any(|row| !row.tags.is_empty()),
                });
                // Keep the same image-first stills as the other Files views.
                let thumbnails = home
                    .iter()
                    .filter(|row| row.family == AttachmentFamily::Image)
                    .chain(
                        home.iter()
                            .filter(|row| row.family != AttachmentFamily::Image),
                    )
                    .take(3);
                files.extend(thumbnails.cloned());
            } else {
                files.extend(home.iter().cloned());
            }
        }
        AttachmentNavigatorGroup {
            plan: group.plan,
            files,
            stacks,
            folded_count: None,
        }
    }

    fn read_current_work(
        &self,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
        folds: &mut CurrentWorkFolds<'_>,
    ) -> Result<AttachmentCurrentWork, Error> {
        self.prepare_discovery()?;
        let mut values = vec![file_type.key().to_owned().into()];
        let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
        let classified = classified(&tags);
        let usage = usage();
        let heading = crate::documents::HEADING;
        let shown_status = crate::statuses::ref_sql("t");
        let mut work = AttachmentCurrentWork {
            groups: Vec::new(),
            current: 0,
            finished: 0,
            unused: 0,
            unused_size_bytes: 0,
        };
        let mut current = Vec::new();
        let mut source_positions = HashMap::new();
        if folds.closed.is_empty() {
            let mut statement = self.connection.prepare_cached(&format!(
                "WITH {classified}, totals AS (
                    SELECT count(*) FILTER (WHERE bucket = 'current') AS current_count,
                           count(*) FILTER (WHERE bucket = 'finished') AS finished_count,
                           count(*) FILTER (WHERE bucket = 'unused') AS unused_count,
                           coalesce(sum(a.size_bytes) FILTER (WHERE bucket = 'unused'), 0) AS unused_size
                    FROM classified_work w JOIN attachments a ON a.id = w.attachment_id
                 ), shown AS MATERIALIZED (
                    SELECT w.*,
                           row_number() OVER (PARTITION BY w.priority, w.source_id ORDER BY w.attachment_id) AS source_row,
                           count(*) OVER (PARTITION BY w.priority, w.source_id) AS source_count
                    FROM classified_work w WHERE bucket = 'current'
                 ), {usage}
                 SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN},
                        w.attachment_id, w.ticket_id, w.document_id, t.reference,
                        CASE WHEN w.ticket_id IS NOT NULL OR w.document_id IS NOT NULL
                             THEN coalesce(t.title, {heading}) END AS title,
                        t.status, {shown_status} AS project_status,
                        p.id AS plan_id, p.name AS plan_name, p.archived AS plan_archived,
                        coalesce(p.spec_document_id = d.id, 0) AS spec,
                        w.priority, w.source_order, w.reference_order, w.source_id, w.source_uri,
                        o.last_opened_at, pdf.pages AS pdf_pages,
                        coalesce(u.used_in, 0) AS used_in,
                        (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                        totals.*,
                        {ORDER_COLUMNS}
                 FROM totals LEFT JOIN shown w ON 1
                 LEFT JOIN attachments a ON a.id = w.attachment_id
                 LEFT JOIN tickets t ON t.id = w.ticket_id
                 LEFT JOIN documents d ON d.id = w.document_id
                 LEFT JOIN plans p ON p.id = w.plan_id
                 LEFT JOIN usage_counts u ON u.attachment_id = a.id
                 LEFT JOIN attachment_opens o ON o.attachment_id = a.id
                 LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
                 {ORDER_JOINS}"
            ))?;
            let mut rows = statement.query(params_from_iter(values))?;
            while let Some(row) = rows.next()? {
                work.current = row.get("current_count")?;
                work.finished = row.get("finished_count")?;
                work.unused = row.get("unused_count")?;
                work.unused_size_bytes = row.get("unused_size")?;
                if work.current == 0 {
                    break;
                }
                current.push(OrderedFile::read(
                    Self::browse_row(row)?,
                    row,
                    &mut source_positions,
                )?);
            }
        } else {
            let fold_none = folds.closed.contains(&None);
            let mut folded_plan_ids: Vec<&str> = folds.closed.iter().filter_map(|id| *id).collect();
            folded_plan_ids.sort_unstable();
            let fold_none_param = values.len() + 1;
            values.push(fold_none.into());
            let fold_plans_param = values.len() + 1;
            values.push(serde_json::to_string(&folded_plan_ids)?.into());
            let mut statement = self.connection.prepare_cached(&format!(
                "WITH {classified}, folded_plans(id) AS MATERIALIZED (
                    SELECT value FROM json_each(?{fold_plans_param})
                 ), totals AS (
                    SELECT count(*) FILTER (WHERE bucket = 'current') AS current_count,
                           count(*) FILTER (WHERE bucket = 'finished') AS finished_count,
                           count(*) FILTER (WHERE bucket = 'unused') AS unused_count,
                           coalesce(sum(a.size_bytes) FILTER (WHERE bucket = 'unused'), 0) AS unused_size
                    FROM classified_work w JOIN attachments a ON a.id = w.attachment_id
                 ), shown AS MATERIALIZED (
                    SELECT w.*,
                           row_number() OVER (PARTITION BY w.priority, w.source_id ORDER BY w.attachment_id) AS source_row,
                           count(*) OVER (PARTITION BY w.priority, w.source_id) AS source_count
                    FROM classified_work w
                    WHERE w.bucket = 'current'
                      AND ((w.plan_id IS NULL AND ?{fold_none_param} = 0)
                           OR (w.plan_id IS NOT NULL AND w.plan_id NOT IN (SELECT id FROM folded_plans)))
                 ), folded_ranked AS (
                    SELECT w.plan_id, a.added_at, a.rowid AS added_order,
                           count(*) OVER (PARTITION BY w.plan_id) AS folded_count,
                           row_number() OVER (
                               PARTITION BY w.plan_id
                               ORDER BY a.added_at DESC, a.rowid DESC
                           ) AS rn
                    FROM classified_work w
                    JOIN attachments a ON a.id = w.attachment_id
                    WHERE w.bucket = 'current'
                      AND ((w.plan_id IS NULL AND ?{fold_none_param} = 1)
                           OR (w.plan_id IS NOT NULL AND w.plan_id IN (SELECT id FROM folded_plans)))
                 ), folded_summaries AS (
                    SELECT f.plan_id, p.name AS plan_name, p.archived AS plan_archived,
                           f.folded_count, f.added_at AS max_added_at, f.added_order AS max_added_order
                    FROM folded_ranked f
                    LEFT JOIN plans p ON p.id = f.plan_id
                    WHERE f.rn = 1
                 ), {usage}, output_rows AS (
                    SELECT 'totals' AS row_kind,
                           NULL AS attachment_id, NULL AS ticket_id, NULL AS document_id,
                           NULL AS plan_id, NULL AS priority, NULL AS source_order,
                           NULL AS reference_order, NULL AS source_id, NULL AS source_uri,
                           NULL AS source_row, NULL AS source_count,
                           NULL AS folded_plan_name, NULL AS folded_plan_archived,
                           NULL AS folded_count, NULL AS max_added_at, NULL AS max_added_order
                    UNION ALL
                    SELECT 'file',
                           w.attachment_id, w.ticket_id, w.document_id,
                           w.plan_id, w.priority, w.source_order,
                           w.reference_order, w.source_id, w.source_uri,
                           w.source_row, w.source_count,
                           NULL, NULL, NULL, NULL, NULL
                    FROM shown w
                    UNION ALL
                    SELECT 'folded',
                           NULL, NULL, NULL,
                           f.plan_id, NULL, NULL,
                           NULL, NULL, NULL,
                           NULL, NULL,
                           f.plan_name, f.plan_archived,
                           f.folded_count, f.max_added_at, f.max_added_order
                    FROM folded_summaries f
                 )
                 SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN},
                        w.row_kind, w.folded_count, w.max_added_at, w.max_added_order,
                        totals.*,
                        w.attachment_id, w.ticket_id, w.document_id, t.reference,
                        CASE WHEN w.ticket_id IS NOT NULL OR w.document_id IS NOT NULL
                             THEN coalesce(t.title, {heading}) END AS title,
                        t.status, {shown_status} AS project_status,
                        CASE WHEN w.row_kind = 'folded' THEN w.plan_id ELSE p.id END AS plan_id,
                        CASE WHEN w.row_kind = 'folded' THEN w.folded_plan_name ELSE p.name END AS plan_name,
                        CASE WHEN w.row_kind = 'folded' THEN w.folded_plan_archived ELSE p.archived END AS plan_archived,
                        coalesce(p.spec_document_id = d.id, 0) AS spec,
                        w.priority, w.source_order, w.reference_order, w.source_id, w.source_uri,
                        o.last_opened_at, pdf.pages AS pdf_pages,
                        coalesce(u.used_in, 0) AS used_in,
                        (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                        {ORDER_COLUMNS}
                 FROM output_rows w
                 CROSS JOIN totals
                 LEFT JOIN attachments a ON a.id = w.attachment_id
                 LEFT JOIN tickets t ON t.id = w.ticket_id
                 LEFT JOIN documents d ON d.id = w.document_id
                 LEFT JOIN plans p ON w.row_kind = 'file' AND p.id = w.plan_id
                 LEFT JOIN usage_counts u ON u.attachment_id = a.id
                 LEFT JOIN attachment_opens o ON o.attachment_id = a.id
                 LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
                 {ORDER_JOINS}"
            ))?;
            let mut rows = statement.query(params_from_iter(values))?;
            while let Some(row) = rows.next()? {
                match row.get::<_, String>("row_kind")?.as_str() {
                    "totals" => {
                        work.current = row.get("current_count")?;
                        work.finished = row.get("finished_count")?;
                        work.unused = row.get("unused_count")?;
                        work.unused_size_bytes = row.get("unused_size")?;
                    }
                    "folded" => folds.record_folded(row)?,
                    _ => {
                        folds.record_open(row)?;
                        current.push(OrderedFile::read(
                            Self::browse_row(row)?,
                            row,
                            &mut source_positions,
                        )?);
                    }
                }
            }
        }
        work.groups = group_work(current, &source_positions);
        Ok(work)
    }

    /// Search file names and the live work they belong to in one metadata read.
    /// The limit applies to entries in each section, so a stack is never paged in pieces.
    pub fn search_files(
        &self,
        query: &str,
        state: AttachmentState,
        limit: u32,
    ) -> Result<AttachmentFilesSearch, Error> {
        self.search_files_of_type(query, state, limit, AttachmentBrowseType::All)
    }

    pub fn search_files_of_type(
        &self,
        query: &str,
        state: AttachmentState,
        limit: u32,
        file_type: AttachmentBrowseType,
    ) -> Result<AttachmentFilesSearch, Error> {
        self.search_files_filtered(query, state, limit, file_type, &LibraryTagFilter::default())
    }

    pub fn search_files_filtered(
        &self,
        query: &str,
        state: AttachmentState,
        limit: u32,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
    ) -> Result<AttachmentFilesSearch, Error> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(AttachmentFilesSearch::default());
        }
        self.recover_uploads()?;
        let state_clause = match state {
            AttachmentState::All => "a.quarantined = 0 AND a.purge_state = 'retained'".to_owned(),
            AttachmentState::InUse => {
                format!("a.quarantined = 0 AND a.purge_state = 'retained' AND {ATTACHMENT_IS_USED}")
            }
            AttachmentState::Unused => format!(
                "a.quarantined = 0 AND a.purge_state = 'retained' AND {ATTACHMENT_IS_UNUSED}"
            ),
            AttachmentState::Quarantined => {
                "a.quarantined = 1 AND a.purge_state <> 'purged'".to_owned()
            }
        };
        let mut values = vec![
            query.to_owned().into(),
            limit.into(),
            file_type.key().to_owned().into(),
        ];
        let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
        let homes = home_ctes();
        let usage = usage();
        // A file appears at most once: its name takes precedence over its ticket,
        // and its ticket takes precedence over its Plan. Rank a whole stack by its newest file.
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH matching_tickets(id) AS (
                SELECT id FROM tickets
                WHERE trashed = 0
                  AND (instr(lower(title), lower(?1)) > 0 OR instr(lower(reference), lower(?1)) > 0)
             ), matching_plans(id) AS MATERIALIZED (
                SELECT id FROM plans
                WHERE instr(lower(name), lower(?1)) > 0 OR instr(lower(id), lower(?1)) > 0
             ), candidate_tickets(id) AS MATERIALIZED (
                SELECT id FROM matching_tickets
                UNION SELECT t.id FROM matching_plans p
                JOIN tickets t ON t.plan_id = p.id AND t.trashed = 0
             ), candidate_ids(id) AS (
                SELECT id FROM attachments
                WHERE instr(lower(display_name), lower(?1)) > 0
                   OR instr(lower(original_filename), lower(?1)) > 0
                   OR instr(lower(id), lower(?1)) > 0
                UNION SELECT ta.attachment_id FROM candidate_tickets ct
                JOIN ticket_attachments ta ON ta.ticket_id = ct.id
                UNION SELECT e.attachment_id FROM candidate_tickets ct
                JOIN embedded_attachments e ON e.source_id = ct.id
                WHERE e.attachment_id IS NOT NULL
                UNION SELECT e.attachment_id FROM candidate_tickets ct
                JOIN activities n ON n.ticket_id = ct.id
                JOIN embedded_attachments e ON e.source_id = n.id
                WHERE e.attachment_id IS NOT NULL
                UNION SELECT e.attachment_id FROM candidate_tickets ct
                JOIN activities n ON n.ticket_id = ct.id
                JOIN documents d ON d.id = n.supporting_document_id AND d.trashed = 0
                JOIN embedded_attachments e ON e.source_id = d.id
                WHERE e.attachment_id IS NOT NULL
                UNION SELECT e.attachment_id FROM matching_plans mp
                JOIN plan_documents pd ON pd.plan_id = mp.id
                JOIN documents d ON d.id = pd.document_id AND d.trashed = 0
                JOIN embedded_attachments e ON e.source_id = d.id
                WHERE e.attachment_id IS NOT NULL
             ), attachment_ids AS MATERIALIZED (
                SELECT a.id FROM attachments a
                WHERE a.id IN (SELECT id FROM candidate_ids)
                  AND ({state_clause})
                   AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id)
                   AND (?3 = 'all' OR attachment_browse_type(a.original_filename) = ?3){tags}
             ), {homes}, matches AS (
                SELECT f.id AS attachment_id, a.added_at, a.rowid AS added_order,
                       h.ticket_id, h.plan_id,
                       (instr(lower(a.display_name), lower(?1)) > 0 OR
                        instr(lower(a.original_filename), lower(?1)) > 0 OR
                        instr(lower(a.id), lower(?1)) > 0) AS name_match,
                       (h.ticket_id IS NOT NULL AND
                        (instr(lower(h.title), lower(?1)) > 0 OR
                         instr(lower(h.reference), lower(?1)) > 0)) AS ticket_match,
                       (h.plan_id IS NOT NULL AND
                        (instr(lower(h.plan_name), lower(?1)) > 0 OR
                         instr(lower(h.plan_id), lower(?1)) > 0)) AS plan_match
                FROM attachment_ids f JOIN attachments a ON a.id = f.id
                LEFT JOIN attachment_homes h ON h.attachment_id = f.id
             ), ordered AS (
                SELECT attachment_id, name_match, ticket_match,
                       CASE WHEN name_match THEN attachment_id
                            WHEN ticket_match THEN ticket_id ELSE plan_id END AS entry_id,
                       row_number() OVER (ORDER BY added_at DESC, added_order DESC) AS position
                FROM matches WHERE name_match OR ticket_match OR plan_match
             ), entry_positions AS (
                SELECT *, min(position) OVER (PARTITION BY name_match, ticket_match, entry_id) AS entry_position
                FROM ordered
             ), ranked_entries AS MATERIALIZED (
                SELECT *, dense_rank() OVER (PARTITION BY name_match ORDER BY entry_position) AS entry_rank
                FROM entry_positions
             ), totals AS (
                SELECT count(*) FILTER (WHERE name_match) AS names_count,
                       count(*) FILTER (WHERE NOT name_match) AS work_count
                FROM ranked_entries
             ), shown AS MATERIALIZED (
                SELECT m.*, h.ticket_id, h.document_id, h.reference, h.title, h.status, h.project_status,
                       h.plan_id, h.plan_name, h.plan_archived, h.spec,
                       h.priority, h.source_order, h.reference_order, h.source_id, h.source_uri,
                       CASE WHEN NOT m.name_match THEN row_number() OVER (
                           PARTITION BY m.name_match, h.priority, h.source_id ORDER BY m.attachment_id
                       ) END AS source_row,
                       CASE WHEN NOT m.name_match THEN count(*) OVER (
                           PARTITION BY m.name_match, h.priority, h.source_id
                       ) END AS source_count
                FROM ranked_entries m LEFT JOIN attachment_homes h ON h.attachment_id = m.attachment_id
                WHERE entry_rank <= ?2
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN}, w.*, totals.*, o.last_opened_at, pdf.pages AS pdf_pages,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                    {ORDER_COLUMNS}
             FROM totals LEFT JOIN shown w ON 1
             LEFT JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
             {ORDER_JOINS}
             ORDER BY w.name_match DESC, w.entry_rank, w.position"
        ))?;
        let mut rows = statement.query(params_from_iter(values))?;
        let mut results = AttachmentFilesSearch::default();
        let mut stacks = Vec::<(u32, AttachmentSearchSource, Vec<OrderedFile>)>::new();
        let mut positions = HashMap::new();
        while let Some(row) = rows.next()? {
            results.names_count = row.get("names_count")?;
            results.work_count = row.get("work_count")?;
            match row.get("name_match")? {
                Some(true) => results.names.push(Self::browse_row(row)?),
                Some(false) => {
                    let rank = row.get("entry_rank")?;
                    let file = OrderedFile::read(Self::browse_row(row)?, row, &mut positions)?;
                    if let Some((last, _, files)) = stacks.last_mut()
                        && *last == rank
                    {
                        files.push(file);
                    } else {
                        let source = if row.get("ticket_match")?
                            && let Some(AttachmentHome::Ticket {
                                id,
                                reference,
                                title,
                                status,
                                project_status,
                                plan,
                            }) = file.row.home.clone()
                        {
                            AttachmentSearchSource::Ticket {
                                id,
                                reference,
                                title,
                                status,
                                project_status,
                                plan,
                            }
                        } else {
                            AttachmentSearchSource::Plan {
                                id: row.get("entry_id")?,
                                title: row.get("plan_name")?,
                            }
                        };
                        stacks.push((rank, source, vec![file]));
                    }
                }
                None => break,
            }
        }
        results.homes = stacks
            .into_iter()
            .map(|(_, source, files)| AttachmentSearchStack {
                source,
                files: group_work(files, &positions)
                    .into_iter()
                    .flat_map(|group| group.files)
                    .collect(),
            })
            .collect();
        Ok(results)
    }

    /// The complete set in the file's live home, in the order that home shows.
    /// An unused or quarantined file has no set. This is a metadata read and works
    /// independently of the list's view, filters, and paging.
    pub fn attachment_home_set(&self, id: &str) -> Result<Vec<AttachmentBrowseRow>, Error> {
        let home = match self.attachment_home(id)? {
            Some(AttachmentHome::Ticket { id, .. }) => AttachmentContactSheetSource::Ticket(id),
            Some(AttachmentHome::Document { id, .. }) => AttachmentContactSheetSource::Document(id),
            None => return Ok(Vec::new()),
        };
        let files = self.ordered_attachment_set(&home, None)?;
        let listed = files.iter().any(|file| file.attachment.id == id);
        Ok(if listed { files } else { Vec::new() })
    }

    /// The complete set of files in the selected home or Plan, ignoring navigator filters.
    /// Plan sheets include finished work in archived Plans and order homes by their newest file.
    pub fn attachment_contact_sheet(
        &self,
        source: &AttachmentContactSheetSource,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.ordered_attachment_set(source, None)
    }

    /// Use the same home ordering for a navigator stack's matching members.
    pub fn attachment_contact_sheet_for_members(
        &self,
        source: &AttachmentContactSheetSource,
        members: &[String],
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.ordered_attachment_set(source, Some(members))
    }

    fn ordered_attachment_set(
        &self,
        source: &AttachmentContactSheetSource,
        members: Option<&[String]>,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.recover_uploads()?;
        // Only a file that a Ticket or Document refers to can have its home there, so for
        // those the candidates are few. Finding every file's home takes far longer.
        let (id, filter, candidates) = match source {
            AttachmentContactSheetSource::Ticket(id) => (
                id,
                "WHERE w.ticket_id = ?1",
                "SELECT attachment_id AS id FROM ticket_attachments WHERE ticket_id = ?1
                 UNION SELECT attachment_id FROM embedded_attachments WHERE source_id = ?1
                 UNION SELECT e.attachment_id FROM activities n
                 JOIN embedded_attachments e ON e.source_id IN (n.id, n.supporting_document_id)
                 WHERE n.ticket_id = ?1",
            ),
            AttachmentContactSheetSource::Document(id) => (
                id,
                "WHERE w.document_id = ?1",
                "SELECT DISTINCT attachment_id AS id FROM embedded_attachments WHERE source_id = ?1",
            ),
            AttachmentContactSheetSource::Plan(id) => (
                id,
                "WHERE w.plan_id = ?1",
                "SELECT ta.attachment_id AS id FROM tickets t
                 JOIN ticket_attachments ta ON ta.ticket_id = t.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0
                 UNION SELECT e.attachment_id FROM tickets t
                 JOIN embedded_attachments e ON e.source_id = t.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION SELECT e.attachment_id FROM tickets t
                 JOIN activities n ON n.ticket_id = t.id
                 JOIN embedded_attachments e ON e.source_id = n.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION SELECT e.attachment_id FROM tickets t
                 JOIN activities n ON n.ticket_id = t.id
                 JOIN documents d ON d.id = n.supporting_document_id AND d.trashed = 0
                 JOIN embedded_attachments e ON e.source_id = d.id
                 WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.attachment_id IS NOT NULL
                 UNION SELECT e.attachment_id FROM plan_documents pd
                 JOIN documents d ON d.id = pd.document_id AND d.trashed = 0
                 JOIN embedded_attachments e ON e.source_id = d.id
                 WHERE pd.plan_id = ?1 AND e.attachment_id IS NOT NULL",
            ),
        };
        let homes = home_ctes();
        let usage = usage();
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH attachment_ids AS MATERIALIZED (
                SELECT a.id FROM ({candidates}) c CROSS JOIN attachments a ON a.id = c.id
                WHERE a.quarantined = 0 AND a.purge_state = 'retained'
             ), {homes}, shown AS MATERIALIZED (
                SELECT w.*,
                       row_number() OVER (PARTITION BY w.priority, w.source_id ORDER BY w.attachment_id) AS source_row,
                       count(*) OVER (PARTITION BY w.priority, w.source_id) AS source_count
                FROM attachment_homes w {filter}
                  AND (?2 IS NULL OR w.attachment_id IN (SELECT value FROM json_each(?2)))
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN}, w.*, o.last_opened_at, pdf.pages AS pdf_pages,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending,
                    {ORDER_COLUMNS}
             FROM shown w JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
             {ORDER_JOINS}"
        ))?;
        let members = members.map(serde_json::to_string).transpose()?;
        let mut rows = statement.query(params![id, members])?;
        let mut files = Vec::new();
        let mut positions = HashMap::new();
        while let Some(row) = rows.next()? {
            files.push(OrderedFile::read(
                Self::browse_row(row)?,
                row,
                &mut positions,
            )?);
        }
        if matches!(source, AttachmentContactSheetSource::Plan(_)) {
            Ok(group_work(files, &positions)
                .into_iter()
                .flat_map(|group| group.files)
                .collect())
        } else {
            sort_home(&mut files, &positions);
            Ok(files.into_iter().map(|file| file.row).collect())
        }
    }

    pub fn finished_attachments_page(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.finished_attachments_page_of_type(AttachmentBrowseType::All, limit, offset)
    }

    pub fn finished_attachments_page_of_type(
        &self,
        file_type: AttachmentBrowseType,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.finished_attachments_filtered(file_type, limit, offset, &LibraryTagFilter::default())
    }

    pub fn finished_attachments_filtered(
        &self,
        file_type: AttachmentBrowseType,
        limit: u32,
        offset: u32,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.attachment_work_page("finished", file_type, limit, offset, filter)
    }

    pub fn unused_attachments_page(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.unused_attachments_page_of_type(AttachmentBrowseType::All, limit, offset)
    }

    pub fn unused_attachments_page_of_type(
        &self,
        file_type: AttachmentBrowseType,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.unused_attachments_filtered(file_type, limit, offset, &LibraryTagFilter::default())
    }

    pub fn unused_attachments_filtered(
        &self,
        file_type: AttachmentBrowseType,
        limit: u32,
        offset: u32,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.attachment_work_page("unused", file_type, limit, offset, filter)
    }

    fn attachment_work_page(
        &self,
        bucket: &str,
        file_type: AttachmentBrowseType,
        limit: u32,
        offset: u32,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.recover_uploads()?;
        let usage = usage();
        if bucket == "unused" {
            let mut values = vec![
                file_type.key().to_owned().into(),
                limit.min(100).into(),
                offset.into(),
            ];
            let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
            let mut statement = self.connection.prepare_cached(&format!(
                "WITH shown AS MATERIALIZED (
                    SELECT a.id AS attachment_id
                    FROM attachments a
                    WHERE a.quarantined = 0 AND a.purge_state = 'retained'
                      AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m WHERE m.source_id = a.id)
                      AND (?1 = 'all' OR attachment_browse_type(a.original_filename) = ?1){tags}
                      AND NOT EXISTS (
                          SELECT 1 FROM ticket_attachments ta
                          JOIN tickets t ON t.id = ta.ticket_id AND t.trashed = 0
                          WHERE ta.attachment_id = a.id
                      )
                      AND NOT EXISTS (
                          SELECT 1 FROM embedded_attachments e
                          WHERE e.attachment_id = a.id AND (
                              EXISTS (SELECT 1 FROM tickets t WHERE t.id = e.source_id AND t.trashed = 0)
                              OR EXISTS (SELECT 1 FROM activities n JOIN tickets t ON t.id = n.ticket_id WHERE n.id = e.source_id AND t.trashed = 0)
                              OR EXISTS (
                                  SELECT 1 FROM documents d
                                  WHERE d.id = e.source_id AND d.trashed = 0
                                    AND (EXISTS (SELECT 1 FROM activities n JOIN tickets t ON t.id = n.supporting_document_id WHERE n.supporting_document_id = d.id AND t.trashed = 0)
                                         OR COALESCE(d.originating_activity_id, d.originating_plan_update_id) IS NULL
                                         OR d.kept = 1)
                              )
                          )
                      )
                    ORDER BY a.added_at DESC, a.rowid DESC LIMIT ?2 OFFSET ?3
                 ), {usage}
                 SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN},
                        NULL AS ticket_id, NULL AS document_id,
                        o.last_opened_at, pdf.pages AS pdf_pages,
                        coalesce(u.used_in, 0) AS used_in,
                        (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending
                 FROM shown w JOIN attachments a ON a.id = w.attachment_id
                 LEFT JOIN usage_counts u ON u.attachment_id = a.id
                 LEFT JOIN attachment_opens o ON o.attachment_id = a.id
                 LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
                 ORDER BY a.added_at DESC, a.rowid DESC"
            ))?;
            return Ok(statement
                .query_map(params_from_iter(values), Self::browse_row)?
                .collect::<Result<_, _>>()?);
        }
        if bucket == "finished" {
            let mut values = vec![
                file_type.key().to_owned().into(),
                limit.min(100).into(),
                offset.into(),
            ];
            let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
            let home_keys = crate::attachment_home::home_key_ctes();
            let linked_tickets = document_linked_tickets_from("hd.document_id", "t");
            let heading = crate::documents::HEADING;
            let shown = crate::statuses::ref_sql("t");
            let mut statement = self.connection.prepare_cached(&format!(
                "WITH attachment_ids AS MATERIALIZED (
                     SELECT id FROM attachments a WHERE quarantined = 0 AND purge_state = 'retained'
                       AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m WHERE m.source_id = a.id)
                       AND (?1 = 'all' OR attachment_browse_type(original_filename) = ?1){tags}
                 ), {home_keys}, keyed_homes AS MATERIALIZED (
                     SELECT h.attachment_id, h.ticket_id, h.document_id, t.status,
                            (SELECT dp.archived FROM plan_documents pd JOIN plans dp ON dp.id = pd.plan_id
                             WHERE h.document_id IS NOT NULL AND pd.document_id = h.document_id
                             ORDER BY dp.archived, coalesce(dp.spec_document_id = pd.document_id, 0) DESC, dp.name, dp.id LIMIT 1) AS doc_plan_archived,
                            tp.archived AS ticket_plan_archived
                     FROM attachment_home_keys h
                     LEFT JOIN tickets t ON t.id = h.ticket_id
                     LEFT JOIN plans tp ON tp.id = t.plan_id
                 ), document_home_open_tickets AS MATERIALIZED (
                     SELECT hd.document_id
                     FROM (
                         SELECT DISTINCT h.document_id
                         FROM keyed_homes h
                         WHERE h.document_id IS NOT NULL
                           AND coalesce(h.doc_plan_archived, 1) != 0
                     ) hd
                     WHERE EXISTS (
                         SELECT 1 {linked_tickets}
                         WHERE t.trashed = 0 AND t.status IN ({OPEN_TICKET_STATUSES})
                     )
                 ), shown AS MATERIALIZED (
                     SELECT h.attachment_id, h.ticket_id, h.document_id
                     FROM keyed_homes h
                     JOIN attachments a ON a.id = h.attachment_id
                     LEFT JOIN document_home_open_tickets o ON o.document_id = h.document_id
                     WHERE coalesce(coalesce(h.ticket_plan_archived, h.doc_plan_archived) = 0, 0) = 0
                       AND coalesce(h.status IN ({OPEN_TICKET_STATUSES}), 0) = 0
                       AND o.document_id IS NULL
                     ORDER BY a.added_at DESC, a.rowid DESC LIMIT ?2 OFFSET ?3
                 ), {usage}
                 SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN},
                        w.ticket_id, w.document_id, t.reference,
                        coalesce(t.title, {heading}) AS title, t.status, {shown} AS project_status,
                        p.id AS plan_id, p.name AS plan_name, p.archived AS plan_archived,
                        coalesce(p.spec_document_id = d.id, 0) AS spec,
                        o.last_opened_at, pdf.pages AS pdf_pages,
                        coalesce(u.used_in, 0) AS used_in,
                        (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending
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
                 ORDER BY a.added_at DESC, a.rowid DESC"
            ))?;
            return Ok(statement
                .query_map(params_from_iter(values), Self::browse_row)?
                .collect::<Result<_, _>>()?);
        }
        let mut values = vec![
            file_type.key().to_owned().into(),
            bucket.to_owned().into(),
            limit.min(100).into(),
            offset.into(),
        ];
        let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
        let classified = classified(&tags);
        let heading = crate::documents::HEADING;
        let shown_status = crate::statuses::ref_sql("t");
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH {classified}, shown AS MATERIALIZED (
                SELECT w.*
                FROM classified_work w JOIN attachments a ON a.id = w.attachment_id
                WHERE bucket = ?2 ORDER BY a.added_at DESC, a.rowid DESC LIMIT ?3 OFFSET ?4
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN},
                    w.attachment_id, w.ticket_id, w.document_id, t.reference,
                    CASE WHEN w.ticket_id IS NOT NULL OR w.document_id IS NOT NULL
                         THEN coalesce(t.title, {heading}) END AS title,
                    t.status, {shown_status} AS project_status,
                    p.id AS plan_id, p.name AS plan_name, p.archived AS plan_archived,
                    coalesce(p.spec_document_id = d.id, 0) AS spec,
                    o.last_opened_at, pdf.pages AS pdf_pages,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending
             FROM shown w JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN tickets t ON t.id = w.ticket_id
             LEFT JOIN documents d ON d.id = w.document_id
             LEFT JOIN plans p ON p.id = w.plan_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
             ORDER BY a.added_at DESC, a.rowid DESC"
        ))?;
        Ok(statement
            .query_map(params_from_iter(values), Self::browse_row)?
            .collect::<Result<_, _>>()?)
    }
}

// Include a Markdown source once even when it contains dozens of files.
const ORDER_COLUMNS: &str = "a.rowid AS added_order,
    CASE WHEN w.source_row = 1 AND w.source_count > 1 AND w.priority > 0 THEN
        coalesce(sd.body, sn.brief, st.body)
    END AS source_markdown";
const ORDER_JOINS: &str = "LEFT JOIN documents sd ON sd.id = w.source_id AND w.priority IN (2, 3)
    LEFT JOIN activities sn ON sn.id = w.source_id AND w.priority = 2
    LEFT JOIN tickets st ON st.id = w.source_id AND w.priority = 1";

pub(crate) fn classified(tags: &str) -> String {
    let home_keys = crate::attachment_home::home_key_ctes();
    let linked_tickets = document_linked_tickets_from("hd.document_id", "t");
    format!(
        "attachment_ids AS MATERIALIZED (
             SELECT id FROM attachments a WHERE quarantined = 0 AND purge_state = 'retained'
              AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id)
               AND (?1 = 'all' OR attachment_browse_type(original_filename) = ?1){tags}
         ), {home_keys}, keyed_homes AS MATERIALIZED (
             SELECT h.attachment_id, h.ticket_id, h.document_id, t.status,
                    coalesce(t.plan_id, (
                        SELECT dp.id FROM plan_documents pd JOIN plans dp ON dp.id = pd.plan_id
                        WHERE h.document_id IS NOT NULL AND pd.document_id = h.document_id
                        ORDER BY dp.archived, coalesce(dp.spec_document_id = pd.document_id, 0) DESC, dp.name, dp.id LIMIT 1
                    )) AS plan_id,
                    h.priority, h.source_order, h.reference_order, h.source_id, h.source_uri
             FROM attachment_home_keys h
             LEFT JOIN tickets t ON t.id = h.ticket_id
         ), document_home_open_tickets AS MATERIALIZED (
             SELECT hd.document_id
             FROM (
                 SELECT DISTINCT h.document_id
                 FROM keyed_homes h
                 LEFT JOIN plans p ON p.id = h.plan_id
                 WHERE h.document_id IS NOT NULL
                   AND coalesce(p.archived, 1) != 0
             ) hd
             WHERE EXISTS (
                 SELECT 1 {linked_tickets}
                 WHERE t.trashed = 0 AND t.status IN ({OPEN_TICKET_STATUSES})
             )
         ), classified_work AS MATERIALIZED (
             SELECT f.id AS attachment_id, h.ticket_id, h.document_id, h.status, p.id AS plan_id,
                    h.priority, h.source_order, h.reference_order, h.source_id, h.source_uri,
                    CASE WHEN h.attachment_id IS NULL THEN 'unused'
                         WHEN p.archived = 0 OR h.status IN ({OPEN_TICKET_STATUSES})
                              OR o.document_id IS NOT NULL THEN 'current'
                         ELSE 'finished'
                    END AS bucket
             FROM attachment_ids f
             LEFT JOIN keyed_homes h ON h.attachment_id = f.id
             LEFT JOIN plans p ON p.id = h.plan_id
             LEFT JOIN document_home_open_tickets o ON o.document_id = h.document_id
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

impl Workspace {
    /// A list row from its metadata alone. Whether the stored copy is still on disk is asked
    /// apart, for rows that come into view (`missing_attachments`).
    pub(crate) fn browse_row(row: &Row<'_>) -> rusqlite::Result<AttachmentBrowseRow> {
        let has_home = row.get::<_, Option<String>>("ticket_id")?.is_some()
            || row.get::<_, Option<String>>("document_id")?.is_some();
        let attachment = attachment_row(row)?;
        let last_opened_at: Option<String> = row.get("last_opened_at")?;
        Ok(AttachmentBrowseRow {
            family: attachment.family(),
            pdf_pages: row.get("pdf_pages")?,
            attachment,
            tags: attachment_tags_from_row(row)?,
            home: has_home.then(|| home_from_row(row)).transpose()?,
            used_in: row.get("used_in")?,
            legacy_drafts_pending: row.get("legacy_drafts_pending")?,
            opened: last_opened_at.is_some(),
            last_opened_at,
        })
    }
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

#[derive(Default)]
struct CurrentWorkFolds<'a> {
    closed: HashSet<Option<&'a str>>,
    summaries: HashMap<Option<String>, AttachmentNavigatorGroup>,
    newest: HashMap<Option<String>, (Option<String>, i64)>,
}

impl CurrentWorkFolds<'_> {
    fn record_open(&mut self, row: &Row<'_>) -> rusqlite::Result<()> {
        let plan_id: Option<String> = row.get("plan_id")?;
        let rank = (row.get("added_at")?, row.get("added_order")?);
        let newest = self.newest.entry(plan_id).or_default();
        if rank > *newest {
            *newest = rank;
        }
        Ok(())
    }

    fn record_folded(&mut self, row: &Row<'_>) -> rusqlite::Result<()> {
        let plan_id: Option<String> = row.get("plan_id")?;
        let rank = (row.get("max_added_at")?, row.get("max_added_order")?);
        let newest = self.newest.entry(plan_id.clone()).or_default();
        if rank > *newest {
            *newest = rank;
        }
        let folded_count: u32 = row.get("folded_count")?;
        let plan = if let Some(id) = plan_id.clone() {
            Some(AttachmentHomePlan {
                id,
                name: row.get("plan_name")?,
                archived: row.get("plan_archived")?,
            })
        } else {
            None
        };
        self.summaries.insert(
            plan_id,
            AttachmentNavigatorGroup {
                plan,
                files: Vec::new(),
                stacks: Vec::new(),
                folded_count: Some(folded_count),
            },
        );
        Ok(())
    }

    fn merge_into(self, groups: &mut Vec<AttachmentNavigatorGroup>) {
        if self.summaries.is_empty() {
            return;
        }
        groups.extend(self.summaries.into_values());
        // The latest File of the latest home is also the latest File in the group.
        groups.sort_by_cached_key(|group| {
            let id = group.plan.as_ref().map(|plan| plan.id.clone());
            (id.is_none(), Reverse(self.newest.get(&id).cloned()))
        });
    }
}

impl OrderedFile {
    fn read(
        file: AttachmentBrowseRow,
        row: &Row<'_>,
        source_positions: &mut SourcePositions,
    ) -> rusqlite::Result<Self> {
        let source_id: String = row.get("source_id")?;
        if let Some(markdown) = row.get::<_, Option<String>>("source_markdown")? {
            let mut positions = HashMap::new();
            for (index, uri) in destinations_in_order(&markdown).enumerate() {
                positions.entry(uri).or_insert(index);
            }
            source_positions.insert(source_id.clone(), positions);
        }
        Ok(Self {
            row: file,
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

#[cfg(test)]
mod tests {
    use crate::{
        AttachmentBrowseType, AttachmentStackScope, LibraryTagFilter,
        document_links::query_plan_tests::{
            CONTEXT_MENTIONS_TARGET_SEARCHES, FORBIDDEN_ATTACHMENT_LINK_PLAN_DETAILS,
            QueryPlanReport, TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH,
            append_embedded_file, inspect_query_plans, seed_query_plan_fixture,
        },
    };

    #[test]
    fn current_work_and_finished_attachments_use_target_first_document_links() {
        let mut fixture = seed_query_plan_fixture();
        // Exercise multiple files sharing both an open non-Plan Document home and a finished
        // Document home so `document_home_open_tickets` evaluates each distinct Document once.
        append_embedded_file(
            &mut fixture.workspace,
            &fixture.open_doc_id,
            "open-1.png",
            b"open-1",
            "Open 1",
        );
        append_embedded_file(
            &mut fixture.workspace,
            &fixture.open_doc_id,
            "open-2.png",
            b"open-2",
            "Open 2",
        );
        append_embedded_file(
            &mut fixture.workspace,
            &fixture.finished_doc_id,
            "done-2.png",
            b"done-2",
            "Done 2",
        );

        let (work, work_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.current_work_attachments()).unwrap();
        assert_eq!((work.current, work.finished, work.unused), (3, 2, 0));
        assert_attachment_work_plan("current_work_attachments", &work_plan);

        let (finished_page, finished_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.attachment_stack_page(
                AttachmentStackScope::Finished,
                AttachmentBrowseType::All,
                50,
                0,
                &LibraryTagFilter::default(),
            )
        })
        .unwrap();
        assert_eq!(finished_page.rows.len(), 2);
        assert_attachment_work_plan("attachment_stack_page(Finished)", &finished_plan);
    }

    #[test]
    fn a_files_home_set_starts_from_what_that_home_refers_to() {
        let mut fixture = seed_query_plan_fixture();
        let ticket = fixture.workspace.create_ticket("Review the board").unwrap();
        let mut attached = |name: &str| {
            let file = fixture
                .workspace
                .import_attachment_bytes(name, name, name.as_bytes(), |_, _| true)
                .unwrap();
            fixture
                .workspace
                .set_ticket_attachment(&ticket.reference, &file.id, true)
                .unwrap();
            file.id
        };
        let (first, second) = (attached("one.png"), attached("two.png"));

        let (set, plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.attachment_home_set(&second)).unwrap();

        let ids: Vec<_> = set.iter().map(|file| &file.attachment.id).collect();
        assert_eq!(ids, [&first, &second]);
        plan.assert_matching_statements(
            "attachment_home_set",
            |sql| sql.contains("AS source_row"),
            &[],
            &["SCAN attachments", "tickets_recent"],
            &[],
        );
    }

    fn assert_attachment_work_plan(label: &str, report: &QueryPlanReport) {
        // `attachment_retention::protection_cte()` (`attachment_protections` using `SCAN t` after
        // ANALYZE when `ticket_attachments` is empty) shares this statement, so a whole-statement
        // `SCAN t` check would fail on that unrelated CTE. Verify the materialized deduplicated
        // Document-home lookup in `document_home_open_tickets` directly via
        // `assert_target_first_subquery_join`, indexed target-equality searches, and forbidden
        // `numeric_mentions` / scan checks.
        report.assert_matching_statements(
            label,
            |sql| sql.contains("classified_work"),
            &[
                "MATERIALIZE document_home_open_tickets",
                TICKET_DOCUMENTS_TARGET_SEARCH,
                TICKETS_PK_SEARCH,
            ],
            FORBIDDEN_ATTACHMENT_LINK_PLAN_DETAILS,
            &["numeric_mentions", "open_ticket_documents"],
        );
        report.assert_target_first_subquery_join(label, |sql| sql.contains("classified_work"));
        report.assert_matching_statements_use_any_detail(
            label,
            |sql| sql.contains("classified_work"),
            CONTEXT_MENTIONS_TARGET_SEARCHES,
        );
    }
}
