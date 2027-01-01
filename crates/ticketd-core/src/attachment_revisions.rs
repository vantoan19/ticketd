use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported(
    "attachment_revisions",
    "attachment_id, id, payload_id, filename, size_bytes, first_saved_at, saved_at, author, label, replaced_at, expired_at",
    Moves,
).legacy_export_order(5)]);

use std::{
    fs::{self, File},
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Attachment, AttachmentKind, AttachmentPurgeState, Error, RecordOrigin, Workspace, attachments,
    backup_archive, change_token, write_scope,
};

mod duplicate_attachments;
pub(crate) use duplicate_attachments::without_version;
pub(crate) mod merge;
pub use duplicate_attachments::{DuplicateAttachmentCandidate, DuplicateAttachmentGroup};
pub(crate) mod retention;
pub use merge::{AttachmentMerge, MergedAttachmentSource};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRevision {
    pub id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub first_saved_at: Option<String>,
    pub saved_at: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_at: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired_at: Option<String>,
    pub author: Option<String>,
    pub label: Option<String>,
    pub current: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_source: Option<MergedAttachmentSource>,
    /// An Artifact version opens these exact bytes, so they never expire. Read from this
    /// Workspace's Artifacts; never stored or synced with the revision.
    #[serde(skip)]
    pub(crate) pinned: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentContentUpdate {
    pub attachment: Attachment,
    pub changed: bool,
}

/// An immutable payload held by the viewer while its Undo offer is available.
#[derive(Debug)]
pub struct AttachmentContentUndo {
    before: Attachment,
    workspace_generation: String,
    applied_locator: String,
    bytes: File,
    replacement: bool,
}

enum ReplacementUndo<'a> {
    Skip,
    Capture(Option<&'a AttachmentContentUndo>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Revision {
    pub(crate) payload_id: String,
    #[serde(flatten)]
    pub(crate) entry: AttachmentRevision,
}

/// Writes bytes to a file while computing their SHA-256 digest in one pass.
pub(crate) struct HashingWriter {
    file: File,
    hash: Sha256,
}

impl HashingWriter {
    pub(crate) fn new(file: File) -> Self {
        Self {
            file,
            hash: Sha256::new(),
        }
    }

    pub(crate) fn finish(self) -> std::io::Result<String> {
        backup_archive::sync_file(&self.file)?;
        Ok(format!("{:x}", self.hash.finalize()))
    }
}

impl Write for HashingWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hash.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

pub(crate) fn migrate(tx: &Connection) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TABLE attachment_revisions (
            attachment_id TEXT NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
            id TEXT NOT NULL,
            payload_id TEXT NOT NULL,
            filename TEXT NOT NULL,
            size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
            first_saved_at TEXT,
            saved_at TEXT,
            author TEXT,
            label TEXT,
            PRIMARY KEY (attachment_id, id)
        );
        INSERT INTO attachment_revisions
          SELECT a.id, a.id, a.id, a.original_filename, a.size_bytes,
                 a.added_at, a.added_at,
                 (SELECT actor FROM record_origins WHERE kind = 'attachment' AND record_id = a.id
                  ORDER BY created_at LIMIT 1), 'v1'
          FROM attachments a WHERE kind = 'local_snapshot';",
    )?;
    change_token::track(tx, "attachment_revisions")
}

pub(crate) fn payload_directory(attachment_id: &str, payload_id: &str) -> String {
    if attachment_id == payload_id {
        attachment_id.to_owned()
    } else {
        format!("revision-{attachment_id}-{payload_id}")
    }
}

pub(crate) fn managed_directory(attachment: &Attachment) -> Option<&str> {
    let (directory, tail) = attachment.locator.split_once("/bytes/")?;
    if tail != attachment.original_filename
        || !attachments::valid_filename(tail)
        || Uuid::parse_str(&attachment.id).is_err()
    {
        return None;
    }
    (directory == attachment.id
        || directory
            .strip_prefix(&format!("revision-{}-", attachment.id))
            .is_some_and(|id| Uuid::parse_str(id).is_ok()))
    .then_some(directory)
}

pub(crate) fn expired_revision() -> Error {
    Error::Attachment("This file revision has expired.".into())
}

impl Revision {
    pub(crate) fn expired(&self) -> bool {
        !self.entry.current
            && self.entry.label.is_none()
            && !self.entry.pinned
            && self.entry.expired_at.is_some()
    }

    pub(crate) fn available(&self) -> bool {
        !self.expired() && retention::age_expiry(&self.entry, Utc::now()).is_none()
    }

    pub(crate) fn ensure_available(&self) -> Result<(), Error> {
        if !self.available() {
            return Err(expired_revision());
        }
        Ok(())
    }

    pub(crate) fn locator(&self, attachment_id: &str) -> String {
        format!(
            "{}/bytes/{}",
            payload_directory(attachment_id, &self.payload_id),
            self.entry.filename
        )
    }

    pub(crate) fn snapshot(&self, mut file: Attachment) -> Attachment {
        file.locator = self.locator(&file.id);
        file.original_filename.clone_from(&self.entry.filename);
        file.size_bytes = Some(self.entry.size_bytes);
        file
    }

    pub(crate) fn store(&self, tx: &Connection, attachment_id: &str) -> Result<(), Error> {
        let entry = &self.entry;
        let updated = tx.prepare_cached(
            "INSERT INTO attachment_revisions
                (attachment_id, id, payload_id, filename, size_bytes, first_saved_at, saved_at, author, label, replaced_at, expired_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(attachment_id, id) DO UPDATE SET payload_id = excluded.payload_id,
                filename = excluded.filename, size_bytes = excluded.size_bytes, saved_at = excluded.saved_at,
                label = COALESCE(attachment_revisions.label, excluded.label),
                replaced_at = CASE WHEN payload_id = excluded.payload_id THEN
                    COALESCE(attachment_revisions.replaced_at, excluded.replaced_at) ELSE excluded.replaced_at END,
                expired_at = CASE WHEN payload_id = excluded.payload_id THEN
                    COALESCE(attachment_revisions.expired_at, excluded.expired_at) ELSE excluded.expired_at END
             WHERE payload_id != excluded.payload_id OR (label IS NULL AND excluded.label IS NOT NULL)
                OR (replaced_at IS NULL AND excluded.replaced_at IS NOT NULL)
                OR (expired_at IS NULL AND excluded.expired_at IS NOT NULL)",
        )?.execute(
            params![attachment_id, entry.id, self.payload_id, entry.filename, entry.size_bytes,
                entry.first_saved_at, entry.saved_at, entry.author, entry.label, entry.replaced_at, entry.expired_at],
        )?;
        if updated > 0
            && entry.expired_at.is_some()
            && crate::attachment_previews::is_live_html_name(&entry.filename)
        {
            crate::attachment_previews::authorization::drain_delivery(tx)?;
        }
        Ok(())
    }
}

pub(crate) const REVISION_QUERY: &str =
    "SELECT r.id, r.payload_id, r.filename, r.size_bytes, r.first_saved_at, r.saved_at,
            COALESCE(r.author, CASE WHEN r.id = ?1 THEN
                (SELECT actor FROM record_origins WHERE kind = 'attachment' AND record_id = ?1
                 ORDER BY created_at LIMIT 1) END), r.label, r.replaced_at, r.expired_at
     FROM attachment_revisions r WHERE r.attachment_id = ?1";

pub(crate) fn revision_from_row(row: &Row<'_>) -> rusqlite::Result<Revision> {
    Ok(Revision {
        payload_id: row.get(1)?,
        entry: AttachmentRevision {
            id: row.get(0)?,
            filename: row.get(2)?,
            size_bytes: row.get(3)?,
            first_saved_at: row.get(4)?,
            saved_at: row.get(5)?,
            replaced_at: row.get(8)?,
            expired_at: row.get(9)?,
            author: row.get(6)?,
            label: row.get(7)?,
            current: false,
            merged_source: None,
            pinned: false,
        },
    })
}

fn legacy_revision(tx: &Connection, file: &Attachment) -> Result<Revision, Error> {
    Ok(Revision {
        payload_id: file.id.clone(),
        entry: AttachmentRevision {
            id: file.id.clone(), filename: file.original_filename.clone(),
            size_bytes: file.size_bytes.unwrap_or_default(), first_saved_at: file.added_at.clone(),
            saved_at: file.added_at.clone(),
            replaced_at: None,
            expired_at: None,
            author: tx.query_row(
                "SELECT (SELECT actor FROM record_origins WHERE kind = 'attachment' AND record_id = ?1
                 ORDER BY created_at LIMIT 1)", [&file.id], |row| row.get(0),
            )?,
            label: None, current: true, merged_source: None, pinned: false,
        },
    })
}

pub(crate) fn mark_current(revision: &mut Revision, file: &Attachment) {
    revision.entry.current = revision.locator(&file.id) == file.locator;
    if revision.entry.current || revision.entry.label.is_some() || revision.entry.pinned {
        revision.entry.expired_at = None;
    }
}

pub(crate) fn history(tx: &Connection, file: &Attachment) -> Result<Vec<Revision>, Error> {
    if file.kind != AttachmentKind::LocalSnapshot {
        return Ok(Vec::new());
    }
    let mut statement = tx.prepare_cached(&format!(
        "{REVISION_QUERY} ORDER BY r.saved_at DESC, r.id DESC"
    ))?;
    let mut revisions = statement
        .query_map([&file.id], revision_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    if revisions.is_empty() {
        revisions.push(legacy_revision(tx, file)?);
    }
    let pinned = crate::artifacts::protected_payloads(tx, &file.id)?;
    for revision in &mut revisions {
        revision.entry.pinned = pinned.contains(&revision.payload_id);
        mark_current(revision, file);
    }
    revisions.sort_by_key(|revision| !revision.entry.current);
    Ok(revisions)
}

/// Resolve one saved revision in the caller's snapshot. Preview delivery uses
/// this while it holds the writer lock, so it must never recover an upload here.
pub(crate) fn read_revision_snapshot(
    tx: &Connection,
    id: &str,
    revision_id: &str,
) -> Result<Attachment, Error> {
    let file = attachments::read_attachment(tx, id)?;
    recorded_revision(tx, file, revision_id)?.ok_or_else(expired_revision)
}

fn locator_parts<'a>(attachment_id: &str, locator: &'a str) -> Option<(&'a str, &'a str)> {
    let (directory, filename) = locator.split_once("/bytes/")?;
    let payload_id = if directory == attachment_id {
        directory
    } else {
        directory
            .strip_prefix("revision-")?
            .strip_prefix(attachment_id)?
            .strip_prefix('-')?
    };
    Some((payload_id, filename))
}

fn has_recorded_revisions(tx: &Connection, id: &str) -> Result<bool, Error> {
    Ok(tx
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM attachment_revisions WHERE attachment_id = ?1)",
        )?
        .query_row([id], |row| row.get(0))?)
}

fn find_revision_by_id(
    tx: &Connection,
    file: &Attachment,
    revision_id: &str,
) -> Result<Option<Revision>, Error> {
    if file.kind != AttachmentKind::LocalSnapshot {
        return Ok(None);
    }
    let revision = tx
        .prepare_cached(&format!("{REVISION_QUERY} AND r.id = ?2"))?
        .query_row(params![&file.id, revision_id], revision_from_row)
        .optional()?;
    let revision = match revision {
        Some(revision) => Some(revision),
        None if file.id == revision_id && !has_recorded_revisions(tx, &file.id)? => {
            Some(legacy_revision(tx, file)?)
        }
        None => None,
    };
    Ok(revision.map(|mut revision| {
        mark_current(&mut revision, file);
        revision
    }))
}

fn find_revision_by_locator(
    tx: &Connection,
    file: &Attachment,
    target_locator: &str,
) -> Result<Option<Revision>, Error> {
    if file.kind != AttachmentKind::LocalSnapshot {
        return Ok(None);
    }
    let Some((payload_id, filename)) = locator_parts(&file.id, target_locator) else {
        return Ok(history(tx, file)?
            .into_iter()
            .find(|revision| revision.locator(&file.id) == target_locator));
    };
    let revision = tx
        .prepare_cached(&format!(
            "{REVISION_QUERY} AND r.payload_id = ?2 AND r.filename = ?3
             ORDER BY r.saved_at DESC, r.id DESC LIMIT 1"
        ))?
        .query_row(params![&file.id, payload_id, filename], revision_from_row)
        .optional()?;
    let revision = match revision {
        Some(revision) if revision.locator(&file.id) == target_locator => Some(revision),
        None if !has_recorded_revisions(tx, &file.id)? => {
            let legacy = legacy_revision(tx, file)?;
            (legacy.locator(&file.id) == target_locator).then_some(legacy)
        }
        _ => None,
    };
    Ok(revision.map(|mut revision| {
        mark_current(&mut revision, file);
        revision
    }))
}

fn resolve_pin_for_availability(
    tx: &Connection,
    file: &Attachment,
    revision: &mut Revision,
) -> Result<(), Error> {
    // Current, kept, and unexpired automatic revisions are available whether pinned or not.
    if revision.entry.current
        || revision.entry.label.is_some()
        || (revision.entry.expired_at.is_none()
            && retention::age_expiry(&revision.entry, Utc::now()).is_none())
    {
        return Ok(());
    }
    if crate::artifacts::protected_payloads(tx, &file.id)?.contains(&revision.payload_id) {
        revision.entry.pinned = true;
        mark_current(revision, file);
    }
    Ok(())
}

/// One recorded revision as an installable snapshot, or `None` once it has expired.
fn recorded_revision(
    tx: &Connection,
    file: Attachment,
    revision_id: &str,
) -> Result<Option<Attachment>, Error> {
    let mut revision = find_revision_by_id(tx, &file, revision_id)?
        .ok_or_else(|| Error::NotFound(revision_id.to_owned()))?;
    resolve_pin_for_availability(tx, &file, &mut revision)?;
    Ok(revision.available().then(|| revision.snapshot(file)))
}

pub(crate) fn kept_revision(
    tx: &Connection,
    file: &Attachment,
    version: &str,
) -> Result<Revision, Error> {
    if file.kind != AttachmentKind::LocalSnapshot {
        return Err(Error::Attachment(
            "Keep this revision before copying a link to it.".into(),
        ));
    }
    let mut revision = tx
        .prepare_cached(&format!(
            "{REVISION_QUERY} AND r.id = ?2 AND r.label IS NOT NULL"
        ))?
        .query_row(params![&file.id, version], revision_from_row)
        .optional()?
        .ok_or_else(|| {
            Error::Attachment("Keep this revision before copying a link to it.".into())
        })?;
    mark_current(&mut revision, file);
    Ok(revision)
}

/// The revision an Artifact member may pin: the current one, or the one named.
pub(crate) fn pinnable_revision(
    tx: &Connection,
    id: &str,
    revision_id: Option<&str>,
) -> Result<(Attachment, Revision), Error> {
    merge::ensure_unmerged(tx, id)?;
    let file = attachments::read_attachment(tx, id)?;
    if file.kind != AttachmentKind::LocalSnapshot {
        return Err(Error::Artifact(format!(
            "'{}' is a live external file; download it and save the member from that path, so ticketd keeps a managed snapshot",
            file.display_name
        )));
    }
    if file.quarantined || file.purge_state != AttachmentPurgeState::Retained {
        return Err(Error::Artifact(format!(
            "File {id} is quarantined or purged; restore it before saving it in an Artifact"
        )));
    }
    let mut revision = match revision_id {
        Some(wanted) => find_revision_by_id(tx, &file, wanted)?,
        None => find_revision_by_locator(tx, &file, &file.locator)?,
    }
    .ok_or_else(|| Error::Artifact(format!("File {id} has no such revision")))?;
    resolve_pin_for_availability(tx, &file, &mut revision)?;
    revision.ensure_available()?;
    Ok((file, revision))
}

fn active_file(tx: &Connection, id: &str) -> Result<Attachment, Error> {
    merge::ensure_unmerged(tx, id)?;
    let file = attachments::read_attachment(tx, id)?;
    if file.uploaded_copy {
        reject_drive_upload_content_change(tx, id)?;
    }
    if file.kind != AttachmentKind::LocalSnapshot
        || file.quarantined
        || file.purge_state != AttachmentPurgeState::Retained
    {
        return Err(Error::Attachment(
            "Only active workspace-stored files can be replaced.".into(),
        ));
    }
    Ok(file)
}

fn reject_drive_upload_content_change(tx: &Connection, id: &str) -> Result<(), Error> {
    let drive_upload: bool = tx.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM drive_upload_operations u
            JOIN attachments a ON a.id = u.attachment_id
            WHERE a.id = ?1 AND a.kind = 'external_reference'
                AND json_extract(u.operation, '$.state') = 'completed'
        )",
        [id],
        |row| row.get(0),
    )?;
    if drive_upload {
        return Err(Error::Attachment(
            "Content is read-only in ticketd. Open it in Drive to edit.".into(),
        ));
    }
    Ok(())
}

pub(crate) fn selected_revision(
    tx: &Connection,
    file: &Attachment,
    revision_id: Option<&str>,
    expected_locator: Option<&str>,
) -> Result<Revision, Error> {
    let mut revision = match revision_id {
        Some(id) => find_revision_by_id(tx, file, id)?,
        None => find_revision_by_locator(tx, file, &file.locator)?,
    }
    .ok_or_else(|| Error::Attachment("This revision is no longer available.".into()))?;
    resolve_pin_for_availability(tx, file, &mut revision)?;
    revision.ensure_available()?;
    if expected_locator.is_some_and(|locator| locator != revision.locator(&file.id)) {
        return Err(Error::Attachment(
            "The selected version changed. Open it again before continuing.".into(),
        ));
    }
    Ok(revision)
}

fn keep_label(label: &str) -> Result<String, Error> {
    let label = label.trim();
    if label.is_empty() {
        return Err(Error::Attachment(
            "Enter a name for the kept version.".into(),
        ));
    }
    Ok(label.to_owned())
}

fn stage_payload(root: &Path, filename: &str, mut input: File) -> Result<tempfile::TempDir, Error> {
    let stage = tempfile::Builder::new()
        .prefix(".upload-")
        .tempdir_in(root)?;
    let bytes = stage.path().join("bytes");
    fs::create_dir(&bytes)?;
    let mut output = File::create(bytes.join(filename))?;
    std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(stage)
}

fn publish_payload(
    stage: &tempfile::TempDir,
    root: &Path,
    attachment_id: &str,
    payload_id: &str,
) -> Result<(), Error> {
    attachments::sync_directory(&stage.path().join("bytes"))?;
    attachments::sync_directory(stage.path())?;
    fs::rename(
        stage.path(),
        root.join(payload_directory(attachment_id, payload_id)),
    )?;
    attachments::sync_directory(root)
}

fn keep_revision(
    tx: &Connection,
    root: &Path,
    file: &Attachment,
    source: Revision,
    label: String,
    agent: Option<&str>,
) -> Result<AttachmentRevision, Error> {
    let (_, bytes) = crate::attachment_previews::open_snapshot(tx, &source.snapshot(file.clone()))
        .map_err(|error| Error::Attachment(error.message))?;
    let stage = stage_payload(root, &source.entry.filename, bytes)?;
    // A newly uploaded file's first history entry may still be implicit.
    selected_revision(tx, file, None, None)?.store(tx, &file.id)?;
    let payload_id = Uuid::new_v4().to_string();
    let saved_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let kept = Revision {
        entry: AttachmentRevision {
            id: payload_id.clone(),
            filename: source.entry.filename,
            size_bytes: source.entry.size_bytes,
            first_saved_at: Some(saved_at.clone()),
            author: RecordOrigin::capture(tx, saved_at.clone(), agent, None)?.actor,
            saved_at: Some(saved_at),
            replaced_at: None,
            expired_at: None,
            label: Some(label),
            current: false,
            merged_source: None,
            pinned: false,
        },
        payload_id,
    };
    kept.store(tx, &file.id)?;
    publish_payload(&stage, root, &file.id, &kept.payload_id)?;
    Ok(kept.entry)
}

impl Workspace {
    /// Resolve a viewer byte target against the file's recorded history.
    pub(crate) fn attachment_content(&self, id: &str) -> Result<Attachment, Error> {
        if id.starts_with("ticketd://attachment/") {
            return self.resolve_attachment_uri(id);
        }
        match id.split_once('~') {
            Some((file, revision)) => self.revision_snapshot(file, revision),
            None => self.attachment(id),
        }
    }

    pub fn attachment_history(&self, id: &str) -> Result<Vec<AttachmentRevision>, Error> {
        self.prepare_known_file(id)?;
        self.read(|_| {
            let file = attachments::read_attachment(&self.connection, id)?;
            let mut history = merge::visible_history(&self.connection, &file)?;
            let now = Utc::now();
            // Report the deadline even if upkeep has not yet recorded expiry for sync.
            for revision in &mut history {
                retention::apply_age_expiry(revision, now);
            }
            Ok(history)
        })
    }

    pub fn attachment_revision_path(&self, id: &str, revision_id: &str) -> Result<PathBuf, Error> {
        let snapshot = self.revision_snapshot(id, revision_id)?;
        attachments::validate_attachment_bytes(&self.connection, &snapshot)
    }

    /// Keep a separate immutable payload without moving the file's current pointer.
    pub fn keep_attachment_version(
        &mut self,
        id: &str,
        revision_id: Option<&str>,
        label: &str,
        expected_locator: Option<&str>,
        agent: Option<&str>,
    ) -> Result<AttachmentRevision, Error> {
        let label = keep_label(label)?;
        let root = self.attachment_directory()?;
        fs::create_dir_all(&root)?;
        let _lock = attachments::lock_uploads(&root)?;
        write_scope::run(&self.connection, |tx| {
            let file = active_file(tx, id)?;
            let source = selected_revision(tx, &file, revision_id, expected_locator)?;
            keep_revision(tx, &root, &file, source, label, agent)
        })
    }

    pub(crate) fn revision_snapshot(
        &self,
        id: &str,
        revision_id: &str,
    ) -> Result<Attachment, Error> {
        self.prepare_known_file(id)?;
        crate::read_scope::run(&self.connection, |tx| {
            read_revision_snapshot(tx, id, revision_id)
        })
    }

    /// The recorded state of one revision, read directly, or `None` when there is nothing
    /// to install: the File is no longer registered or the revision has expired. Unlike
    /// `revision_snapshot` it never recovers interrupted uploads, so a sync download cannot
    /// register an unrelated upload or take the upload lock.
    pub(crate) fn recorded_revision_snapshot(
        &self,
        id: &str,
        revision_id: &str,
    ) -> Result<Option<Attachment>, Error> {
        self.read(|_| {
            if !self.attachment_registered(id)? {
                return Ok(None);
            }
            let file = attachments::read_attachment(&self.connection, id)?;
            recorded_revision(&self.connection, file, revision_id)
        })
    }

    pub fn update_attachment_content(
        &mut self,
        id: &str,
        source: &Path,
        agent: Option<&str>,
    ) -> Result<AttachmentContentUpdate, Error> {
        Ok(self
            .update_attachment_content_with_clock(
                id,
                source,
                agent,
                None,
                ReplacementUndo::Skip,
                Utc::now,
            )?
            .0)
    }

    pub fn update_attachment_content_and_keep(
        &mut self,
        id: &str,
        source: &Path,
        label: &str,
        agent: Option<&str>,
    ) -> Result<AttachmentContentUpdate, Error> {
        Ok(self
            .update_attachment_content_with_clock(
                id,
                source,
                agent,
                Some(keep_label(label)?),
                ReplacementUndo::Skip,
                Utc::now,
            )?
            .0)
    }

    pub fn update_attachment_content_with_undo(
        &mut self,
        id: &str,
        source: &Path,
        agent: Option<&str>,
        previous_undo: Option<&AttachmentContentUndo>,
    ) -> Result<(AttachmentContentUpdate, Option<AttachmentContentUndo>), Error> {
        self.update_attachment_content_with_clock(
            id,
            source,
            agent,
            None,
            ReplacementUndo::Capture(previous_undo),
            Utc::now,
        )
    }

    #[doc(hidden)]
    pub fn update_attachment_content_at(
        &mut self,
        id: &str,
        source: &Path,
        agent: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<AttachmentContentUpdate, Error> {
        Ok(self
            .update_attachment_content_with_clock(
                id,
                source,
                agent,
                None,
                ReplacementUndo::Skip,
                || now,
            )?
            .0)
    }

    fn update_attachment_content_with_clock(
        &mut self,
        id: &str,
        source: &Path,
        agent: Option<&str>,
        label: Option<String>,
        undoable: ReplacementUndo<'_>,
        clock: impl FnOnce() -> DateTime<Utc>,
    ) -> Result<(AttachmentContentUpdate, Option<AttachmentContentUndo>), Error> {
        // Reject a completed Drive upload before opening or staging the replacement.
        reject_drive_upload_content_change(&self.connection, id)?;
        crate::browser_use::refuse_picture(source)?;
        let filename = source
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| attachments::valid_filename(name))
            .ok_or_else(|| Error::Attachment("Choose a file with a valid filename.".into()))?;
        let mut input = File::open(source)?;
        let metadata = input.metadata()?;
        if !metadata.is_file() {
            return Err(Error::Attachment("Choose a regular file.".into()));
        }
        let limit = self.attachment_upload_limit()?;
        if metadata.len() > limit {
            return Err(attachments::upload_limit_error(limit));
        }
        let root = self.attachment_directory()?;
        fs::create_dir_all(&root)?;
        let stage = tempfile::Builder::new()
            .prefix(".upload-")
            .tempdir_in(&root)?;
        let bytes = stage.path().join("bytes");
        fs::create_dir(&bytes)?;
        let staged_file = bytes.join(filename);
        let mut output = HashingWriter::new(File::create(&staged_file)?);
        let size = attachments::copy_upload(
            &mut input,
            &mut output,
            limit,
            metadata.len(),
            &mut |_, _| true,
        )?;
        let hash = output.finish()?;
        let _lock = attachments::lock_uploads(&root)?;

        let (updated, superseded, undo) = write_scope::run(&self.connection, |tx| {
            let file = active_file(tx, id)?;
            let (existing_path, mut existing) =
                crate::attachment_previews::open_snapshot(tx, &file)
                    .map_err(|error| Error::Attachment(error.message))?;
            if file.size_bytes == Some(size) && backup_archive::digest(&mut existing)? == hash {
                if let Some(label) = label {
                    let source = selected_revision(tx, &file, None, None)?;
                    keep_revision(tx, &root, &file, source, label, agent)?;
                }
                return Ok((
                    AttachmentContentUpdate {
                        attachment: file,
                        changed: false,
                    },
                    None,
                    None,
                ));
            }
            let mut current =
                find_revision_by_locator(tx, &file, &file.locator)?.ok_or_else(|| {
                    Error::Attachment("The current file is missing from its history.".into())
                })?;
            current.store(tx, id)?;
            let now = clock();
            let saved_at = next_saved_at(now, current.entry.saved_at.as_deref())?;
            let author = RecordOrigin::capture(tx, saved_at.clone(), agent, None)?.actor;
            let mut merge = current.entry.id != id
                && label.is_none()
                && current.entry.label.is_none()
                && current.entry.author == author
                && current
                    .entry
                    .first_saved_at
                    .as_deref()
                    .and_then(|first| DateTime::parse_from_rfc3339(first).ok())
                    .is_some_and(|first| {
                        let elapsed = now.signed_duration_since(first);
                        elapsed >= Duration::zero() && elapsed < Duration::minutes(10)
                    });
            if merge {
                current.entry.pinned =
                    crate::artifacts::protected_payloads(tx, id)?.contains(&current.payload_id);
                merge = !current.entry.pinned;
            }
            let before = match undoable {
                ReplacementUndo::Skip => None,
                ReplacementUndo::Capture(previous) => {
                    let generation = crate::chats::journal::workspace_generation(tx)?;
                    if let Some(previous) = previous.filter(|undo| {
                        merge
                            && undo.replacement
                            && undo.before.id == id
                            && undo.workspace_generation == generation
                            && undo.applied_locator == file.locator
                    }) {
                        Some((
                            previous.before.clone(),
                            previous.bytes.try_clone()?,
                            generation,
                        ))
                    } else {
                        Some((file.clone(), existing, generation))
                    }
                }
            };
            let payload_id = Uuid::new_v4().to_string();
            let revision = Revision {
                entry: AttachmentRevision {
                    id: if merge {
                        current.entry.id
                    } else {
                        payload_id.clone()
                    },
                    filename: filename.to_owned(),
                    size_bytes: size,
                    first_saved_at: if merge {
                        current.entry.first_saved_at
                    } else {
                        // The next Replace measures the fixed window on the local clock.
                        Some(now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                    },
                    saved_at: Some(saved_at),
                    replaced_at: None,
                    expired_at: None,
                    author,
                    label,
                    current: true,
                    merged_source: None,
                    pinned: false,
                },
                payload_id,
            };
            revision.store(tx, id)?;
            let snapshot = revision.snapshot(file);
            set_current_at(tx, &snapshot, now)?;
            publish_payload(&stage, &root, id, &revision.payload_id)?;
            let undo = before.map(
                |(before, bytes, workspace_generation)| AttachmentContentUndo {
                    before,
                    workspace_generation,
                    applied_locator: snapshot.locator.clone(),
                    bytes,
                    replacement: true,
                },
            );
            Ok((
                AttachmentContentUpdate {
                    attachment: snapshot,
                    changed: true,
                },
                merge.then_some(existing_path),
                undo,
            ))
        })?;
        if let Some(path) = superseded
            && let Err(error) = fs::remove_file(path)
        {
            tracing::debug!(%error, "Could not reclaim a superseded file payload");
        }
        if updated.changed {
            retention::reclaim_file(&self.connection, &root, id);
        }
        Ok((updated, undo))
    }

    /// Copy the selected bytes forward without mutating any earlier revision.
    pub fn restore_attachment_version(
        &mut self,
        id: &str,
        revision_id: &str,
        expected_locator: Option<&str>,
        agent: Option<&str>,
    ) -> Result<(AttachmentContentUpdate, AttachmentContentUndo), Error> {
        let root = self.attachment_directory()?;
        let _lock = attachments::lock_uploads(&root)?;
        let file = active_file(&self.connection, id)?;
        let source =
            selected_revision(&self.connection, &file, Some(revision_id), expected_locator)?;
        let open = |snapshot| {
            crate::attachment_previews::open_snapshot(&self.connection, snapshot)
                .map(|(_, bytes)| bytes)
                .map_err(|error| Error::Attachment(error.message))
        };
        let bytes = open(&file)?;
        let snapshot = source.snapshot(file.clone());
        let stage = stage_payload(&root, &snapshot.original_filename, open(&snapshot)?)?;
        let (updated, workspace_generation) = write_scope::run(&self.connection, |tx| {
            let current = active_file(tx, id)?;
            check_current(&current, &file.locator)?;
            selected_revision(tx, &current, Some(revision_id), Some(&snapshot.locator))?;
            let generation = crate::chats::journal::workspace_generation(tx)?;
            let updated = copy_forward(tx, &root, &stage, current, &snapshot, agent)?;
            Ok((updated, generation))
        })?;
        retention::reclaim_file(&self.connection, &root, id);
        let undo = AttachmentContentUndo {
            before: file,
            workspace_generation,
            applied_locator: updated.locator.clone(),
            bytes,
            replacement: false,
        };
        Ok((
            AttachmentContentUpdate {
                attachment: updated,
                changed: true,
            },
            undo,
        ))
    }

    /// A saved byte generation can be undone only while it is still current.
    pub fn undo_attachment_content(
        &mut self,
        undo: &AttachmentContentUndo,
    ) -> Result<Attachment, Error> {
        let root = self.attachment_directory()?;
        let _lock = attachments::lock_uploads(&root)?;
        if crate::chats::journal::workspace_generation(&self.connection)?
            != undo.workspace_generation
        {
            return Err(Error::Attachment(
                "This change can no longer be undone because the workspace has been replaced."
                    .into(),
            ));
        }
        let id = &undo.before.id;
        let current = active_file(&self.connection, id)?;
        check_current(&current, &undo.applied_locator)?;
        let mut bytes = undo.bytes.try_clone()?;
        bytes.seek(SeekFrom::Start(0))?;
        let stage = stage_payload(&root, &undo.before.original_filename, bytes)?;
        let restored = write_scope::run(&self.connection, |tx| {
            let current = active_file(tx, id)?;
            check_current(&current, &undo.applied_locator)?;
            copy_forward(tx, &root, &stage, current, &undo.before, None)
        })?;
        retention::reclaim_file(&self.connection, &root, id);
        Ok(restored)
    }
}

fn check_current(current: &Attachment, expected: &str) -> Result<(), Error> {
    if current.locator != expected {
        return Err(Error::Attachment(
            "The file changed. Its newer content was preserved.".into(),
        ));
    }
    Ok(())
}

// A save that observes a head must sort after it on other devices.
fn next_saved_at(now: DateTime<Utc>, previous: Option<&str>) -> Result<String, Error> {
    let next = if let Some(date) = previous.and_then(|at| DateTime::parse_from_rfc3339(at).ok()) {
        let successor = date
            .to_utc()
            .checked_add_signed(Duration::milliseconds(1))
            .ok_or_else(|| {
                Error::Attachment("This file history cannot record a newer save time.".into())
            })?;
        now.max(successor)
    } else {
        now
    };
    Ok(next.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn copy_forward(
    tx: &Connection,
    root: &Path,
    stage: &tempfile::TempDir,
    current: Attachment,
    source: &Attachment,
    agent: Option<&str>,
) -> Result<Attachment, Error> {
    let previous = selected_revision(tx, &current, None, None)?;
    previous.store(tx, &current.id)?;
    let now = Utc::now();
    let saved_at = next_saved_at(now, previous.entry.saved_at.as_deref())?;
    let payload_id = Uuid::new_v4().to_string();
    let revision = Revision {
        entry: AttachmentRevision {
            id: payload_id.clone(),
            filename: source.original_filename.clone(),
            size_bytes: source.size_bytes.unwrap_or_default(),
            first_saved_at: Some(now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
            author: RecordOrigin::capture(tx, saved_at.clone(), agent, None)?.actor,
            saved_at: Some(saved_at),
            replaced_at: None,
            expired_at: None,
            label: None,
            current: true,
            merged_source: None,
            pinned: false,
        },
        payload_id,
    };
    revision.store(tx, &current.id)?;
    let snapshot = revision.snapshot(current);
    set_current_at(tx, &snapshot, now)?;
    publish_payload(stage, root, &snapshot.id, &revision.payload_id)?;
    Ok(snapshot)
}

pub(crate) fn set_current(tx: &Connection, snapshot: &Attachment) -> Result<(), Error> {
    set_current_at(tx, snapshot, Utc::now())
}

fn set_current_at(tx: &Connection, snapshot: &Attachment, now: DateTime<Utc>) -> Result<(), Error> {
    let previous = attachments::read_attachment(tx, &snapshot.id)?;
    let successor = find_revision_by_locator(tx, &previous, &snapshot.locator)?;
    let displaced = if previous.locator == snapshot.locator {
        None
    } else {
        find_revision_by_locator(tx, &previous, &previous.locator)?
    };
    if let Some(displaced) = displaced
        && let Some(successor) = &successor
        && displaced.entry.id != successor.entry.id
        && let Some(at) = &successor.entry.first_saved_at
    {
        retention::record_replacement(tx, &snapshot.id, &displaced.entry.id, at)?;
    }
    if previous.locator != snapshot.locator
        && crate::attachment_previews::is_live_html_name(&previous.original_filename)
    {
        crate::attachment_previews::authorization::revoke(tx, &snapshot.id, false)?;
    }
    tx.prepare_cached(
        "UPDATE attachments SET original_filename = ?2, size_bytes = ?3, locator = ?4 WHERE id = ?1",
    )?
    .execute(params![
        snapshot.id,
        snapshot.original_filename,
        snapshot.size_bytes,
        snapshot.locator
    ])?;
    tx.prepare_cached("DELETE FROM attachment_pdf_pages WHERE attachment_id = ?1")?
        .execute([&snapshot.id])?;
    if successor.is_some() {
        // A logical save time may be far ahead of the clock used for retention.
        retention::mark_file(tx, snapshot, now)?;
    }
    Ok(())
}
