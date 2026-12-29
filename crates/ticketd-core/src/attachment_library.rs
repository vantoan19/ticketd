use rusqlite::{Connection, Row, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::{
    Attachment, AttachmentBrowseType, AttachmentProtectionSummary, AttachmentUsage, Error,
    LibraryTagFilter, TagCollection, Workspace, attachment_retention, attachments, relationships,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentState {
    #[default]
    All,
    InUse,
    Unused,
    Quarantined,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AttachmentQuery {
    pub search: String,
    pub state: AttachmentState,
    /// Prioritize related files without changing their reference ownership.
    pub ticket: Option<String>,
    pub limit: u32,
    pub offset: u32,
}

impl Default for AttachmentQuery {
    fn default() -> Self {
        Self {
            search: String::new(),
            state: AttachmentState::All,
            ticket: None,
            limit: 50,
            offset: 0,
        }
    }
}

/// The core's search API defaults to the full usage report.
pub type AttachmentSearchResult<Usage = AttachmentUsage> = AttachmentSearchMatch<Usage>;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentSearchMatch<Usage> {
    pub attachment: Attachment,
    #[serde(default)]
    pub tags: Vec<String>,
    pub usage: Usage,
    pub related: bool,
    /// The last visit recorded on this computer.
    pub last_opened_at: Option<String>,
    /// A kept local file whose stored copy is gone or cut short on this computer.
    #[serde(default)]
    pub missing: bool,
}

// Project only assignments on the file being read. The attachment_tags primary key
// supplies the identity lookup and name order on every browse and search path.
pub(crate) const ATTACHMENT_TAGS_COLUMN: &str =
    "(SELECT json_group_array(tag_name) FROM (SELECT tag_name FROM attachment_tags
         WHERE attachment_id = a.id ORDER BY tag_name)) AS tags_json";

pub(crate) fn attachment_tags_from_row(row: &Row<'_>) -> rusqlite::Result<Vec<String>> {
    let index = row.as_ref().column_index("tags_json")?;
    let json: String = row.get(index)?;
    serde_json::from_str(&json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

pub(crate) const ATTACHMENT_IS_USED: &str = concat!(
    "(EXISTS (SELECT 1 FROM ticket_attachments ta WHERE ta.attachment_id = a.id)
     OR EXISTS (SELECT 1 FROM plan_attachments pa WHERE pa.attachment_id = a.id)
     OR EXISTS (SELECT 1 FROM artifact_members am WHERE am.attachment_id = a.id AND am.version_id NOT IN (",
    crate::artifacts::release::released_versions!(),
    "))
     OR EXISTS (SELECT 1 FROM artifact_attempt_files af WHERE af.attachment_id = a.id)
     OR EXISTS (SELECT 1 FROM embedded_attachments ea WHERE ea.attachment_id = a.id)
     OR EXISTS (SELECT 1 FROM attachment_draft_references adr WHERE adr.attachment_id = a.id))"
);

pub(crate) const ATTACHMENT_IS_UNUSED: &str = concat!(
    "(NOT EXISTS (SELECT 1 FROM ticket_attachments ta WHERE ta.attachment_id = a.id)
     AND NOT EXISTS (SELECT 1 FROM plan_attachments pa WHERE pa.attachment_id = a.id)
     AND NOT EXISTS (SELECT 1 FROM artifact_members am WHERE am.attachment_id = a.id AND am.version_id NOT IN (",
    crate::artifacts::release::released_versions!(),
    "))
     AND NOT EXISTS (SELECT 1 FROM artifact_attempt_files af WHERE af.attachment_id = a.id)
     AND NOT EXISTS (SELECT 1 FROM embedded_attachments ea WHERE ea.attachment_id = a.id)
     AND NOT EXISTS (SELECT 1 FROM attachment_draft_references adr WHERE adr.attachment_id = a.id))"
);

impl Workspace {
    /// Changes metadata only. Authored Markdown, upload replay outcomes and bytes stay literal.
    pub fn rename_attachment(&mut self, id: &str, display_name: &str) -> Result<Attachment, Error> {
        let display_name = attachments::normalize_display_name(display_name)?;
        crate::write_scope::run(&self.connection, |tx| {
            attachments::read_attachment(tx, id)?;
            crate::attachment_revisions::merge::ensure_unmerged(tx, id)?;
            tx.execute(
                "UPDATE attachments SET display_name=?2 WHERE id=?1",
                params![id, display_name],
            )?;
            attachments::read_attachment(tx, id)
        })
    }

    /// A bounded, consistent library snapshot, including completed abandoned uploads.
    pub fn search_attachments(
        &self,
        query: &AttachmentQuery,
    ) -> Result<Vec<AttachmentSearchResult>, Error> {
        self.search_attachments_of_type(query, AttachmentBrowseType::All)
    }

    pub fn search_attachments_of_type(
        &self,
        query: &AttachmentQuery,
        file_type: AttachmentBrowseType,
    ) -> Result<Vec<AttachmentSearchResult>, Error> {
        self.search_attachments_filtered(query, file_type, &LibraryTagFilter::default())
    }

    pub fn search_attachments_filtered(
        &self,
        query: &AttachmentQuery,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<AttachmentSearchResult>, Error> {
        self.search_attachment_rows(
            query,
            file_type,
            filter,
            attachment_retention::read_usages_for,
        )
    }

    /// Desktop results include the protection reasons and active File state without
    /// calculating disk usage for historical payloads.
    pub fn search_attachments_with_protections(
        &self,
        query: &AttachmentQuery,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<AttachmentSearchResult<AttachmentProtectionSummary>>, Error> {
        self.search_attachment_rows(
            query,
            file_type,
            filter,
            attachment_retention::read_protection_summaries,
        )
    }

    fn search_attachment_rows<Usage>(
        &self,
        query: &AttachmentQuery,
        file_type: AttachmentBrowseType,
        filter: &LibraryTagFilter,
        read_usages: impl Fn(
            &Connection,
            &[Attachment],
        ) -> Result<std::collections::HashMap<String, Usage>, Error>,
    ) -> Result<Vec<AttachmentSearchResult<Usage>>, Error> {
        self.prepare_discovery()?;
        // `run` joins an enclosing read snapshot instead of opening a second transaction.
        crate::read_scope::run(&self.connection, |tx| {
            let ticket = query
                .ticket
                .as_deref()
                .map(|reference| relationships::id(tx, reference))
                .transpose()?;
            let search = query.search.trim();
            let mut values: Vec<Value> = vec![
                query.limit.min(1000).into(),
                query.offset.into(),
                file_type.key().to_owned().into(),
            ];
            let (with_clause, is_related_column, order_by) = if let Some(ticket_id) = ticket {
                values.push(ticket_id.into());
                let ticket_param = values.len();
                (
                    format!(
                        "WITH related_sources AS MATERIALIZED (
                SELECT ?{ticket_param} AS id
                UNION SELECT id FROM activities WHERE ticket_id=?{ticket_param}
                UNION SELECT document_id FROM ticket_documents WHERE ticket_id=?{ticket_param}
                UNION SELECT target_id FROM context_mentions WHERE source_id=?{ticket_param}
                UNION SELECT supporting_document_id FROM activities WHERE ticket_id=?{ticket_param}
             ), related AS MATERIALIZED (
                SELECT attachment_id FROM ticket_attachments WHERE ticket_id=?{ticket_param}
                UNION SELECT attachment_id FROM embedded_attachments WHERE source_id IN (SELECT id FROM related_sources)
             ) "
                    ),
                    "a.id IN (SELECT attachment_id FROM related WHERE attachment_id IS NOT NULL) AS is_related",
                    "ORDER BY is_related DESC, a.rowid DESC",
                )
            } else {
                (String::new(), "0 AS is_related", "ORDER BY a.rowid DESC")
            };
            let search_clause = if search.is_empty() {
                String::new()
            } else {
                values.push(search.to_owned().into());
                let search_param = values.len();
                format!(
                    " AND (instr(lower(a.display_name), lower(?{search_param})) > 0
                OR instr(lower(a.original_filename), lower(?{search_param})) > 0
                OR instr(lower(a.kind), lower(?{search_param})) > 0
                OR instr(lower(a.id), lower(?{search_param})) > 0
                OR instr(CAST(a.size_bytes AS TEXT), ?{search_param}) > 0
                OR EXISTS (SELECT 1 FROM drive_references d WHERE d.attachment_id=a.id
                    AND (instr(lower(d.file_id), lower(?{search_param})) > 0
                        OR instr(lower(json_extract(d.metadata, '$.name')), lower(?{search_param})) > 0
                        OR instr(lower(json_extract(d.metadata, '$.mime_type')), lower(?{search_param})) > 0)))"
                )
            };
            let state_clause = match query.state {
                AttachmentState::All => String::new(),
                AttachmentState::InUse => format!(" AND {ATTACHMENT_IS_USED}"),
                AttachmentState::Unused => {
                    format!(" AND {ATTACHMENT_IS_UNUSED} AND a.quarantined=0")
                }
                AttachmentState::Quarantined => {
                    " AND a.quarantined=1 AND a.purge_state<>'purged'".to_owned()
                }
            };
            let tags = filter.conditions(TagCollection::Files, "a", &mut values)?;
            let mut statement = tx.prepare_cached(&format!(
                "{with_clause}SELECT {}, {is_related_column},
                    o.last_opened_at, {ATTACHMENT_TAGS_COLUMN}
             FROM attachments a LEFT JOIN attachment_opens o ON o.attachment_id = a.id
             WHERE NOT EXISTS (SELECT 1 FROM active_attachment_merges m WHERE m.source_id=a.id){search_clause}{state_clause}
             AND (?3 = 'all' OR attachment_browse_type(a.original_filename) = ?3){tags}
             {order_by} LIMIT ?1 OFFSET ?2",
                attachments::ATTACHMENT_COLUMNS
            ))?;
            let rows = statement
                .query_map(params_from_iter(values), |row| {
                    Ok((
                        attachments::attachment_row(row)?,
                        row.get::<_, bool>(10)?,
                        row.get::<_, Option<String>>(11)?,
                        attachment_tags_from_row(row)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let files: Vec<Attachment> = rows.iter().map(|(file, _, _, _)| file.clone()).collect();
            let mut usages = read_usages(tx, &files)?;
            let missing = crate::attachment_previews::snapshots_missing(tx, &files);
            let results = rows
                .into_iter()
                .zip(missing)
                .map(
                    |((attachment, related, last_opened_at, tags), is_missing)| {
                        let usage = usages.remove(&attachment.id).ok_or_else(|| {
                            Error::Attachment(format!(
                                "missing usage summary for attachment '{}'",
                                attachment.id
                            ))
                        })?;
                        Ok(AttachmentSearchResult {
                            missing: is_missing,
                            usage,
                            attachment,
                            tags,
                            related,
                            last_opened_at,
                        })
                    },
                )
                .collect::<Result<Vec<_>, Error>>()?;
            Ok(results)
        })
    }
}
