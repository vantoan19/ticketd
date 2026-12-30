//! Metadata-only Recent and Quarantine reads and the Files Type filter.

use rusqlite::{Connection, functions::FunctionFlags, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{
    AttachmentBrowseRow, AttachmentFamily, Error, LibraryTagFilter, TagCollection, Workspace,
    attachment_current_work::usage,
    attachment_home::home_ctes,
    attachment_library::ATTACHMENT_TAGS_COLUMN,
    attachments::{ATTACHMENT_COLUMNS, attachment_extension},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentBrowseType {
    #[default]
    All,
    Pictures,
    Pdfs,
    Reports,
    Text,
    Archives,
    Video,
}

impl AttachmentBrowseType {
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Pictures => "pictures",
            Self::Pdfs => "pdfs",
            Self::Reports => "reports",
            Self::Text => "text",
            Self::Archives => "archives",
            Self::Video => "video",
        }
    }

    fn from_filename(filename: &str) -> Option<Self> {
        let extension = attachment_extension(filename);
        if matches!(extension.as_str(), "html" | "htm") {
            return Some(Self::Reports);
        }
        match AttachmentFamily::from_extension(&extension) {
            AttachmentFamily::Image => Some(Self::Pictures),
            AttachmentFamily::Pdf => Some(Self::Pdfs),
            AttachmentFamily::Text | AttachmentFamily::Code | AttachmentFamily::Table => {
                Some(Self::Text)
            }
            AttachmentFamily::Archive => Some(Self::Archives),
            AttachmentFamily::Video => Some(Self::Video),
            AttachmentFamily::Audio | AttachmentFamily::File => None,
        }
    }
}

pub(crate) fn register_attachment_type(connection: &Connection) -> Result<(), Error> {
    connection.create_scalar_function(
        "attachment_browse_type",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |context| {
            Ok(
                AttachmentBrowseType::from_filename(&context.get::<String>(0)?)
                    .map(AttachmentBrowseType::key),
            )
        },
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentBrowseSort {
    #[default]
    Added,
    Opened,
    Name,
    Largest,
}

impl AttachmentBrowseSort {
    const fn order(self) -> &'static str {
        match self {
            Self::Added => "a.added_at DESC, a.rowid DESC",
            Self::Opened => "o.last_opened_at DESC, a.added_at DESC, a.rowid DESC",
            Self::Name => "a.display_name COLLATE NOCASE, a.added_at DESC, a.rowid DESC",
            Self::Largest => "a.size_bytes DESC, a.added_at DESC, a.rowid DESC",
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentBrowseCounts {
    pub all: u32,
    pub pictures: u32,
    pub pdfs: u32,
    pub reports: u32,
    pub text: u32,
    pub archives: u32,
    pub video: u32,
    pub quarantined: u32,
}

impl Workspace {
    /// Count each file type in the active view and all files recoverable in Quarantine.
    pub fn attachment_browse_counts(
        &self,
        quarantined: bool,
    ) -> Result<AttachmentBrowseCounts, Error> {
        self.attachment_browse_counts_filtered(quarantined, &LibraryTagFilter::default())
    }

    pub fn attachment_browse_counts_filtered(
        &self,
        quarantined: bool,
        filter: &LibraryTagFilter,
    ) -> Result<AttachmentBrowseCounts, Error> {
        self.prepare_discovery()?;
        let mut values = Vec::new();
        let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT quarantined, attachment_browse_type(a.original_filename), COUNT(*)
             FROM attachments a
             WHERE (purge_state = 'retained' OR (quarantined = 1 AND purge_state = 'pending'))
               AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id){tags}
             GROUP BY 1, 2"
        ))?;
        let mut rows = statement.query(params_from_iter(values))?;
        let mut counts = AttachmentBrowseCounts::default();
        while let Some(row) = rows.next()? {
            let in_quarantine: bool = row.get(0)?;
            let kind: Option<String> = row.get(1)?;
            let count: u32 = row.get(2)?;
            if in_quarantine {
                counts.quarantined += count;
            }
            if in_quarantine != quarantined {
                continue;
            }
            counts.all += count;
            match kind.as_deref() {
                Some("pictures") => counts.pictures += count,
                Some("pdfs") => counts.pdfs += count,
                Some("reports") => counts.reports += count,
                Some("text") => counts.text += count,
                Some("archives") => counts.archives += count,
                Some("video") => counts.video += count,
                _ => {}
            }
        }
        Ok(counts)
    }

    /// Read a sorted page of active files, or the retained and pending files in Quarantine.
    /// The page is chosen before reading homes and protection counts.
    pub fn browse_attachments(
        &self,
        file_type: AttachmentBrowseType,
        sort: AttachmentBrowseSort,
        quarantined: bool,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        self.browse_attachments_filtered(
            file_type,
            sort,
            quarantined,
            limit,
            offset,
            &LibraryTagFilter::default(),
        )
    }

    pub fn browse_attachments_filtered(
        &self,
        file_type: AttachmentBrowseType,
        sort: AttachmentBrowseSort,
        quarantined: bool,
        limit: u32,
        offset: u32,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<AttachmentBrowseRow>, Error> {
        let mut values = vec![
            quarantined.into(),
            file_type.key().to_owned().into(),
            limit.min(100).into(),
            offset.into(),
        ];
        let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
        self.prepare_discovery()?;
        let order = sort.order();
        let homes = home_ctes();
        let usage = usage();
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH attachment_ids AS MATERIALIZED (
                SELECT a.id FROM attachments a
                LEFT JOIN attachment_opens o ON o.attachment_id = a.id
                WHERE a.quarantined = ?1
                AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id)
                  AND (a.purge_state = 'retained' OR (?1 AND a.purge_state = 'pending'))
                  AND (?2 = 'all' OR attachment_browse_type(a.original_filename) = ?2){tags}
                ORDER BY {order} LIMIT ?3 OFFSET ?4
             ), {homes}, shown AS MATERIALIZED (
                SELECT f.id AS attachment_id, h.ticket_id, h.document_id, h.reference, h.title,
                       h.status, h.project_status, h.plan_id, h.plan_name, h.plan_archived, h.spec
                FROM attachment_ids f LEFT JOIN attachment_homes h ON h.attachment_id = f.id
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, {ATTACHMENT_TAGS_COLUMN}, w.*, o.last_opened_at, pdf.pages AS pdf_pages,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending
             FROM shown w JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             LEFT JOIN attachment_pdf_pages pdf ON pdf.attachment_id = a.id
             ORDER BY {order}"
        ))?;
        Ok(statement
            .query_map(params_from_iter(values), Self::browse_row)?
            .collect::<Result<_, _>>()?)
    }
}
