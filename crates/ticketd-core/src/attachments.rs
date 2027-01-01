use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported("attachment_upload_settings", "id, limit_bytes", Moves).legacy_export_order(3),
    Table::exported(
        "attachments",
        "id, display_name, original_filename, size_bytes, kind, locator, quarantined, added_at, purge_state",
        Moves,
    ).legacy_export_order(4),
    Table::exported("ticket_attachments", "ticket_id, attachment_id", Moves).legacy_export_order(7),
]);

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use fs2::FileExt;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::provenance::{self, Kind};
use crate::{
    Error, RecordOrigin, Status, Ticket, Workspace, WriteRequest, WriteResult, relationships,
};

mod open_cache;

pub const DEFAULT_ATTACHMENT_LIMIT: u64 = 100 * 1024 * 1024;

/// The largest file a backup can hold ([ADR 0008]): a backup keeps each retained file in
/// one SQLite blob, and SQLite limits a row to 1,000,000,000 bytes. A little is left for
/// the row's path and checksum. The upload limit never exceeds it, so every file that can
/// be attached can also be backed up.
///
/// [ADR 0008]: ../../../docs/adr/0008-attachment-backup-container.md
pub const MAX_BACKUP_FILE_BYTES: u64 = 999_000_000;

/// The longest display name, in characters, matching the other name fields.
pub const DISPLAY_NAME_LIMIT: usize = 256;

/// A display name as stored: trimmed, on one line, and bounded.
pub(crate) fn normalize_display_name(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Attachment("display name must not be empty".into()));
    }
    if name.chars().any(char::is_control) {
        return Err(Error::Attachment(
            "display name must be one line without control characters".into(),
        ));
    }
    if name.chars().count() > DISPLAY_NAME_LIMIT {
        return Err(Error::Attachment(format!(
            "display name can be at most {DISPLAY_NAME_LIMIT} characters"
        )));
    }
    Ok(name.to_owned())
}

pub(crate) fn migrate_upload_settings(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS attachment_upload_settings (id INTEGER PRIMARY KEY CHECK(id = 1), limit_bytes INTEGER NOT NULL CHECK(limit_bytes > 0));
         INSERT OR IGNORE INTO attachment_upload_settings VALUES (1, 104857600);",
    )?;
    crate::change_token::migrate(connection)?;
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    LocalSnapshot,
    ExternalReference,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentPurgeState {
    #[default]
    Retained,
    Pending,
    Purged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachmentOpenTarget {
    LocalPath(PathBuf),
    ExternalUrl(String),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A reusable file identity, separate from Documents and Implementation evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub display_name: String,
    pub original_filename: String,
    /// Always known for local snapshots; providers may omit a native file's size.
    pub size_bytes: Option<u64>,
    pub kind: AttachmentKind,
    /// Upload provenance is independent of the provider's current content or availability.
    #[serde(default)]
    pub uploaded_copy: bool,
    /// A local relative path or opaque provider locator; never a credential.
    pub locator: String,
    #[serde(default)]
    pub quarantined: bool,
    #[serde(default)]
    pub purge_state: AttachmentPurgeState,
    /// First registration, unknown for legacy records without timestamp evidence.
    #[serde(default)]
    pub added_at: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A file shown on a ticket and the independent origins of its registration and link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TicketFile {
    #[serde(flatten)]
    pub attachment: Attachment,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<RecordOrigin>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_origin: Option<RecordOrigin>,
}

/// A browsing category inferred from the original filename, without reading bytes.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentFamily {
    Image,
    Audio,
    Video,
    Text,
    Code,
    Table,
    Pdf,
    Archive,
    File,
}

pub(crate) fn attachment_extension(filename: &str) -> String {
    Path::new(filename)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

impl Attachment {
    pub(crate) fn family(&self) -> AttachmentFamily {
        AttachmentFamily::from_extension(&attachment_extension(&self.original_filename))
    }
}

impl AttachmentFamily {
    pub(crate) fn from_extension(extension: &str) -> Self {
        match extension {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "heic" => {
                AttachmentFamily::Image
            }
            "mp3" | "wav" | "ogg" | "m4a" => AttachmentFamily::Audio,
            "mp4" | "webm" | "mov" | "ogv" => AttachmentFamily::Video,
            "txt" | "md" | "log" => AttachmentFamily::Text,
            "json" | "yaml" | "yml" | "xml" | "html" | "htm" | "har" => AttachmentFamily::Code,
            "csv" => AttachmentFamily::Table,
            "pdf" => AttachmentFamily::Pdf,
            "zip" | "gz" | "tgz" | "tar" | "7z" => AttachmentFamily::Archive,
            _ => AttachmentFamily::File,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanTicketFiles {
    pub reference: String,
    pub title: String,
    pub status: Status,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub files: Vec<Attachment>,
}

// Kept with the synced bytes so a failed database commit never loses upload identity.
#[derive(Serialize, Deserialize)]
struct CompletedUpload {
    request_id: String,
    request: String,
    attachment: Attachment,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<RecordOrigin>,
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS attachments (id TEXT PRIMARY KEY, display_name TEXT NOT NULL, original_filename TEXT NOT NULL, size_bytes INTEGER NOT NULL CHECK(size_bytes >= 0), kind TEXT NOT NULL CHECK(kind = 'local_snapshot'), locator TEXT NOT NULL UNIQUE);
         CREATE TABLE IF NOT EXISTS ticket_attachments (ticket_id TEXT NOT NULL REFERENCES tickets(id), attachment_id TEXT NOT NULL REFERENCES attachments(id), PRIMARY KEY(ticket_id, attachment_id));
         CREATE INDEX IF NOT EXISTS ticket_attachments_by_attachment ON ticket_attachments(attachment_id, ticket_id);",
    )?;
    crate::change_token::migrate(connection)?;
    Ok(())
}

impl Workspace {
    /// The per-file upload limit in force. A larger value saved by an earlier version is
    /// held to [`MAX_BACKUP_FILE_BYTES`], so no file is accepted that a backup cannot hold.
    pub fn attachment_upload_limit(&self) -> Result<u64, Error> {
        upload_limit(&self.connection)
    }

    /// Applies to future copies, not completed outcomes replayed by request ID.
    pub fn set_attachment_upload_limit(&mut self, bytes: u64) -> Result<(), Error> {
        if bytes == 0 || bytes > MAX_BACKUP_FILE_BYTES {
            return Err(Error::Attachment(format!(
                "upload limit must be between 1 and {MAX_BACKUP_FILE_BYTES} bytes, the largest file a backup can hold"
            )));
        }
        self.connection.execute(
            "UPDATE attachment_upload_settings SET limit_bytes=?1 WHERE id=1",
            [bytes],
        )?;
        Ok(())
    }

    pub(crate) fn attachment_directory(&self) -> Result<PathBuf, Error> {
        attachment_directory(&self.connection)
    }

    /// Store an immutable snapshot. Retry the same request ID and arguments after
    /// any failure or lost response, even if the original file has since moved.
    pub fn import_attachment(
        &mut self,
        request_id: &str,
        source: impl AsRef<Path>,
        display_name: Option<&str>,
    ) -> Result<Attachment, Error> {
        self.import_attachment_with_progress(request_id, source, display_name, |_, _| true)
    }

    /// Reports actual copied bytes. Returning false cancels before publication;
    /// a completed snapshot is always retained and safely replayable.
    pub fn import_attachment_with_progress(
        &mut self,
        request_id: &str,
        source: impl AsRef<Path>,
        display_name: Option<&str>,
        progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<Attachment, Error> {
        let source = source.as_ref();
        let source_text = source
            .to_str()
            .ok_or_else(|| Error::Attachment("file path must be valid Unicode".into()))?;
        let request = serde_json::to_string(&WriteRequest::ImportAttachment {
            source: source_text.into(),
            display_name: display_name.map(str::to_owned),
        })?;
        crate::browser_use::refuse_picture(source)?;
        let filename = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::Attachment("file must have a Unicode filename".into()))?;
        self.import_snapshot(
            request_id,
            &request,
            filename,
            display_name,
            || {
                // Check the kind before opening: opening a pipe would wait for a writer.
                let before =
                    fs::metadata(source).map_err(|e| crate::path_error("file", source, e))?;
                if !before.is_file() {
                    return Err(Error::Attachment("choose a regular file".into()));
                }
                let input = File::open(source).map_err(|e| crate::path_error("file", source, e))?;
                let metadata = input.metadata()?;
                if !metadata.is_file() {
                    return Err(Error::Attachment("choose a regular file".into()));
                }
                Ok((input, metadata.len()))
            },
            progress,
        )
    }

    /// Capture clipboard/drop bytes through the same bounded, recoverable snapshot workflow.
    /// The content digest is part of request equality; raw bytes are not stored in outcomes.
    pub fn import_attachment_bytes(
        &mut self,
        request_id: &str,
        filename: &str,
        bytes: &[u8],
        progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<Attachment, Error> {
        let request = serde_json::to_string(&serde_json::json!({
            "operation": "capture_attachment", "filename": filename,
            "sha256": format!("{:x}", Sha256::digest(bytes)),
        }))?;
        self.import_snapshot(
            request_id,
            &request,
            filename,
            None,
            || Ok((std::io::Cursor::new(bytes), bytes.len() as u64)),
            progress,
        )
    }

    #[allow(clippy::too_many_arguments)] // Both adapters share one publication and recovery boundary.
    fn import_snapshot<R: Read>(
        &mut self,
        request_id: &str,
        request: &str,
        filename: &str,
        display_name: Option<&str>,
        input: impl FnOnce() -> Result<(R, u64), Error>,
        mut progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<Attachment, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::Attachment(
                "supply a nonempty upload request ID for safe retry".into(),
            ));
        }
        if !valid_filename(filename) {
            return Err(Error::Attachment(
                "supply a filename without directories or drive/stream syntax".into(),
            ));
        }
        self.begin_attachment_upload(request_id, Some(crate::AttachmentUploadDestination::Local))?;
        let root = self.attachment_directory()?;
        fs::create_dir_all(&root)?;
        let _upload_lock = lock_uploads(&root)?;
        self.recover_uploads_locked(&root)?;
        if crate::drive::upload_request_claimed(&self.connection, request_id)? {
            return Err(Error::RequestConflict(request_id.into()));
        }
        if let Some(outcome) =
            crate::write_scope::replay_outcome(&self.connection, request_id, request)?
        {
            return match outcome {
                WriteResult::Attachment(file) => replay_attachment(&self.connection, file),
                _ => Err(Error::RequestConflict(request_id.into())),
            };
        }
        let (mut input, total) = input()?;
        let limit = self.attachment_upload_limit()?;
        if total > limit {
            return Err(upload_limit_error(limit));
        }
        let original_filename = filename.to_owned();
        let display_name = match display_name {
            Some(name) => normalize_display_name(name)?,
            // A file name is accepted as it is on disk, so the name derived from it is tidied.
            None => normalize_display_name(
                &original_filename
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .take(DISPLAY_NAME_LIMIT)
                    .collect::<String>(),
            )?,
        };
        let id = Uuid::new_v4().to_string();
        let staged = tempfile::Builder::new()
            .prefix(".upload-")
            .tempdir_in(&root)?;
        fs::create_dir(staged.path().join("bytes"))?;
        let mut output = File::create(staged.path().join("bytes").join(&original_filename))?;
        let size_bytes = copy_upload(&mut input, &mut output, limit, total, &mut progress)?;
        output.sync_all()?;
        drop(output);
        let time = provenance::now(&self.connection)?;
        let origin = RecordOrigin::capture(&self.connection, time, None, Some("File snapshot"))?;
        let attachment = Attachment {
            added_at: Some(origin.created_at.clone()),
            locator: format!("{id}/bytes/{original_filename}"),
            id: id.clone(),
            display_name,
            original_filename,
            size_bytes: Some(size_bytes),
            kind: AttachmentKind::LocalSnapshot,
            uploaded_copy: false,
            quarantined: false,
            purge_state: AttachmentPurgeState::Retained,
        };
        let completed = CompletedUpload {
            request_id: request_id.into(),
            request: request.into(),
            attachment: attachment.clone(),
            origin: Some(origin),
        };
        let mut manifest = File::create(staged.path().join(UPLOAD_MANIFEST))?;
        manifest.write_all(&serde_json::to_vec(&completed)?)?;
        manifest.sync_all()?;
        drop(manifest);
        sync_directory(&staged.path().join("bytes"))?;
        sync_directory(staged.path())?;
        invalidate_clean_upload_dir(&root);
        fs::rename(staged.path(), root.join(&id))?;
        sync_directory(&root)?;
        // From here on, failure leaves a completed snapshot and recovery manifest.
        self.record_completed_upload(&completed)?;
        Ok(attachment)
    }

    fn record_completed_upload(&self, completed: &CompletedUpload) -> Result<(), Error> {
        // The operation's own `Err` is a conflict reported after the scope commits, so the
        // completed file stays recorded.
        crate::write_scope::run(&self.connection, |tx| {
            let stored: Option<String> = tx
                .query_row(
                    "SELECT request FROM request_outcomes WHERE id=?1",
                    [&completed.request_id],
                    |r| r.get(0),
                )
                .optional()?;
            let file = &completed.attachment;
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO attachments(id, display_name, original_filename, size_bytes, kind, locator, added_at)
                 VALUES (?1, ?2, ?3, ?4, 'local_snapshot', ?5, ?6)",
                params![file.id, file.display_name, file.original_filename, file.size_bytes, file.locator, file.added_at],
            )?;
            if inserted == 1
                && let Some(origin) = &completed.origin
            {
                provenance::save(tx, Kind::Attachment, &file.id, None, origin, None)?;
            }
            if crate::drive::upload_request_claimed(tx, &completed.request_id)? {
                // A concurrent Drive allocation may have claimed this ID while the
                // local copy ran. Preserve its bytes without poisoning later recovery.
                return Ok(Err(Error::RequestConflict(completed.request_id.clone())));
            }
            if let Some(stored) = stored {
                if stored != completed.request {
                    // A competing ordinary write may have claimed the ID during the
                    // file copy. Preserve the completed file without replacing its outcome.
                    return Ok(Err(Error::RequestConflict(completed.request_id.clone())));
                }
            } else {
                crate::write_scope::save_outcome(
                    tx,
                    &completed.request_id,
                    &completed.request,
                    &WriteResult::Attachment(completed.attachment.clone()),
                )?;
            }
            Ok(Ok(()))
        })?
    }

    fn recover_uploads_locked(&self, root: &Path) -> Result<(), Error> {
        const BATCH_SIZE: usize = 512;
        let mut names = Vec::new();
        for entry in fs::read_dir(root)? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    // Earlier uploads must still register or report their own error first.
                    self.recover_upload_batch_locked(root, &names)?;
                    return Err(error.into());
                }
            };
            // Incomplete staging directories have no published identity.
            let name = entry.file_name().to_string_lossy().into_owned();
            if Uuid::parse_str(&name).is_err() {
                continue;
            }
            #[cfg(test)]
            DISCOVERY_WORK.with(|work| {
                let mut sample = work.get();
                sample.registrations += 1;
                work.set(sample);
            });
            names.push(name);
            if names.len() == BATCH_SIZE {
                self.recover_upload_batch_locked(root, &names)?;
                names.clear();
            }
        }
        self.recover_upload_batch_locked(root, &names)
    }

    fn recover_upload_batch_locked(&self, root: &Path, names: &[String]) -> Result<(), Error> {
        match names {
            [] => return Ok(()),
            [name] => return self.recover_upload_locked(root, name),
            _ => {}
        }

        // Finish the read in directory order before any filesystem work or writes.
        // Recheck each candidate under the upload lock before handling its bytes.
        let unregistered = self
            .connection
            .prepare_cached(
                "SELECT folder.value FROM json_each(?1) AS folder
                 WHERE NOT EXISTS (SELECT 1 FROM attachments a WHERE a.id = folder.value)
                 ORDER BY folder.key",
            )?
            .query_map([serde_json::to_string(names)?], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for name in unregistered {
            self.recover_upload_locked(root, &name)?;
        }
        Ok(())
    }

    /// Registers one published upload directory if SQLite does not know it yet. The caller
    /// holds the upload lock. A damaged manifest is an error and its bytes stay untouched.
    fn recover_upload_locked(&self, root: &Path, name: &str) -> Result<(), Error> {
        if self.attachment_registered(name)?
            || crate::artifacts::remove_abandoned_publication(&root.join(name))?
            || crate::artifacts::attempts::settle_folder(&self.connection, &root.join(name), name)?
        {
            return Ok(());
        }
        let manifest = root.join(name).join(UPLOAD_MANIFEST);
        let completed: CompletedUpload = match fs::read(manifest)
            .map_err(|error| format!("its recovery record could not be read: {error}"))
            .and_then(|bytes| {
                serde_json::from_slice(&bytes)
                    .map_err(|error| format!("its recovery record is not valid: {error}"))
            }) {
            Ok(completed) => completed,
            Err(reason) => return Err(damaged_upload(name, reason)),
        };
        if completed.attachment.id != name {
            return Err(damaged_upload(
                name,
                "its recovery record names a different upload".into(),
            ));
        }
        match self.record_completed_upload(&completed) {
            Ok(()) | Err(Error::RequestConflict(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn attachment_registered(&self, id: &str) -> Result<bool, Error> {
        Ok(self
            .connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM attachments WHERE id=?1)")?
            .query_row([id], |r| r.get(0))?)
    }

    /// The one rule for a caller that already holds a File ID (history, revision access,
    /// plain lookup). A registered ID needs nothing. Inside a read snapshot nothing is
    /// locked or written. Otherwise only that ID's published directory is recovered, so an
    /// unrelated damaged upload cannot block it.
    pub(crate) fn prepare_known_file(&self, id: &str) -> Result<(), Error> {
        if self.attachment_registered(id)? {
            return Ok(());
        }
        // Only a canonical upload directory name can name a published upload.
        match Uuid::parse_str(id) {
            Ok(parsed) if parsed.hyphenated().to_string() == id => {}
            _ => return Ok(()),
        }
        let root = self.attachment_directory()?;
        if !root.join(id).is_dir() {
            return Ok(());
        }
        if !self.connection.is_autocommit() {
            return Err(Error::Attachment(format!(
                "'{id}' is a completed upload that is not registered yet, and a readonly snapshot cannot register it; read it outside this snapshot to recover it"
            )));
        }
        let _lock = lock_uploads(&root)?;
        self.recover_upload_locked(&root, id)
    }

    /// Registers every published upload that SQLite does not know yet, before an ordinary
    /// read or write. It never waits for the upload lock: a restore point holds it for
    /// minutes. What its holder leaves unregistered, the next call registers.
    pub(crate) fn recover_uploads(&self) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        if !root.exists() {
            return Ok(());
        }
        let _lock = match lock_uploads_within(&root, Duration::ZERO) {
            Err(Error::UploadLock { .. }) => return Ok(()),
            lock => lock?,
        };
        let stamp_before = dir_stamp(&root);
        #[cfg(test)]
        let started = std::time::Instant::now();
        let result = self.recover_uploads_locked(&root);
        #[cfg(test)]
        DISCOVERY_WORK.with(|work| {
            let mut sample = work.get();
            sample.passes += 1;
            sample.locked += started.elapsed();
            work.set(sample);
        });
        match &result {
            Ok(()) => {
                if let Some(before) = stamp_before
                    && dir_stamp(&root) == Some(before)
                {
                    mark_upload_dir_clean(&root, before);
                }
            }
            Err(_) => invalidate_clean_upload_dir(&root),
        }
        result
    }

    /// Fast-path upload recovery for ordinary [`Workspace::write`] calls: skips taking
    /// `.uploads.lock` and scanning `.attachments/` when the directory is absent or its
    /// filesystem metadata matches the last clean recovery pass.
    pub(crate) fn recover_uploads_for_write(&self) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let metadata = match fs::metadata(&root) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        if let Some(stamp) = DirStamp::from_metadata(&metadata)
            && upload_dir_is_clean(&root, stamp)
        {
            return Ok(());
        }
        self.recover_uploads()
    }

    /// Register every complete published upload before a discovery read opens its snapshot.
    ///
    /// Discovery cannot name the IDs it is looking for, so the outer call takes the upload
    /// lock and scans. Inside a read snapshot (`!is_autocommit`) it neither locks nor
    /// writes: the read sees what is registered and a later outer call recovers the rest.
    /// Registration restores the original request outcome and provenance and never links
    /// a Ticket or Plan. An invalid manifest still fails with a recovery error; no bytes
    /// are moved or deleted.
    pub(crate) fn prepare_discovery(&self) -> Result<(), Error> {
        if !self.connection.is_autocommit() {
            return Ok(());
        }
        self.recover_uploads()
    }

    /// Discover published uploads once, then answer related File reads from one snapshot.
    pub fn read_after_attachment_discovery<T>(
        &self,
        read: impl FnOnce(&Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.prepare_discovery()?;
        self.read(read)
    }

    pub(crate) fn attachment_backup_lock(&self) -> Result<File, Error> {
        let root = self.attachment_directory()?;
        fs::create_dir_all(&root)?;
        let lock = lock_uploads(&root)?;
        invalidate_clean_upload_dir(&root);
        self.recover_uploads_locked(&root)?;
        Ok(lock)
    }

    pub fn attachment(&self, id: &str) -> Result<Attachment, Error> {
        self.prepare_known_file(id)?;
        read_attachment(&self.connection, id)
    }

    /// Includes completed uploads whose insertion was abandoned; never deletes bytes.
    pub fn attachments(&self, limit: u32, offset: u32) -> Result<Vec<Attachment>, Error> {
        self.recover_uploads()?;
        let mut stmt = self.connection.prepare(&format!("SELECT {ATTACHMENT_COLUMNS} FROM attachments a ORDER BY a.rowid DESC LIMIT ?1 OFFSET ?2"))?;
        Ok(stmt
            .query_map(params![limit.min(1000), offset], attachment_row)?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Direct associations only; files in linked Documents are not flattened here.
    pub fn ticket_attachments(&self, reference: &str) -> Result<Vec<Attachment>, Error> {
        Ok(self
            .ticket_files(reference)?
            .into_iter()
            .map(|file| file.attachment)
            .collect())
    }

    /// The Files on the ticket, including its independent link attribution when known.
    /// Upload recovery cannot create a saved Ticket link.
    pub fn ticket_files(&self, reference: &str) -> Result<Vec<TicketFile>, Error> {
        let ticket_id = relationships::id(&self.connection, reference)?;
        let origin = provenance::projection(Kind::Attachment, "a.id", "NULL");
        let link_origin = provenance::projection(Kind::AttachmentLink, "a.id", "t.ticket_id");
        let mut stmt = self.connection.prepare(&format!("SELECT {ATTACHMENT_COLUMNS}, {origin}, {link_origin} FROM attachments a JOIN ticket_attachments t ON t.attachment_id=a.id WHERE t.ticket_id=?1 AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m JOIN ticket_attachments other ON other.attachment_id=m.target_id AND other.ticket_id=t.ticket_id WHERE m.source_id=a.id) ORDER BY a.rowid"))?;
        Ok(stmt
            .query_map([ticket_id], |row| {
                Ok(TicketFile {
                    attachment: attachment_row(row)?,
                    origin: provenance::projected(row, 10)?,
                    link_origin: provenance::projected(row, 11)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Direct Attachments of current, non-trashed Plan members, grouped by reference.
    /// Each group keeps the same file order as the ticket's Files section.
    pub fn plan_files(&self, id: &str) -> Result<Vec<PlanTicketFiles>, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            crate::plans::get(tx, id)?;
            let mut stmt = tx.prepare(
                &format!("SELECT a.id, a.display_name, a.original_filename, a.size_bytes,
                        a.locator, a.kind, a.quarantined, a.added_at, a.purge_state,
                        EXISTS(SELECT 1 FROM drive_upload_operations u WHERE u.attachment_id = a.id),
                        t.reference, t.title, t.status, {}
                 FROM tickets t
                 JOIN ticket_attachments ta ON ta.ticket_id = t.id
                 JOIN attachments a ON a.id = ta.attachment_id
                 WHERE t.plan_id = ?1 AND t.trashed = 0
                 AND NOT EXISTS (SELECT 1 FROM active_attachment_merges m JOIN ticket_attachments other ON other.attachment_id=m.target_id AND other.ticket_id=t.id WHERE m.source_id=a.id)
                 ORDER BY t.reference, a.rowid", crate::statuses::ref_sql("t")),
            )?;
            let mut rows = stmt.query([id])?;
            let mut groups: Vec<PlanTicketFiles> = Vec::new();
            while let Some(row) = rows.next()? {
                let reference = row.get::<_, String>(10)?;
                let file = attachment_row(row)?;
                if let Some(group) = groups
                    .last_mut()
                    .filter(|group| group.reference == reference)
                {
                    group.files.push(file);
                } else {
                    let status = row.get::<_, String>(12)?.parse().map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            12,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?;
                    groups.push(PlanTicketFiles {
                        reference,
                        title: row.get(11)?,
                        status,
                        project_status: row.get(13)?,
                        files: vec![file],
                    });
                }
            }
            Ok(groups)
        })
    }

    pub fn set_ticket_attachment(
        &mut self,
        reference: &str,
        id: &str,
        present: bool,
    ) -> Result<Ticket, Error> {
        // Recover before the savepoint; the retryable write adapter recovers before BEGIN.
        crate::write_scope::run(&self.connection, |tx| {
            let attachment = read_attachment(tx, id)?;
            // Check the ticket first so missing/trashed targets fail before validating bytes.
            let ticket_id = tx.editable(reference)?;
            if present {
                crate::attachment_cleanup::restore_reference(tx, id)?;
                validate_attachment_reference(tx, &attachment)?;
                add_ticket_file(tx, &ticket_id, id)?;
            } else {
                tx.execute(
                    "DELETE FROM ticket_attachments WHERE ticket_id=?1 AND attachment_id=?2",
                    params![ticket_id, id],
                )?;
            }
            crate::read_ticket(tx, reference)
        })
    }

    fn validate_attachment_bytes(&self, attachment: &Attachment) -> Result<PathBuf, Error> {
        validate_attachment_bytes(&self.connection, attachment)
    }

    /// Replace just one direct association, retaining both immutable snapshots and all other uses.
    pub(crate) fn replace_ticket_attachment(
        &mut self,
        reference: &str,
        previous_id: &str,
        replacement_id: &str,
    ) -> Result<Ticket, Error> {
        if previous_id == replacement_id {
            return Err(Error::Attachment("choose a new attachment identity".into()));
        }
        crate::write_scope::run(&self.connection, |tx| {
            let replacement = read_attachment(tx, replacement_id)?;
            // Refuse missing or deselected records before validating replacement bytes.
            let ticket_id = tx.editable(reference)?;
            let selected: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM ticket_attachments WHERE ticket_id=?1 AND attachment_id=?2)", params![ticket_id, previous_id], |row| row.get(0))?;
            if !selected {
                return Err(Error::Attachment(
                    "this association changed; select the reference again before replacing it"
                        .into(),
                ));
            }
            crate::attachment_cleanup::restore_reference(tx, replacement_id)?;
            validate_attachment_reference(tx, &replacement)?;
            add_ticket_file(tx, &ticket_id, replacement_id)?;
            tx.execute(
                "DELETE FROM ticket_attachments WHERE ticket_id=?1 AND attachment_id=?2",
                params![ticket_id, previous_id],
            )?;
            crate::read_ticket(tx, reference)
        })
    }

    /// Explicit native-open support. Adapters must never open a file automatically.
    pub fn attachment_open_target(&self, id: &str) -> Result<AttachmentOpenTarget, Error> {
        let file = self.attachment_content(id)?;
        match file.kind {
            AttachmentKind::LocalSnapshot => {
                require_native_openable(&file)?;
                Ok(AttachmentOpenTarget::LocalPath(
                    self.validate_attachment_bytes(&file)?,
                ))
            }
            AttachmentKind::ExternalReference => {
                let reference = self.drive_reference(&file.id)?;
                if !crate::drive::safe_web_url(&reference.metadata.web_url) {
                    return Err(Error::Attachment(
                        "invalid Drive viewer URL; select the file again".into(),
                    ));
                }
                Ok(AttachmentOpenTarget::ExternalUrl(
                    reference.metadata.web_url,
                ))
            }
        }
    }

    /// Prepare a disposable copy for an external app, preserving the checked name
    /// and bytes while keeping the Workspace's payload out of its write path.
    pub fn prepare_attachment_open(
        &self,
        id: &str,
        cache: &Path,
    ) -> Result<AttachmentOpenTarget, Error> {
        let attachment = self.attachment_content(id)?;
        if attachment.kind == AttachmentKind::ExternalReference {
            return self.attachment_open_target(id);
        }
        require_native_openable(&attachment)?;
        let path = open_cache::prepare(
            cache,
            &attachment.original_filename,
            attachment.size_bytes.unwrap_or_default(),
            |destination| self.export_local_attachment(&attachment, destination),
        )?;
        Ok(AttachmentOpenTarget::LocalPath(path))
    }

    /// Local-only compatibility seam; external content uses attachment_open_target.
    pub fn attachment_open_path(&self, id: &str) -> Result<PathBuf, Error> {
        let attachment = self.attachment_content(id)?;
        require_native_openable(&attachment)?;
        self.validate_attachment_bytes(&attachment)
    }

    /// Export stored bytes without overwriting an existing destination or leaving partial output.
    pub fn export_attachment(&self, id: &str, destination: impl AsRef<Path>) -> Result<(), Error> {
        let attachment = self.attachment_content(id)?;
        if attachment.kind == AttachmentKind::ExternalReference
            && self.drive_uploaded_copy(&attachment.id)?.is_some()
        {
            let transport = crate::drive::GoogleTransport::default();
            let provider = crate::drive::GoogleDriveCopies::new(
                &crate::drive::PlatformCredentialStore,
                &transport,
            );
            let result = self.export_drive_uploaded_copy(&attachment.id, destination, &provider)?;
            return if result.status == crate::drive::DriveCopyStatus::Unchanged {
                Ok(())
            } else {
                Err(Error::Attachment(format!(
                    "Uploaded-copy bytes were not verified: {}",
                    result.message
                )))
            };
        }
        self.export_local_attachment(&attachment, destination.as_ref())
    }

    fn export_local_attachment(
        &self,
        attachment: &Attachment,
        destination: &Path,
    ) -> Result<(), Error> {
        let (_, mut source) =
            crate::attachment_previews::open_snapshot(&self.connection, attachment)
                .map_err(|error| Error::Attachment(error.message))?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut output = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| crate::path_error("destination folder", parent, e))?;
        let copied = std::io::copy(&mut source, &mut output)?;
        if Some(copied) != attachment.size_bytes {
            return Err(Error::Attachment(
                "stored bytes changed while exporting; retry after restoring the snapshot".into(),
            ));
        }
        output.as_file().sync_all()?;
        output
            .persist_noclobber(destination)
            .map_err(|e| match e.error.kind() {
                std::io::ErrorKind::AlreadyExists => Error::FileExists(destination.into()),
                _ => Error::from(e.error),
            })?;
        sync_directory(parent)?;
        Ok(())
    }
}

pub(crate) fn require_native_openable(attachment: &Attachment) -> Result<(), Error> {
    if !valid_filename(&attachment.original_filename)
        || !natively_openable(&attachment.original_filename)
    {
        return Err(Error::Attachment("native open is unavailable for this file type; export it and choose an application explicitly".into()));
    }
    Ok(())
}

/// A file name that stays inside its Attachment's own directory.
pub(crate) fn valid_filename(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0'])
}

pub(crate) fn upload_limit(connection: &Connection) -> Result<u64, Error> {
    let stored: u64 = connection.query_row(
        "SELECT limit_bytes FROM attachment_upload_settings WHERE id=1",
        [],
        |row| row.get(0),
    )?;
    Ok(stored.min(MAX_BACKUP_FILE_BYTES))
}

pub(crate) fn upload_limit_error(limit: u64) -> Error {
    Error::UploadLimit { limit }
}

pub(crate) fn copy_upload(
    input: &mut impl Read,
    output: &mut impl Write,
    limit: u64,
    total: u64,
    progress: &mut impl FnMut(u64, u64) -> bool,
) -> Result<u64, Error> {
    let mut copied = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        if !progress(copied, total) {
            return Err(Error::Attachment(
                "upload canceled before completion; retry the same operation to resume safely"
                    .into(),
            ));
        }
        let count = input.take(limit - copied + 1).read(&mut buffer)?;
        if count == 0 {
            return Ok(copied);
        }
        copied += count as u64;
        if copied > limit {
            return Err(upload_limit_error(limit));
        }
        output.write_all(&buffer[..count])?;
    }
}

fn add_ticket_file(connection: &Connection, ticket_id: &str, id: &str) -> Result<(), Error> {
    let inserted = connection.execute(
        "INSERT OR IGNORE INTO ticket_attachments(ticket_id, attachment_id) VALUES (?1, ?2)",
        params![ticket_id, id],
    )?;
    if inserted == 1 {
        let time = provenance::now(connection)?;
        let origin = RecordOrigin::capture(connection, time, None, None)?;
        provenance::save(
            connection,
            Kind::AttachmentLink,
            id,
            Some(ticket_id),
            &origin,
            None,
        )?;
    }
    Ok(())
}

pub(crate) fn read_attachment(connection: &Connection, id: &str) -> Result<Attachment, Error> {
    // Earlier migrations rebuild embedded indexes before the new columns exist.
    let version: i64 = connection
        .prepare_cached("PRAGMA user_version")?
        .query_row([], |row| row.get(0))?;
    let columns = match version {
        54.. => "quarantined, added_at, purge_state",
        53 => "quarantined, added_at, 'retained'",
        _ => "0, NULL, 'retained'",
    };
    let uploaded_copy = if version >= 52 {
        "EXISTS(SELECT 1 FROM drive_upload_operations u WHERE u.attachment_id=attachments.id)"
    } else {
        "0"
    };
    if let Some(file) = connection.prepare_cached(&format!("SELECT id, display_name, original_filename, size_bytes, locator, kind, {columns}, {uploaded_copy} FROM attachments WHERE id=?1"))?.query_row([id], attachment_row).optional()? {
        return Ok(file);
    }
    if version >= 52 {
        let remote_id: Option<String> = connection.query_row("SELECT json_extract(operation,'$.remote_file_id') FROM drive_upload_operations WHERE attachment_id=?1 AND (json_extract(operation,'$.state')='completed' OR json_extract(operation,'$.record_removed')=1)", [id], |row| row.get(0)).optional()?.flatten();
        if let Some(remote_id) = remote_id.filter(|value| crate::drive::valid_file_id(value)) {
            return Err(removed_remote_error(id, &remote_id));
        }
    }
    Err(Error::Attachment(format!(
        "'{id}' was not found; use attachment list to find a workspace attachment ID"
    )))
}

fn removed_remote_error(id: &str, remote_id: &str) -> Error {
    Error::Attachment(format!(
        "'{id}' is no longer registered in ticketd. The file remains in Drive: https://drive.google.com/file/d/{remote_id}/view . Choose it again in the Google Drive picker to re-add it; retrying an old receipt does not restore the record."
    ))
}

/// Preserve original replay metadata, but never imply purged bytes are still available.
pub(crate) fn replay_attachment(
    connection: &Connection,
    mut file: Attachment,
) -> Result<Attachment, Error> {
    let current = read_attachment(connection, &file.id).map_err(|error| {
        if matches!(error, Error::Attachment(_))
            && file.kind == AttachmentKind::ExternalReference
            && let Some(remote_id) = file
                .locator
                .rsplit(':')
                .next()
                .filter(|value| crate::drive::valid_file_id(value))
        {
            return removed_remote_error(&file.id, remote_id);
        }
        error
    })?;
    file.purge_state = current.purge_state;
    file.uploaded_copy = current.uploaded_copy;
    Ok(file)
}

const UPLOAD_MANIFEST: &str = ".ticketd-upload.json";

#[derive(Clone, Copy, PartialEq, Eq)]
struct DirStamp {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    nlink: u64,
    #[cfg(unix)]
    size: u64,
    #[cfg(unix)]
    mtime: i64,
    #[cfg(unix)]
    mtime_nsec: i64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
    #[cfg(not(unix))]
    modified: std::time::SystemTime,
    #[cfg(not(unix))]
    len: u64,
}

impl DirStamp {
    fn from_metadata(meta: &fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Some(Self {
                dev: meta.dev(),
                ino: meta.ino(),
                nlink: meta.nlink(),
                size: meta.size(),
                mtime: meta.mtime(),
                mtime_nsec: meta.mtime_nsec(),
                ctime: meta.ctime(),
                ctime_nsec: meta.ctime_nsec(),
            })
        }
        #[cfg(not(unix))]
        {
            let modified = meta.modified().ok()?;
            Some(Self {
                modified,
                len: meta.len(),
            })
        }
    }
}

const CLEAN_UPLOAD_DIRS_LIMIT: usize = 64;
static CLEAN_UPLOAD_DIRS: OnceLock<Mutex<HashMap<PathBuf, DirStamp>>> = OnceLock::new();

fn clean_upload_dirs() -> &'static Mutex<HashMap<PathBuf, DirStamp>> {
    CLEAN_UPLOAD_DIRS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn dir_stamp(root: &Path) -> Option<DirStamp> {
    fs::metadata(root)
        .ok()
        .and_then(|meta| DirStamp::from_metadata(&meta))
}

fn upload_dir_is_clean(root: &Path, stamp: DirStamp) -> bool {
    let Ok(cache) = clean_upload_dirs().lock() else {
        return false;
    };
    cache.get(root) == Some(&stamp)
}

fn mark_upload_dir_clean(root: &Path, stamp: DirStamp) {
    let Ok(mut cache) = clean_upload_dirs().lock() else {
        return;
    };
    if cache.len() >= CLEAN_UPLOAD_DIRS_LIMIT && !cache.contains_key(root) {
        cache.clear();
    }
    cache.insert(root.to_path_buf(), stamp);
}

fn invalidate_clean_upload_dir(root: &Path) {
    let Ok(mut cache) = clean_upload_dirs().lock() else {
        return;
    };
    cache.remove(root);
}

pub(crate) const ATTACHMENT_COLUMNS: &str =
    "a.id, a.display_name, a.original_filename, a.size_bytes, a.locator, a.kind, a.quarantined,
     a.added_at, a.purge_state, EXISTS(SELECT 1 FROM drive_upload_operations u WHERE u.attachment_id = a.id)";

pub(crate) fn attachment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: row.get(0)?,
        display_name: row.get(1)?,
        original_filename: row.get(2)?,
        size_bytes: row.get(3)?,
        locator: row.get(4)?,
        uploaded_copy: row.get(9)?,
        quarantined: row.get(6)?,
        added_at: row.get(7)?,
        purge_state: match row.get::<_, String>(8)?.as_str() {
            "retained" => AttachmentPurgeState::Retained,
            "pending" => AttachmentPurgeState::Pending,
            "purged" => AttachmentPurgeState::Purged,
            value => {
                return Err(rusqlite::Error::FromSqlConversionFailure(
                    8,
                    rusqlite::types::Type::Text,
                    format!("unknown purge state: {value}").into(),
                ));
            }
        },
        kind: match row.get::<_, String>(5)?.as_str() {
            "local_snapshot" => AttachmentKind::LocalSnapshot,
            "external_reference" => AttachmentKind::ExternalReference,
            value => {
                return Err(rusqlite::Error::FromSqlConversionFailure(
                    5,
                    rusqlite::types::Type::Text,
                    format!("unknown attachment kind: {value}").into(),
                ));
            }
        },
    })
}

/// The one error for a published upload folder that cannot be recovered. Logs the ID and
/// kind only, never the record's contents.
fn damaged_upload(id: &str, reason: String) -> Error {
    let error = Error::DamagedUpload {
        id: id.to_owned(),
        reason,
    };
    tracing::warn!(
        error_kind = error.diagnostic_name(),
        upload_id = id,
        "damaged upload"
    );
    error
}

pub(crate) fn lock_uploads(root: &Path) -> Result<File, Error> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".uploads.lock"))?;
    FileExt::lock_exclusive(&lock)?;
    Ok(lock)
}

/// Acquires `.uploads.lock` exclusively within `wait`, failing with [`Error::UploadLock`]
/// if another ticketd upload or process keeps holding it past the bound.
pub(crate) fn lock_uploads_within(root: &Path, wait: Duration) -> Result<File, Error> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".uploads.lock"))?;
    let contended = fs2::lock_contended_error().raw_os_error();
    let deadline = Instant::now() + wait;
    loop {
        match FileExt::try_lock_exclusive(&lock) {
            Ok(()) => return Ok(lock),
            Err(source) if source.raw_os_error() == contended => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(Error::UploadLock { source });
                }
                std::thread::sleep(remaining.min(Duration::from_millis(25)));
            }
            Err(source) => return Err(source.into()),
        }
    }
}

pub(crate) fn sync_directory(path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Whether ticketd hands this file's managed bytes to an external application: never
/// executables, scripts or active HTML (those can be exported). An application may save in
/// place, so a backup must not share storage with such a file.
pub(crate) fn natively_openable(filename: &str) -> bool {
    let extension = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "txt"
            | "log"
            | "md"
            | "csv"
            | "json"
            | "pdf"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "mp3"
            | "wav"
            | "ogg"
            | "mp4"
            | "webm"
            | "mov"
    )
}

pub(crate) fn validate_attachment_bytes(
    connection: &Connection,
    attachment: &Attachment,
) -> Result<PathBuf, Error> {
    crate::attachment_previews::open_snapshot(connection, attachment)
        .map(|(path, _)| path)
        .map_err(|error| Error::Attachment(error.message))
}

pub(crate) fn attachment_directory(connection: &Connection) -> Result<PathBuf, Error> {
    let path = connection
        .path()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| Error::Attachment("workspace has no file path".into()))?;
    let mut path = std::ffi::OsString::from(path);
    path.push(".attachments");
    Ok(PathBuf::from(path))
}

pub(crate) fn validate_attachment_reference(
    connection: &Connection,
    attachment: &Attachment,
) -> Result<(), Error> {
    match attachment.kind {
        AttachmentKind::LocalSnapshot => {
            validate_attachment_bytes(connection, attachment)?;
        }
        AttachmentKind::ExternalReference => {
            let exists: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM drive_references WHERE attachment_id=?1)",
                [&attachment.id],
                |r| r.get(0),
            )?;
            if !exists {
                return Err(Error::Attachment(
                    "Drive reference metadata is incomplete; select the file again".into(),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
struct DiscoveryWork {
    passes: usize,
    registrations: usize,
    locked: std::time::Duration,
}

#[cfg(test)]
thread_local! {
    static DISCOVERY_WORK: std::cell::Cell<DiscoveryWork> =
        std::cell::Cell::new(DiscoveryWork::default());
}

#[cfg(test)]
mod discovery_tests {
    use super::{DISCOVERY_WORK, Workspace};
    use crate::{
        AttachmentBrowseSort, AttachmentBrowseType, AttachmentStackScope, Error, LibraryTagFilter,
    };

    #[test]
    fn discovery_checks_thousands_of_registered_folders_in_few_statements() {
        use rusqlite::trace::TraceEventCodes;
        use std::{cell::Cell, fs};

        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let root = workspace.attachment_directory().unwrap();
        fs::create_dir_all(root.join("not-an-upload")).unwrap();
        assert_eq!(workspace.attachment_browse_counts(false).unwrap().all, 0);

        // Span multiple batches with a partial tail. Registered folders need no manifest.
        let ids = (1..=2_049)
            .map(|i| uuid::Uuid::from_u128(i).to_string())
            .collect::<Vec<_>>();
        for id in &ids {
            fs::create_dir(root.join(id)).unwrap();
        }
        workspace
            .connection
            .execute(
                "INSERT INTO attachments (id, display_name, original_filename, size_bytes, kind, locator)
                 SELECT value, 'a.txt', 'a.txt', 1, 'local_snapshot', value || '/bytes/a.txt'
                 FROM json_each(?1)",
                [serde_json::to_string(&ids).unwrap()],
            )
            .unwrap();

        thread_local! {
            static STATEMENTS: Cell<usize> = const { Cell::new(0) };
        }
        STATEMENTS.set(0);
        workspace.connection.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|_| STATEMENTS.set(STATEMENTS.get() + 1)),
        );
        let counts = workspace.attachment_browse_counts(false).unwrap();
        workspace
            .connection
            .trace_v2(TraceEventCodes::empty(), None);
        assert_eq!(counts.all, 2_049);
        let statements = STATEMENTS.get();
        assert!((1..=16).contains(&statements), "{statements} statements");
    }

    #[test]
    fn related_file_navigator_reads_share_one_recovery_pass() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let ticket = workspace.create_ticket("Current File home").unwrap();
        let files = (0..48)
            .map(|index| {
                workspace
                    .import_attachment_bytes(&index.to_string(), "report.txt", b"report", |_, _| {
                        true
                    })
                    .unwrap()
            })
            .collect::<Vec<_>>();
        workspace
            .set_ticket_attachment(&ticket.reference, &files[0].id, true)
            .unwrap();
        let filter = LibraryTagFilter::default();
        let file_type = AttachmentBrowseType::All;

        for (fixture, local_count) in [("dense", 48), ("sparse", 4)] {
            if fixture == "sparse" {
                let root = workspace.attachment_directory().unwrap();
                for file in &files[local_count..] {
                    std::fs::rename(root.join(&file.id), dir.path().join(&file.id)).unwrap();
                }
            }
            for navigator in ["Current work", "Recent", "Recent stacks"] {
                let rows = |w: &Workspace| -> Result<serde_json::Value, Error> {
                    Ok(match navigator {
                        "Current work" => serde_json::to_value(
                            w.current_work_attachment_navigator(file_type, &filter, false)?,
                        )?,
                        "Recent" => serde_json::to_value(w.browse_attachments_filtered(
                            file_type,
                            AttachmentBrowseSort::Added,
                            false,
                            50,
                            0,
                            &filter,
                        )?)?,
                        _ => serde_json::to_value(w.attachment_stack_page(
                            AttachmentStackScope::Recent,
                            file_type,
                            50,
                            0,
                            &filter,
                        )?)?,
                    })
                };
                let read = |w: &Workspace| {
                    Ok((
                        rows(w)?,
                        w.attachment_browse_counts_filtered(false, &filter)?,
                    ))
                };
                DISCOVERY_WORK.with(|work| work.set(Default::default()));
                let separate = read(&workspace).unwrap();
                let before = DISCOVERY_WORK.with(|work| work.replace(Default::default()));
                let shared = workspace.read_after_attachment_discovery(read).unwrap();
                let after = DISCOVERY_WORK.with(|work| work.get());

                assert_eq!(before.passes, 2, "{fixture} {navigator} {before:?}");
                assert_eq!(after.passes, 1, "{fixture} {navigator} {after:?}");
                assert_eq!(before.registrations, local_count * 2);
                assert_eq!(after.registrations, local_count);
                assert_eq!(shared, separate);
                assert_eq!(shared.1.all, 48);
                println!(
                    "{fixture} {navigator}: lock-held time {:?} -> {:?}",
                    before.locked, after.locked
                );
            }
        }
    }
}
