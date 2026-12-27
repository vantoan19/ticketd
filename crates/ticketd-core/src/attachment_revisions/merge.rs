use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported_with_omissions(
    "attachment_merges",
    "source_id, target_id, revision_id, previous_revision, frozen_revision, uploaded_at, tags, created_at, undone_at",
    &[(
        "request_id",
        "an operation receipt used to make merge retries idempotent",
    )],
    Moves,
).legacy_export_order(6)]);

use std::fs;

use super::{
    AttachmentRevision, active_file, history, payload_directory, publish_payload,
    selected_revision, stage_payload,
};
use crate::{Attachment, Error, Workspace, attachments, change_token, write_scope};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedAttachmentSource {
    pub id: String,
    pub uploaded_at: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentMerge {
    pub source_id: String,
    pub target_id: String,
    pub revision_id: String,
    workspace_generation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Merge {
    pub(crate) source: MergedAttachmentSource,
    pub(crate) target_id: String,
    pub(crate) revision_id: String,
    pub(crate) previous_revision: String,
    pub(crate) frozen_revision: String,
    pub(crate) created_at: String,
    pub(crate) undone_at: Option<String>,
    pub(crate) request_id: String,
}

const COLUMNS: &str = "source_id, target_id, revision_id, previous_revision, frozen_revision,
                       uploaded_at, tags, created_at, undone_at, request_id";

pub(crate) fn migrate(tx: &Connection) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE attachment_merges (
           source_id TEXT NOT NULL REFERENCES attachments(id),
           target_id TEXT NOT NULL REFERENCES attachments(id),
           revision_id TEXT NOT NULL,
           previous_revision TEXT NOT NULL,
           frozen_revision TEXT NOT NULL,
           uploaded_at TEXT,
           tags TEXT NOT NULL CHECK(json_valid(tags)),
           created_at TEXT NOT NULL,
           undone_at TEXT,
           request_id TEXT NOT NULL,
           PRIMARY KEY (target_id, revision_id),
           CHECK (source_id <> target_id)
         );
         CREATE INDEX attachment_merges_source ON attachment_merges(source_id, created_at, revision_id);
         CREATE INDEX attachment_merges_request ON attachment_merges(request_id);
         CREATE VIEW active_attachment_merges AS SELECT m.* FROM attachment_merges m
           WHERE m.undone_at IS NULL AND NOT EXISTS (
             SELECT 1 FROM attachment_merges later WHERE later.source_id = m.source_id
               AND (later.created_at, later.revision_id) > (m.created_at, m.revision_id)
           );",
    )?;
    change_token::track(tx, "attachment_merges")
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Merge> {
    let encoded: String = row.get(6)?;
    let tags = serde_json::from_str(&encoded).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(Merge {
        source: MergedAttachmentSource {
            id: row.get(0)?,
            uploaded_at: row.get(5)?,
            tags,
        },
        target_id: row.get(1)?,
        revision_id: row.get(2)?,
        previous_revision: row.get(3)?,
        frozen_revision: row.get(4)?,
        created_at: row.get(7)?,
        undone_at: row.get(8)?,
        request_id: row.get(9)?,
    })
}

pub(crate) fn active(tx: &Connection, id: &str) -> Result<Option<Merge>, Error> {
    Ok(tx
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM active_attachment_merges WHERE source_id=?1"
        ))?
        .query_row([id], read)
        .optional()?)
}

pub(crate) fn is_frozen(tx: &Connection, source: &str, revision: &str) -> Result<bool, Error> {
    Ok(tx
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM attachment_merges WHERE source_id=?1 AND frozen_revision=?2)",
        )?
        .query_row(params![source, revision], |row| row.get(0))?)
}

pub(crate) fn all(tx: &Connection) -> Result<Vec<Merge>, Error> {
    let mut statement = tx.prepare(&format!(
        "SELECT {COLUMNS} FROM attachment_merges ORDER BY created_at,revision_id"
    ))?;
    Ok(statement.query_map([], read)?.collect::<Result<_, _>>()?)
}

pub(crate) fn visible_history(
    tx: &Connection,
    file: &Attachment,
) -> Result<Vec<AttachmentRevision>, Error> {
    let mut statement = tx.prepare(&format!(
        "SELECT {COLUMNS} FROM attachment_merges WHERE target_id=?1 OR source_id=?1"
    ))?;
    let merges = statement
        .query_map([&file.id], read)?
        .collect::<Result<Vec<_>, _>>()?;
    let mut entries = Vec::new();
    for mut revision in history(tx, file)?
        .into_iter()
        .map(|revision| revision.entry)
    {
        if let Some(merge) = merges
            .iter()
            .find(|merge| merge.target_id == file.id && merge.revision_id == revision.id)
        {
            if merge.undone_at.is_some() && !revision.current {
                continue;
            }
            revision.merged_source = Some(merge.source.clone());
        }
        if !revision.current
            && merges
                .iter()
                .any(|merge| merge.source.id == file.id && merge.frozen_revision == revision.id)
        {
            continue;
        }
        entries.push(revision);
    }
    Ok(entries)
}

pub(crate) fn ensure_unmerged(tx: &Connection, file: &str) -> Result<(), Error> {
    if active(tx, file)?.is_some() {
        return Err(Error::Attachment(
            "This file was merged and its links open the kept bytes.".into(),
        ));
    }
    Ok(())
}

impl Merge {
    pub(crate) fn valid(&self) -> bool {
        let guid = crate::sync_files::is_guid;
        guid(&self.source.id)
            && guid(&self.target_id)
            && self.source.id != self.target_id
            && guid(&self.revision_id)
            && guid(&self.request_id)
            && guid(&self.previous_revision)
            && guid(&self.frozen_revision)
            && chrono::DateTime::parse_from_rfc3339(&self.created_at).is_ok()
            && self
                .undone_at
                .as_deref()
                .is_none_or(|at| chrono::DateTime::parse_from_rfc3339(at).is_ok())
    }

    pub(crate) fn store(&self, tx: &Connection) -> Result<bool, Error> {
        Ok(tx.execute(
            "INSERT INTO attachment_merges(source_id,target_id,revision_id,previous_revision,frozen_revision,uploaded_at,tags,created_at,undone_at,request_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(target_id,revision_id) DO UPDATE SET undone_at=excluded.undone_at
               WHERE attachment_merges.source_id=excluded.source_id
                 AND attachment_merges.request_id=excluded.request_id
                 AND attachment_merges.undone_at IS NULL AND excluded.undone_at IS NOT NULL",
            params![self.source.id,self.target_id,self.revision_id,self.previous_revision,self.frozen_revision,
                self.source.uploaded_at,serde_json::to_string(&self.source.tags)?,self.created_at,self.undone_at,self.request_id],
        )? > 0)
    }

    fn result(&self, tx: &Connection) -> Result<AttachmentMerge, Error> {
        Ok(AttachmentMerge {
            source_id: self.source.id.clone(),
            target_id: self.target_id.clone(),
            revision_id: self.revision_id.clone(),
            workspace_generation: crate::chats::journal::workspace_generation(tx)?,
        })
    }
}

fn time() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl Workspace {
    pub fn merge_attachment(
        &mut self,
        source: &str,
        target: &str,
        agent: Option<&str>,
    ) -> Result<AttachmentMerge, Error> {
        self.merge_attachment_with_request(source, target, &Uuid::new_v4().to_string(), agent)
    }

    pub fn merge_attachment_with_request(
        &mut self,
        source: &str,
        target: &str,
        request: &str,
        agent: Option<&str>,
    ) -> Result<AttachmentMerge, Error> {
        let request_id = Uuid::parse_str(request)
            .map_err(|_| Error::Attachment("Use a UUID for the merge request ID.".into()))?
            .to_string();
        if source == target {
            return Err(Error::Attachment(
                "Choose another file to merge into.".into(),
            ));
        }
        write_merges(self, |tx, root, published| {
            if let Some(existing) = tx
                .query_row(
                    &format!("SELECT {COLUMNS} FROM attachment_merges WHERE request_id=?1 ORDER BY created_at, revision_id LIMIT 1"),
                    [&request_id],
                    read,
                )
                .optional()?
            {
                if existing.source.id != source || existing.target_id != target {
                    return Err(Error::Attachment(
                        "This request ID belongs to another merge.".into(),
                    ));
                }
                return existing.result(tx);
            }
            ensure_unmerged(tx, source)?;
            let source = active_file(tx, source)?;
            let target = active_file(tx, target)?;
            merge_files(tx, root, source, target, request_id, agent, published)
        })
    }

    /// Unmerge this specific operation. Kept links already copied from it remain readable.
    pub fn undo_attachment_merge(&mut self, result: &AttachmentMerge) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let _lock = attachments::lock_uploads(&root)?;
        write_scope::run(&self.connection, |tx| {
            if result.workspace_generation != crate::chats::journal::workspace_generation(tx)? {
                return Err(Error::Attachment(
                    "This merge belongs to a previous Workspace.".into(),
                ));
            }
            let mut merge = active(tx, &result.source_id)?
                .filter(|row| {
                    row.target_id == result.target_id && row.revision_id == result.revision_id
                })
                .ok_or_else(|| Error::Attachment("This merge has already changed.".into()))?;
            let file = attachments::read_attachment(tx, &result.source_id)?;
            let before =
                selected_revision(tx, &file, Some(&merge.previous_revision), None)?.snapshot(file);
            attachments::validate_attachment_bytes(tx, &before)?;
            merge.undone_at = Some(time());
            merge.store(tx)?;
            super::set_current(tx, &before)?;
            super::retention::clear_current(tx, &before.id, &merge.previous_revision)?;
            restore_tags(tx, &merge)?;
            Ok(())
        })
    }
}

pub(super) fn write_merges<T>(
    workspace: &Workspace,
    apply: impl FnOnce(&Connection, &std::path::Path, &mut Vec<std::path::PathBuf>) -> Result<T, Error>,
) -> Result<T, Error> {
    let root = workspace.attachment_directory()?;
    fs::create_dir_all(&root)?;
    let _lock = attachments::lock_uploads(&root)?;
    let mut published = Vec::new();
    let result = write_scope::run(&workspace.connection, |tx| apply(tx, &root, &mut published));
    if result.is_err() {
        for path in published {
            let _ = fs::remove_dir_all(path);
        }
    }
    result
}

pub(crate) fn clear_tags(tx: &Connection, id: &str) -> Result<(), Error> {
    tx.execute("DELETE FROM attachment_tags WHERE attachment_id=?1", [id])?;
    Ok(())
}

pub(crate) fn restore_tags(tx: &Connection, merge: &Merge) -> Result<(), Error> {
    for tag in &merge.source.tags {
        crate::scoped_tags::set_tag(
            tx,
            crate::scoped_tags::TagCollection::Files,
            &merge.source.id,
            tag,
            true,
            false,
        )?;
    }
    Ok(())
}

pub(super) fn merge_files(
    tx: &Connection,
    root: &std::path::Path,
    source: Attachment,
    target: Attachment,
    request_id: String,
    agent: Option<&str>,
    published: &mut Vec<std::path::PathBuf>,
) -> Result<AttachmentMerge, Error> {
    let previous = selected_revision(tx, &source, None, None)?;
    previous.store(tx, &source.id)?;
    selected_revision(tx, &target, None, None)?.store(tx, &target.id)?;
    let mut tags = tx
        .prepare("SELECT tag_name FROM attachment_tags WHERE attachment_id=?1 ORDER BY tag_name")?;
    let tags = tags
        .query_map([&source.id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let latest: Option<String> = tx.query_row(
        "SELECT max(created_at) FROM attachment_merges WHERE source_id=?1",
        [&source.id],
        |row| row.get(0),
    )?;
    let now = Utc::now();
    let created_at = latest
        .as_deref()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        .and_then(|latest| {
            latest
                .to_utc()
                .checked_add_signed(chrono::Duration::milliseconds(1))
        })
        .map_or(now, |latest| latest.max(now))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let frozen_id = Uuid::new_v4().to_string();
    let mut frozen = previous.clone();
    frozen.payload_id.clone_from(&frozen_id);
    frozen.entry.id.clone_from(&frozen_id);
    frozen.entry.label = Some(source.display_name.clone());
    frozen.entry.current = false;
    frozen.entry.first_saved_at = Some(created_at.clone());
    frozen.entry.saved_at = Some(created_at.clone());
    // Request IDs deduplicate writes. Only a fresh revision ID may issue a kept link.
    let revision_id = Uuid::new_v4().to_string();
    let mut kept = frozen.clone();
    kept.payload_id = Uuid::new_v4().to_string();
    kept.entry.id.clone_from(&revision_id);
    kept.entry.first_saved_at.clone_from(&source.added_at);
    kept.entry.saved_at.clone_from(&source.added_at);
    kept.entry.author = previous.entry.author.or(crate::RecordOrigin::capture(
        tx,
        created_at.clone(),
        agent,
        None,
    )?
    .actor);

    let revisions = [(&source, &frozen), (&target, &kept)];
    let mut staged = Vec::new();
    for (file, revision) in revisions {
        let (_, bytes) = crate::attachment_previews::open_snapshot(tx, &source)
            .map_err(|error| Error::Attachment(error.message))?;
        staged.push(stage_payload(root, &source.original_filename, bytes)?);
        revision.store(tx, &file.id)?;
    }
    let merge = Merge {
        source: MergedAttachmentSource {
            id: source.id.clone(),
            uploaded_at: source.added_at.clone(),
            tags,
        },
        target_id: target.id.clone(),
        revision_id,
        previous_revision: previous.entry.id,
        frozen_revision: frozen_id,
        created_at,
        undone_at: None,
        request_id,
    };
    merge.store(tx)?;
    clear_tags(tx, &source.id)?;
    super::set_current(tx, &frozen.snapshot(source.clone()))?;
    let result = merge.result(tx)?;
    for ((file, revision), stage) in revisions.into_iter().zip(staged) {
        let directory = root.join(payload_directory(&file.id, &revision.payload_id));
        let publication = publish_payload(&stage, root, &file.id, &revision.payload_id);
        if !stage.path().exists() {
            published.push(directory);
        }
        publication?;
    }
    Ok(result)
}
