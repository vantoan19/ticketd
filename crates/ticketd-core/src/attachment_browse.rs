//! Metadata-only Recent and Quarantine reads and the Files Type filter.

use rusqlite::{Connection, functions::FunctionFlags, params};
use serde::{Deserialize, Serialize};

use crate::{
    AttachmentBrowseRow, AttachmentFamily, Error, Workspace,
    attachment_current_work::{browse_row, usage},
    attachment_home::home_ctes,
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

impl Workspace {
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
        let order = sort.order();
        let homes = home_ctes();
        let usage = usage();
        let mut statement = self.connection.prepare(&format!(
            "WITH attachment_ids AS (
                SELECT a.id FROM attachments a
                LEFT JOIN attachment_opens o ON o.attachment_id = a.id
                WHERE a.quarantined = ?1
                  AND (a.purge_state = 'retained' OR (?1 AND a.purge_state = 'pending'))
                  AND (?2 = 'all' OR attachment_browse_type(a.original_filename) = ?2)
                ORDER BY {order} LIMIT ?3 OFFSET ?4
             ), {homes}, shown AS (
                SELECT f.id AS attachment_id, h.ticket_id, h.document_id, h.reference, h.title,
                       h.status, h.plan_id, h.plan_name, h.plan_archived, h.spec
                FROM attachment_ids f LEFT JOIN attachment_homes h ON h.attachment_id = f.id
             ), {usage}
             SELECT {ATTACHMENT_COLUMNS}, w.*, o.last_opened_at,
                    coalesce(u.used_in, 0) AS used_in,
                    (SELECT pending FROM attachment_draft_cutover WHERE singleton = 1) AS legacy_drafts_pending
             FROM shown w JOIN attachments a ON a.id = w.attachment_id
             LEFT JOIN usage_counts u ON u.attachment_id = a.id
             LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             ORDER BY {order}"
        ))?;
        Ok(statement
            .query_map(
                params![quarantined, file_type.key(), limit.min(100), offset],
                browse_row,
            )?
            .collect::<Result<_, _>>()?)
    }
}
