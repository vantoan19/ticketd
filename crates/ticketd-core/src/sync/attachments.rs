//! Managed Attachments in the storage: the bytes of each are one file, and a
//! shared manifest describes them, so a device can list an Attachment it has
//! not downloaded and check the bytes when it does.
//!
//! Managed Attachments sync their original bytes and immutable revision
//! payloads, while their shared identity and display name may outlive any
//! one revision. Attachments that reference a file elsewhere are not synced.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File},
    io::Write,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use super::{
    DirtyRecord, RecordKind, SyncItem, SyncNoticeKind,
    engine::{notify, touch},
    remote::{RemoteError, RemoteKey, RemoteKind, RemoteStorage, digest},
};
use crate::attachment_revisions::merge;
use crate::{
    Attachment, AttachmentKind, AttachmentPurgeState, Error, Workspace, attachments, write_scope,
};
use rusqlite::{Connection, OptionalExtension, functions::FunctionFlags, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(super) mod manifest_pages;
mod revisions;

/// The id of the manifest file, beside the device registry.
pub(super) const MANIFEST: &str = "attachments";
pub(super) const HISTORY_FORMAT: u64 = 2;
pub(super) const RETENTION_FORMAT: u64 = 3;
pub(super) const MERGE_FORMAT: u64 = 4;
const MANIFEST_FORMAT: u64 = manifest_pages::FORMAT;
/// How many received bytes pass between two saved progress values. Small, so
/// that a slow transfer still shows as moving to whoever waits for it.
// ponytail: progress moves as the storage hands bytes over (Drive: 256 KiB
// ranges), so a transfer slower than one such piece a minute still reads as
// stalled to a waiting open; have the adapter report bytes within a range if
// such links have to be waited out.
const PROGRESS_STEP: u64 = 64 * 1024;
/// Minimum time between saved progress updates after the first [`PROGRESS_STEP`],
/// so fast downloads do not flood SQLite while slow ones still report movement well
/// inside [`STALLED`].
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// `sync_attachments.failed` of an Attachment whose bytes on this device are
/// missing or damaged, so they cannot be uploaded.
const UNREADABLE_HERE: &str = "local";
/// How long a download on another connection may show no progress before an
/// open that waits for it gives up.
const STALLED: Duration = Duration::from_secs(60);
/// How many downloads of one Attachment the storage may fail in a row before
/// runs stop trying it.
const DOWNLOAD_ATTEMPTS: u32 = 3;
const CLEAN_ATTACHMENT_SYNC_CACHE_LIMIT: usize = 64;
const REVISION_RETENTION_DAYS: i64 = 30;

#[derive(Clone)]
struct CleanAttachmentSyncEntry {
    folder: String,
    manifest_version: Option<String>,
    data_version: i64,
    schema_version: i64,
    total_changes: i64,
    next_revision_expiry_at: Option<chrono::DateTime<chrono::Utc>>,
    manifest: Arc<Manifest>,
}

pub(super) struct CleanAttachmentSyncToken {
    conn_id: u64,
    entry: CleanAttachmentSyncEntry,
}

static NEXT_ATTACHMENT_SYNC_CONN_ID: AtomicU64 = AtomicU64::new(1);
static CLEAN_ATTACHMENT_SYNC_CACHE: OnceLock<Mutex<HashMap<u64, CleanAttachmentSyncEntry>>> =
    OnceLock::new();

fn clean_attachment_sync_cache() -> &'static Mutex<HashMap<u64, CleanAttachmentSyncEntry>> {
    CLEAN_ATTACHMENT_SYNC_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn attachment_sync_conn_id(connection: &Connection, create: bool) -> Option<u64> {
    if let Ok(id) = connection.query_row("SELECT ticketd_attachment_sync_conn_id()", [], |row| {
        row.get::<_, i64>(0)
    }) {
        return u64::try_from(id).ok();
    }
    if !create {
        return None;
    }
    let id = NEXT_ATTACHMENT_SYNC_CONN_ID.fetch_add(1, Ordering::Relaxed);
    let id_i64 = i64::try_from(id).ok()?;
    connection
        .create_scalar_function(
            "ticketd_attachment_sync_conn_id",
            0,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            move |_| Ok(id_i64),
        )
        .ok()?;
    Some(id)
}

fn attachment_sync_db_stamp(connection: &Connection) -> Result<(i64, i64, i64), Error> {
    let data_version: i64 = connection.query_row("PRAGMA data_version", [], |row| row.get(0))?;
    let schema_version: i64 =
        connection.query_row("PRAGMA schema_version", [], |row| row.get(0))?;
    let total_changes: i64 = connection
        .prepare_cached("SELECT total_changes()")?
        .query_row([], |row| row.get(0))?;
    Ok((data_version, schema_version, total_changes))
}

fn lookup_clean_attachment_sync(
    connection: &Connection,
    folder: &str,
    manifest_version: Option<&str>,
) -> Result<Option<Arc<Manifest>>, Error> {
    if clean_attachment_sync_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
    {
        return Ok(None);
    }
    let Some(conn_id) = attachment_sync_conn_id(connection, false) else {
        return Ok(None);
    };
    let (data_version, schema_version, total_changes) = attachment_sync_db_stamp(connection)?;
    let now = chrono::Utc::now();
    let cache = clean_attachment_sync_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let hit = cache.get(&conn_id).filter(|entry| {
        entry.folder == folder
            && entry.manifest_version.as_deref() == manifest_version
            && entry.data_version == data_version
            && entry.schema_version == schema_version
            && entry.total_changes == total_changes
            && entry
                .next_revision_expiry_at
                .is_none_or(|expiry| now < expiry)
    });
    Ok(hit.map(|entry| Arc::clone(&entry.manifest)))
}

fn record_clean_attachment_sync(
    connection: &Connection,
    folder: &str,
    manifest_version: Option<&str>,
    next_revision_expiry_at: Option<chrono::DateTime<chrono::Utc>>,
    manifest: Arc<Manifest>,
) -> Result<(), Error> {
    let Some(conn_id) = attachment_sync_conn_id(connection, true) else {
        return Ok(());
    };
    let (data_version, schema_version, total_changes) = attachment_sync_db_stamp(connection)?;
    let mut cache = clean_attachment_sync_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if cache.len() >= CLEAN_ATTACHMENT_SYNC_CACHE_LIMIT && !cache.contains_key(&conn_id) {
        cache.clear();
    }
    cache.insert(
        conn_id,
        CleanAttachmentSyncEntry {
            folder: folder.to_owned(),
            manifest_version: manifest_version.map(str::to_owned),
            data_version,
            schema_version,
            total_changes,
            next_revision_expiry_at,
            manifest,
        },
    );
    Ok(())
}

pub(super) fn matching_clean_attachment_sync(
    connection: &Connection,
) -> Option<CleanAttachmentSyncToken> {
    if clean_attachment_sync_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
    {
        return None;
    }
    let conn_id = attachment_sync_conn_id(connection, false)?;
    let (data_version, schema_version, total_changes) =
        attachment_sync_db_stamp(connection).ok()?;
    let mut cache = clean_attachment_sync_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = cache.get(&conn_id)
        && existing.data_version == data_version
        && existing.schema_version == schema_version
        && existing.total_changes == total_changes
    {
        return Some(CleanAttachmentSyncToken {
            conn_id,
            entry: existing.clone(),
        });
    }
    cache.remove(&conn_id);
    None
}

pub(super) fn advance_clean_attachment_sync(
    connection: &Connection,
    token: Option<CleanAttachmentSyncToken>,
) {
    if let Some(token) = token {
        if let Ok((data_version, schema_version, total_changes)) =
            attachment_sync_db_stamp(connection)
            && data_version == token.entry.data_version
            && schema_version == token.entry.schema_version
        {
            let mut cache = clean_attachment_sync_cache()
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if cache.len() >= CLEAN_ATTACHMENT_SYNC_CACHE_LIMIT
                && !cache.contains_key(&token.conn_id)
            {
                cache.clear();
            }
            cache.insert(
                token.conn_id,
                CleanAttachmentSyncEntry {
                    total_changes,
                    ..token.entry
                },
            );
            return;
        }
        clean_attachment_sync_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&token.conn_id);
    } else if !clean_attachment_sync_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
        && let Some(conn_id) = attachment_sync_conn_id(connection, false)
    {
        clean_attachment_sync_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&conn_id);
    }
}

fn has_unreadable_revision_notice(connection: &Connection) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(
                SELECT 1 FROM sync_notices
                WHERE cause >= 'attachment-revision:' AND cause < 'attachment-revision;'
            )",
        )?
        .query_row([], |row| row.get(0))?)
}

fn next_revision_expiry_at(
    connection: &Connection,
) -> Result<Option<chrono::DateTime<chrono::Utc>>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT r.replaced_at
         FROM attachment_revisions r
         JOIN attachments a ON a.id = r.attachment_id
         WHERE r.expired_at IS NULL
           AND r.label IS NULL
           AND r.replaced_at IS NOT NULL
           AND a.kind = 'local_snapshot'
           AND a.quarantined = 0
           AND a.purge_state = 'retained'",
    )?;
    let mut rows = statement.query([])?;
    let mut earliest: Option<chrono::DateTime<chrono::Utc>> = None;
    while let Some(row) = rows.next()? {
        let replaced_at: String = row.get(0)?;
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(&replaced_at)
            && let Some(deadline) = parsed
                .to_utc()
                .checked_add_signed(chrono::Duration::days(REVISION_RETENTION_DAYS))
        {
            earliest = Some(match earliest {
                Some(current) => current.min(deadline),
                None => deadline,
            });
        }
    }
    Ok(earliest)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// The display name.
    name: String,
    filename: String,
    size: u64,
    sha256: String,
    /// The version of the bytes file in the storage.
    version: String,
    #[serde(default)]
    added_at: Option<String>,
    /// What a newer ticketd keeps here, written back as it was read.
    #[serde(flatten)]
    other: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Manifest {
    #[serde(default)]
    attachments: BTreeMap<String, Entry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    histories: BTreeMap<String, revisions::ManifestHistory>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    merges: BTreeMap<String, serde_json::Value>,
    #[serde(flatten)]
    other: BTreeMap<String, serde_json::Value>,
}

impl super::setup::SharedFormat for Manifest {
    fn format(&self) -> Option<u64> {
        self.other.get("format").and_then(serde_json::Value::as_u64)
    }

    fn prepare_format(&mut self) -> u64 {
        let previous_format = self.format();
        let has_retention = self
            .histories
            .values()
            .any(revisions::ManifestHistory::has_retention);
        let format = if previous_format == Some(manifest_pages::FORMAT) {
            manifest_pages::FORMAT
        } else if !self.merges.is_empty() || previous_format == Some(MERGE_FORMAT) {
            MERGE_FORMAT
        } else if has_retention || previous_format == Some(RETENTION_FORMAT) {
            RETENTION_FORMAT
        } else if !self.histories.is_empty() {
            HISTORY_FORMAT
        } else {
            super::setup::SHARED_FORMAT
        };
        self.set_format(format);
        format
    }

    fn set_format(&mut self, format: u64) {
        self.other
            .insert("format".into(), serde_json::Value::from(format));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentAvailabilityState {
    Downloaded,
    Downloading,
    NotDownloaded,
}

/// Whether an Attachment's bytes are on this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentAvailability {
    pub id: String,
    pub state: AttachmentAvailabilityState,
    /// Percent received, while downloading.
    pub progress: Option<u8>,
    /// Why runs gave up fetching these bytes, while they are not here: the
    /// storage's words, or empty when none was kept. `None` when nothing failed.
    #[serde(default)]
    pub failure: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Attachment bytes this device is still to fetch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentDownloads {
    pub count: u64,
    pub bytes_left: u64,
}

/// What a manifest entry must satisfy before any of it names a local file.
fn usable(id: &str, entry: &Entry) -> bool {
    crate::sync_files::is_guid(id)
        && attachments::valid_filename(&entry.filename)
        && !entry.name.trim().is_empty()
        && entry.sha256.len() == 64
        && entry.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        && i64::try_from(entry.size).is_ok()
}

fn merge_key(merge: &merge::Merge) -> String {
    format!("{}:{}", merge.target_id, merge.revision_id)
}

fn merge_is_readable(manifest: &Manifest, merge: &merge::Merge) -> bool {
    if !merge.valid() {
        return false;
    }
    let has_kept = |file: &str, version: &str| {
        manifest
            .histories
            .get(file)
            .and_then(revisions::ManifestHistory::readable)
            .is_some_and(|history| history.has_kept_payload(version))
    };
    has_kept(&merge.source.id, &merge.frozen_revision)
        && has_kept(&merge.target_id, &merge.revision_id)
}

fn readable_merge(manifest: &Manifest, value: &serde_json::Value) -> Option<merge::Merge> {
    let merge: merge::Merge = serde_json::from_value(value.clone()).ok()?;
    merge_is_readable(manifest, &merge).then_some(merge)
}

fn attachment_exists(connection: &Connection, id: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM attachments WHERE id=?1 AND kind='local_snapshot')",
        [id],
        |row| row.get(0),
    )?)
}

macro_rules! retained_local {
    () => {
        "FROM attachments a
         WHERE a.kind = 'local_snapshot' AND a.quarantined = 0 AND a.purge_state = 'retained'"
    };
}

macro_rules! original_locator {
    () => {
        "a.locator = a.id || '/bytes/' || a.original_filename"
    };
}

macro_rules! manifest_ids_cte {
    () => {
        "WITH manifest_ids AS MATERIALIZED (
            SELECT j.key AS id FROM sync_files f, json_each(f.content, '$.attachments') j
            WHERE f.kind = 'devices' AND f.id = ?1 AND json_valid(f.content)
              AND json_type(f.content, '$.attachments') = 'object'
            UNION
            SELECT j.key AS id FROM sync_files f, json_each(f.content, '$.histories') j
            WHERE f.kind = 'devices' AND f.id = ?1 AND json_valid(f.content)
              AND json_type(f.content, '$.histories') = 'object'
        )"
    };
}

const PENDING_UPLOADS_COUNT_SQL: &str = concat!(
    manifest_ids_cte!(),
    " SELECT COUNT(*) ",
    retained_local!(),
    " AND a.id NOT IN (SELECT id FROM sync_attachments)
      AND (",
    original_locator!(),
    " OR a.id NOT IN (SELECT id FROM manifest_ids))"
);

const PENDING_UPLOADS_PAGE_SQL: &str = concat!(
    manifest_ids_cte!(),
    " SELECT a.rowid, a.id, a.display_name, a.size_bytes ",
    retained_local!(),
    " AND a.id NOT IN (SELECT id FROM sync_attachments)
      AND (",
    original_locator!(),
    " OR a.id NOT IN (SELECT id FROM manifest_ids))
      ORDER BY a.rowid LIMIT ?2"
);

const PENDING_UPLOADS_REMAINING_SQL: &str = concat!(
    manifest_ids_cte!(),
    " SELECT COUNT(*) ",
    retained_local!(),
    " AND a.rowid > ?2
      AND a.id NOT IN (SELECT id FROM sync_attachments)
      AND (",
    original_locator!(),
    " OR a.id NOT IN (SELECT id FROM manifest_ids))"
);

fn is_original_locator(locator: &str, id: &str, original_filename: &str) -> bool {
    locator
        .strip_prefix(id)
        .and_then(|rest| rest.strip_prefix("/bytes/"))
        == Some(original_filename)
}

struct LocalAttachmentRow {
    name: String,
    original_filename: String,
    size_bytes: Option<u64>,
    added_at: Option<String>,
    local_snapshot: bool,
    quarantined: bool,
    retained: bool,
    locator: String,
    is_original_locator: bool,
    state: Option<String>,
    version: Option<String>,
    sha256: Option<String>,
}

struct LocalAttachmentScan {
    rows: HashMap<String, LocalAttachmentRow>,
    renamed: BTreeMap<String, String>,
    pending: Vec<Attachment>,
    has_unreadable: bool,
}

/// Pre-index all local attachment rows and their sync receipts in one scan for
/// upload planning, manifest publishing, and incoming diffing.
fn scan_local_attachments(
    connection: &Connection,
    changed: &BTreeSet<&str>,
) -> Result<LocalAttachmentScan, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT a.id, a.display_name, a.original_filename, a.size_bytes, a.locator,
                a.kind, a.quarantined, a.added_at, a.purge_state,
                s.state, s.version, s.sha256, s.failed
         FROM attachments a
         LEFT JOIN sync_attachments s ON s.id = a.id
         ORDER BY a.rowid",
    )?;
    let mut rows_cursor = statement.query([])?;
    let mut rows = HashMap::new();
    let mut renamed = BTreeMap::new();
    let mut pending = Vec::new();
    let mut has_unreadable = false;
    while let Some(row) = rows_cursor.next()? {
        let id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let original_filename: String = row.get(2)?;
        let size_bytes: Option<u64> = row.get(3)?;
        let locator: String = row.get(4)?;
        let kind: String = row.get(5)?;
        let quarantined: bool = row.get(6)?;
        let added_at: Option<String> = row.get(7)?;
        let purge_state: String = row.get(8)?;
        let state: Option<String> = row.get(9)?;
        let version: Option<String> = row.get(10)?;
        let sha256: Option<String> = row.get(11)?;
        let failed: Option<String> = row.get(12)?;

        let local_snapshot = kind == "local_snapshot";
        let retained = purge_state == "retained";
        let original_locator = is_original_locator(&locator, &id, &original_filename);
        if failed.as_deref() == Some(UNREADABLE_HERE) {
            has_unreadable = true;
        }
        if changed.contains(id.as_str()) {
            renamed.insert(id.clone(), name.clone());
        }
        let awaiting_initial_upload = local_snapshot
            && !quarantined
            && retained
            && original_locator
            && (state.is_none()
                || (failed.as_deref() == Some(UNREADABLE_HERE) && version.is_none()));
        if awaiting_initial_upload {
            pending.push(Attachment {
                id: id.clone(),
                display_name: name.clone(),
                original_filename: original_filename.clone(),
                size_bytes,
                locator: locator.clone(),
                kind: AttachmentKind::LocalSnapshot,
                uploaded_copy: false,
                quarantined: false,
                added_at: added_at.clone(),
                purge_state: AttachmentPurgeState::Retained,
            });
        }
        rows.insert(
            id,
            LocalAttachmentRow {
                name,
                original_filename,
                size_bytes,
                added_at,
                local_snapshot,
                quarantined,
                retained,
                locator,
                is_original_locator: original_locator,
                state,
                version,
                sha256,
            },
        );
    }
    Ok(LocalAttachmentScan {
        rows,
        renamed,
        pending,
        has_unreadable,
    })
}

/// The legacy transfer writes the original locators that still need an upload.
#[cfg(test)]
fn awaiting_upload(connection: &Connection) -> Result<Vec<Attachment>, Error> {
    Ok(scan_local_attachments(connection, &BTreeSet::new())?.pending)
}

/// Count all the pending Attachments while naming only what fits in the status.
pub(super) fn pending_uploads(
    connection: &Connection,
    limit: usize,
) -> Result<(u64, Vec<SyncItem>), Error> {
    // Status includes files awaiting first publication through history as well.
    if limit == 0 {
        let total = connection
            .prepare_cached(PENDING_UPLOADS_COUNT_SQL)?
            .query_row([MANIFEST], |row| row.get(0))?;
        return Ok((total, Vec::new()));
    }

    let mut statement = connection.prepare_cached(PENDING_UPLOADS_PAGE_SQL)?;
    let mut rows = statement.query(params![MANIFEST, limit])?;
    let mut page = Vec::new();
    let mut last_rowid = None;
    while let Some(row) = rows.next()? {
        last_rowid = Some(row.get::<_, i64>(0)?);
        page.push(SyncItem {
            kind: RecordKind::Attachment,
            id: row.get(1)?,
            title: row.get(2)?,
            reference: None,
            size_bytes: row.get(3)?,
        });
    }
    drop(rows);
    drop(statement);

    let mut total = page.len() as u64;
    // A short page already counted everything. A full page only needs the
    // remaining rows, in the same read snapshot as the names.
    if let Some(last_rowid) = last_rowid.filter(|_| page.len() == limit) {
        total += connection
            .prepare_cached(PENDING_UPLOADS_REMAINING_SQL)?
            .query_row(params![MANIFEST, last_rowid], |row| row.get::<_, u64>(0))?;
    }
    Ok((total, page))
}

fn mark_upload_unreadable(connection: &Connection, id: &str) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO sync_attachments (id, sha256, state, failed) VALUES (?1, '', 'downloaded', ?2)
         ON CONFLICT(id) DO NOTHING",
        params![id, UNREADABLE_HERE],
    )?;
    Ok(())
}

/// What is downloading now, plus everything not downloaded when downloads are automatic.
pub(super) fn downloads(
    connection: &Connection,
    automatic: bool,
) -> Result<AttachmentDownloads, Error> {
    Ok(connection.query_row(
        "SELECT COUNT(*), COALESCE(SUM(MAX(a.size_bytes - s.progress, 0)), 0) FROM sync_attachments s JOIN attachments a ON a.id = s.id
         WHERE s.state = 'downloading' OR (?1 AND s.state = 'not_downloaded' AND s.failed IS NOT s.version)",
        [automatic],
        |row| {
            Ok(AttachmentDownloads {
                count: row.get(0)?,
                bytes_left: row.get(1)?,
            })
        },
    )?)
}

struct DownloadReceipt<'a> {
    id: &'a str,
    locator: &'a str,
    sha256: &'a str,
    version: &'a str,
}

impl DownloadReceipt<'_> {
    fn matches(&self, connection: &Connection, state: &str) -> Result<bool, Error> {
        Ok(connection
            .prepare_cached(
                "SELECT EXISTS(
                    SELECT 1 FROM sync_attachments s JOIN attachments a ON a.id = s.id
                    WHERE s.id = ?1 AND a.locator = ?2 AND s.sha256 = ?3 AND s.version = ?4
                        AND s.state = ?5 AND a.purge_state = 'retained'
                )",
            )?
            .query_row(
                params![self.id, self.locator, self.sha256, self.version, state],
                |row| row.get(0),
            )?)
    }
}

/// Writes downloaded bytes to a file while hashing them in a single pass.
pub(super) struct HashingWriter {
    file: File,
    hash: Sha256,
    received: u64,
}

impl HashingWriter {
    pub(super) fn new(file: File) -> Self {
        Self {
            file,
            hash: Sha256::new(),
            received: 0,
        }
    }

    pub(super) fn finish(self) -> std::io::Result<(File, String, u64)> {
        sync_file(&self.file)?;
        Ok((self.file, hex(self.hash), self.received))
    }
}

impl Write for HashingWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hash.update(&bytes[..written]);
        self.received += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

use crate::backup_archive::sync_file;

/// Worker-safe variant of [`Receiving`] that sends progress updates to the calling thread.
struct StagedReceiving<'a> {
    file: File,
    hash: Sha256,
    received: u64,
    saved: u64,
    last_reported: Instant,
    job_idx: usize,
    progress: &'a std::sync::mpsc::Sender<(usize, u64)>,
    fault: Option<std::io::Error>,
}

impl Write for StagedReceiving<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(bytes).inspect_err(|error| {
            self.fault = Some(std::io::Error::new(error.kind(), error.to_string()));
        })?;
        self.hash.update(&bytes[..written]);
        self.received += written as u64;
        if self.received >= self.saved + PROGRESS_STEP
            && (self.saved == 0 || self.last_reported.elapsed() >= PROGRESS_INTERVAL)
        {
            self.saved = self.received;
            self.last_reported = Instant::now();
            let _ = self.progress.send((self.job_idx, self.received));
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush().inspect_err(|error| {
            self.fault = Some(std::io::Error::new(error.kind(), error.to_string()));
        })
    }
}

const DOWNLOAD_BATCH: usize = 16;
const DOWNLOAD_WORKERS: usize = 4;

/// Writes received bytes to the staged file, hashing them and saving how far
/// the download is so another connection can show it.
struct Receiving<'a> {
    file: File,
    hash: Sha256,
    received: u64,
    saved: u64,
    last_reported: Instant,
    connection: &'a Connection,
    receipt: &'a DownloadReceipt<'a>,
    /// Why a write failed here. The storage reports any failed write of its
    /// output as a failure of its own, so this is how a fault of this device
    /// (a full disk) is told from one of the storage.
    fault: Option<std::io::Error>,
}

impl Write for Receiving<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.receive(bytes).inspect_err(|error| {
            self.fault = Some(std::io::Error::new(error.kind(), error.to_string()));
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl Receiving<'_> {
    fn receive(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hash.update(&bytes[..written]);
        self.received += written as u64;
        if self.received - self.saved >= PROGRESS_STEP
            && (self.saved == 0 || self.last_reported.elapsed() >= PROGRESS_INTERVAL)
        {
            self.saved = self.received;
            self.last_reported = Instant::now();
            // The desktop rechecks active downloads on its shared poll. Only
            // start and completion update the Workspace change token.
            self.connection
                .prepare_cached(
                    "UPDATE sync_attachments SET progress = ?5
                     WHERE id = ?1 AND sha256 = ?3 AND version = ?4 AND state = 'downloading'
                        AND EXISTS(SELECT 1 FROM attachments WHERE id = ?1 AND locator = ?2
                            AND purge_state = 'retained')",
                )
                .map_err(std::io::Error::other)?
                .execute(params![
                    self.receipt.id,
                    self.receipt.locator,
                    self.receipt.sha256,
                    self.receipt.version,
                    self.received,
                ])
                .map_err(std::io::Error::other)?;
        }
        Ok(written)
    }
}

fn hex(hash: Sha256) -> String {
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn published_from_manifest(manifest: &Manifest) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut payloads: BTreeSet<String> = manifest.attachments.keys().cloned().collect();
    for history in manifest.histories.values() {
        if let Some(history) = history.readable() {
            payloads.extend(history.stored_payloads().map(str::to_owned));
        }
    }
    (manifest.attachments.keys().cloned().collect(), payloads)
}

impl Workspace {
    /// The Files the shared manifest lists, and the payloads it says are stored.
    pub(super) fn published_attachments(
        &self,
    ) -> Result<(BTreeSet<String>, BTreeSet<String>), Error> {
        let manifest = self.cached_attachment_manifest()?;
        Ok(published_from_manifest(&manifest))
    }

    /// Upload the bytes of Attachments the storage does not hold, then bring
    /// the manifest and this Workspace's Attachment records in line. Runs
    /// before records sync, so a record never names an Attachment whose bytes
    /// are not in the storage or whose record is not here.
    pub(super) fn sync_attachment_records(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        manifest: Option<&str>,
    ) -> Result<Arc<Manifest>, Error> {
        let manifest_version = manifest;
        if let Some(cached) =
            lookup_clean_attachment_sync(&self.connection, folder, manifest_version)?
        {
            return Ok(cached);
        }
        let marks: Vec<DirtyRecord> = self
            .connection
            .prepare_cached(
                "SELECT kind, id, mark FROM sync_dirty WHERE kind = 'attachment' ORDER BY mark",
            )?
            .query_map([], |row| {
                Ok(DirtyRecord {
                    kind: row.get(0)?,
                    id: row.get(1)?,
                    mark: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let changed: BTreeSet<&str> = marks.iter().map(|dirty| dirty.id.as_str()).collect();

        let loaded_manifest: super::setup::LoadedShared<Manifest> =
            self.load_shared_file(remote, folder, MANIFEST, manifest_version)?;
        let loaded_version_matches = loaded_manifest.version.as_deref() == manifest_version;
        let stamp_before_histories = attachment_sync_db_stamp(&self.connection)?;
        let histories = self.upload_attachment_histories(
            remote,
            folder,
            manifest_version,
            Some(&loaded_manifest.value),
        )?;
        let histories_wrote_db =
            attachment_sync_db_stamp(&self.connection)? != stamp_before_histories;
        let local_merges: Vec<(String, merge::Merge)> = merge::all(&self.connection)?
            .into_iter()
            .map(|merge| (merge_key(&merge), merge))
            .collect();
        let LocalAttachmentScan {
            rows: mut local_rows,
            renamed,
            pending,
            has_unreadable,
        } = scan_local_attachments(&self.connection, &changed)?;
        let had_pending = !pending.is_empty();
        let mut uploaded = BTreeSet::new();
        if !pending.is_empty() {
            let root = self.attachment_directory()?;
            enum UploadOutcome {
                Stored { sha256: String, version: String },
                Unreadable(String),
            }
            for chunk in pending.chunks(super::engine::transfers::BATCH) {
                let batch_items: Vec<Attachment> = chunk.to_vec();
                let mut completed: Vec<(Attachment, UploadOutcome)> =
                    Vec::with_capacity(batch_items.len());
                let batch_result = super::engine::transfers::run_batch(
                    batch_items,
                    |attachment| {
                        // Keep the selected original locator even if Replace moves the current row.
                        let mut file = match crate::attachment_previews::open_retained_snapshot_in(
                            &root, attachment,
                        ) {
                            Ok((_, file)) => file,
                            // Bytes that are missing or damaged here cannot be offered to
                            // other devices. Report once without blocking the batch.
                            Err(error) => {
                                return Ok(UploadOutcome::Unreadable(
                                    Error::Attachment(error.message).to_string(),
                                ));
                            }
                        };
                        let key = RemoteKey::new(RemoteKind::Attachment, attachment.id.clone());
                        let mut computed = None;
                        let stored = match remote.write_with_digest(
                            folder,
                            &key,
                            &attachment.original_filename,
                            None,
                            &mut file,
                            None,
                            &mut computed,
                        ) {
                            Ok(stored) => stored,
                            // Already there, from an interrupted run or another device.
                            Err(RemoteError::PreconditionFailed {
                                current: Some(stored),
                            }) => *stored,
                            Err(RemoteError::Other(msg))
                                if computed.is_none()
                                    && msg == "cannot read the content to upload" =>
                            {
                                return Ok(UploadOutcome::Unreadable(
                                    Error::Remote(RemoteError::Other(msg)).to_string(),
                                ));
                            }
                            Err(error) => return Err(error.into()),
                        };
                        let (sha256, _) = match computed {
                            Some(computed) => computed,
                            None => digest(&mut file)?,
                        };
                        Ok(UploadOutcome::Stored {
                            sha256,
                            version: stored.version,
                        })
                    },
                    |attachment, outcome| {
                        completed.push((attachment, outcome?));
                        Ok(())
                    },
                );
                // Commit every upload that finished in this batch even if a later one failed.
                if !completed.is_empty() {
                    crate::write_scope::run(&self.connection, |scope| {
                        let mut stored_any = false;
                        let mut upsert = scope.prepare_cached(
                            "INSERT INTO sync_attachments (id, sha256, version, state) VALUES (?1, ?2, ?3, 'downloaded')
                             ON CONFLICT(id) DO UPDATE SET sha256 = excluded.sha256, version = excluded.version, failed = NULL",
                        )?;
                        for (attachment, outcome) in completed {
                            match outcome {
                                UploadOutcome::Stored { sha256, version } => {
                                    upsert.execute(params![attachment.id, sha256, version])?;
                                    if let Some(local) = local_rows.get_mut(&attachment.id) {
                                        local.state = Some("downloaded".to_owned());
                                        local.version = Some(version);
                                        local.sha256 = Some(sha256);
                                    }
                                    uploaded.insert(attachment.id);
                                    stored_any = true;
                                }
                                UploadOutcome::Unreadable(reason) => {
                                    mark_upload_unreadable(scope, &attachment.id)?;
                                    if let Some(local) = local_rows.get_mut(&attachment.id)
                                        && local.state.is_none()
                                    {
                                        local.state = Some("downloaded".to_owned());
                                        local.sha256 = Some(String::new());
                                    }
                                    notify(
                                        scope,
                                        &format!("attachment-here:{}", attachment.id),
                                        &SyncNoticeKind::UnreadableFile {
                                            path: format!(
                                                "attachments/{}",
                                                attachment.original_filename
                                            ),
                                            reason,
                                        },
                                    )?;
                                }
                            }
                        }
                        if stored_any {
                            touch(scope)?;
                        }
                        Ok(())
                    })?;
                }
                batch_result?;
            }
        }

        let initial_manifest = &loaded_manifest.value;
        let mut held: Vec<(String, Entry)> = Vec::new();
        for (id, local) in &local_rows {
            if local.state.as_deref() != Some("downloaded") || !local.is_original_locator {
                continue;
            }
            let (Some(version), Some(size)) = (&local.version, local.size_bytes) else {
                continue;
            };
            // Skip Entry allocations when the manifest already matches a non-uploaded row.
            if initial_manifest.attachments.contains_key(id) && !uploaded.contains(id) {
                continue;
            }
            held.push((
                id.clone(),
                Entry {
                    name: local.name.clone(),
                    filename: local.original_filename.clone(),
                    size,
                    sha256: local.sha256.clone().unwrap_or_default(),
                    version: version.clone(),
                    added_at: local.added_at.clone(),
                    other: BTreeMap::new(),
                },
            ));
        }
        let needs_manifest_write = histories.iter().any(|(id, history)| {
            (history.index_entry(id).is_some() && !initial_manifest.attachments.contains_key(id))
                || !history.matches_manifest(id, initial_manifest)
        }) || held.iter().any(|(id, entry)| {
            match initial_manifest.attachments.get(id) {
                None => true,
                Some(listed) => uploaded.contains(id) && listed.version != entry.version,
            }
        }) || local_merges.iter().any(|(key, merge)| {
            if !merge_is_readable(initial_manifest, merge) {
                return false;
            }
            let existing = initial_manifest.merges.get(key);
            existing.is_none()
                || (merge.undone_at.is_some()
                    && existing
                        .and_then(|value| readable_merge(initial_manifest, value))
                        .is_some_and(|earlier| earlier.undone_at.is_none()))
        }) || renamed.iter().any(|(id, name)| {
            initial_manifest
                .attachments
                .get(id)
                .is_some_and(|listed| listed.name != *name)
        });
        let manifest: Manifest = if needs_manifest_write {
            let mut serialize_error: Option<Error> = None;
            let committed = self.commit_shared_file(
                remote,
                folder,
                MANIFEST,
                loaded_manifest,
                &mut |manifest: &mut Manifest| {
                    let mut written = false;
                    for (id, history) in &histories {
                        if let Some(entry) = history.index_entry(id)
                            && !manifest.attachments.contains_key(id)
                        {
                            manifest.attachments.insert(id.clone(), entry.clone());
                            written = true;
                        }
                        written |= history.publish(id, manifest);
                    }
                    for (id, entry) in &held {
                        match manifest.attachments.get_mut(id) {
                            None => {
                                manifest.attachments.insert(id.clone(), entry.clone());
                                written = true;
                            }
                            Some(listed) => {
                                // Only the device that just wrote the bytes knows better
                                // than the manifest where they are.
                                if uploaded.contains(id) && listed.version != entry.version {
                                    listed.version.clone_from(&entry.version);
                                    listed.sha256.clone_from(&entry.sha256);
                                    written = true;
                                }
                            }
                        }
                    }
                    for (key, merge) in &local_merges {
                        if !merge_is_readable(manifest, merge) {
                            continue;
                        }
                        let existing = manifest.merges.get(key);
                        if existing.is_none()
                            || (merge.undone_at.is_some()
                                && existing
                                    .and_then(|value| readable_merge(manifest, value))
                                    .is_some_and(|earlier| earlier.undone_at.is_none()))
                        {
                            match serde_json::to_value(merge) {
                                Ok(value) => {
                                    manifest.merges.insert(key.clone(), value);
                                    written = true;
                                }
                                Err(error) => {
                                    serialize_error = Some(error.into());
                                    return false;
                                }
                            }
                        }
                    }
                    // A rename is published whether or not the bytes are here.
                    for (id, name) in &renamed {
                        if let Some(listed) = manifest.attachments.get_mut(id)
                            && listed.name != *name
                        {
                            listed.name.clone_from(name);
                            written = true;
                        }
                    }
                    written
                },
            )?;
            if let Some(error) = serialize_error {
                return Err(error);
            }
            committed
        } else if !loaded_manifest.kept {
            self.commit_shared_file(remote, folder, MANIFEST, loaded_manifest, &mut |_| false)?
        } else {
            loaded_manifest.value
        };

        // Read-only diff against pre-indexed local rows so idle sync runs never acquire a SQLite write lock.
        let mut to_insert: Vec<(&str, &Entry)> = Vec::new();
        let mut inserted_ids: BTreeSet<&str> = BTreeSet::new();
        let mut to_rename: Vec<(&str, &str)> = Vec::new();
        let mut to_update_version: Vec<(&str, &Entry)> = Vec::new();
        for (id, entry) in &manifest.attachments {
            if !usable(id, entry) {
                continue;
            }
            let has_history = manifest
                .histories
                .get(id)
                .and_then(revisions::ManifestHistory::readable)
                .is_some();
            match local_rows.get(id.as_str()) {
                None => {
                    inserted_ids.insert(id.as_str());
                    to_insert.push((id.as_str(), entry));
                }
                Some(local) => {
                    if local.name != entry.name && !changed.contains(id.as_str()) {
                        to_rename.push((id.as_str(), entry.name.as_str()));
                    }
                    if !has_history
                        && local.state.as_deref() != Some("downloaded")
                        && local.version.as_deref() != Some(entry.version.as_str())
                    {
                        to_update_version.push((id.as_str(), entry));
                    }
                }
            }
        }
        let mut merges_to_apply: Vec<merge::Merge> = Vec::new();
        let mut merge_changed_sources: BTreeSet<String> = BTreeSet::new();
        if !manifest.merges.is_empty() {
            let mut local_merges_map: std::collections::HashMap<
                (String, String),
                (String, String, Option<String>),
            > = std::collections::HashMap::new();
            let mut statement = self.connection.prepare_cached(
                "SELECT target_id, revision_id, source_id, request_id, undone_at FROM attachment_merges",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                local_merges_map.insert(
                    (row.get(0)?, row.get(1)?),
                    (row.get(2)?, row.get(3)?, row.get(4)?),
                );
            }
            let is_local_snapshot = |id: &str| {
                inserted_ids.contains(id)
                    || local_rows.get(id).is_some_and(|local| local.local_snapshot)
            };
            for merge in manifest
                .merges
                .values()
                .filter_map(|value| readable_merge(&manifest, value))
            {
                if !is_local_snapshot(&merge.source.id) || !is_local_snapshot(&merge.target_id) {
                    continue;
                }
                let needs_store = match local_merges_map
                    .get(&(merge.target_id.clone(), merge.revision_id.clone()))
                {
                    None => true,
                    Some((source_id, request_id, undone_at)) => {
                        source_id == &merge.source.id
                            && request_id == &merge.request_id
                            && undone_at.is_none()
                            && merge.undone_at.is_some()
                    }
                };
                if needs_store {
                    merge_changed_sources.insert(merge.source.id.clone());
                    merges_to_apply.push(merge);
                }
            }
        }
        let mut histories_to_apply: Vec<(&str, &revisions::History)> = Vec::new();
        if !manifest.histories.is_empty() {
            let mut local_revisions: std::collections::HashMap<
                String,
                Vec<revisions::LocalRevisionSummary>,
            > = std::collections::HashMap::new();
            {
                let mut statement = self.connection.prepare_cached(
                    "SELECT attachment_id, id, payload_id, saved_at, label, replaced_at, expired_at
                     FROM attachment_revisions",
                )?;
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    local_revisions.entry(row.get(0)?).or_default().push(
                        revisions::LocalRevisionSummary {
                            id: row.get(1)?,
                            payload_id: row.get(2)?,
                            saved_at: row.get(3)?,
                            label: row.get(4)?,
                            replaced_at: row.get(5)?,
                            expired_at: row.get(6)?,
                        },
                    );
                }
            }
            let mut active_merges: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            {
                let mut statement = self.connection.prepare_cached(
                    "SELECT source_id, frozen_revision FROM active_attachment_merges",
                )?;
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    active_merges.insert(row.get(0)?, row.get(1)?);
                }
            }
            for (id, listed) in &manifest.histories {
                let Some(history) = listed.readable() else {
                    continue;
                };
                if !manifest
                    .attachments
                    .get(id)
                    .is_some_and(|entry| usable(id, entry))
                {
                    continue;
                }
                if inserted_ids.contains(id.as_str()) || merge_changed_sources.contains(id.as_str())
                {
                    histories_to_apply.push((id.as_str(), history));
                    continue;
                }
                let Some(local) = local_rows.get(id.as_str()) else {
                    continue;
                };
                if !local.local_snapshot || local.quarantined || !local.retained {
                    continue;
                }
                if history.needs_apply(
                    id,
                    &local.locator,
                    local.version.as_deref(),
                    local.sha256.as_deref(),
                    local_revisions.get(id.as_str()).map(Vec::as_slice),
                    active_merges.get(id.as_str()).map(String::as_str),
                ) {
                    histories_to_apply.push((id.as_str(), history));
                }
            }
        }
        let applied_incoming = !to_insert.is_empty()
            || !to_rename.is_empty()
            || !to_update_version.is_empty()
            || !merges_to_apply.is_empty()
            || !histories_to_apply.is_empty();
        if applied_incoming {
            self.applying_incoming(None, |workspace| {
                let connection = &workspace.connection;
                for (id, entry) in &to_insert {
                    connection
                        .prepare_cached(
                            "INSERT OR IGNORE INTO attachments (id, display_name, original_filename, size_bytes, kind, locator, added_at) VALUES (?1, ?2, ?3, ?4, 'local_snapshot', ?5, ?6)",
                        )?
                        .execute(params![
                            id,
                            entry.name,
                            entry.filename,
                            entry.size,
                            format!("{id}/bytes/{}", entry.filename),
                            entry.added_at
                        ])?;
                    connection
                        .prepare_cached(
                            "INSERT OR IGNORE INTO sync_attachments (id, sha256, version, state) VALUES (?1, ?2, ?3, 'not_downloaded')",
                        )?
                        .execute(params![id, entry.sha256, entry.version])?;
                }
                for (id, name) in &to_rename {
                    connection
                        .prepare_cached("UPDATE attachments SET display_name = ?2 WHERE id = ?1")?
                        .execute(params![id, name])?;
                }
                for (id, entry) in &to_update_version {
                    connection
                        .prepare_cached(
                            "UPDATE sync_attachments SET version = ?2, sha256 = ?3, state = 'not_downloaded',
                                progress = 0, attempts = 0, failed = NULL
                             WHERE id = ?1 AND state != 'downloaded' AND version IS NOT ?2",
                        )?
                        .execute(params![id, entry.version, entry.sha256])?;
                }
                let mut changed_merges = BTreeSet::new();
                let mut undone = Vec::new();
                for merge in merges_to_apply {
                    if !attachment_exists(connection, &merge.source.id)?
                        || !attachment_exists(connection, &merge.target_id)?
                    {
                        continue;
                    }
                    if merge.store(connection)? {
                        changed_merges.insert(merge.source.id.clone());
                        if merge.undone_at.is_some() {
                            undone.push(merge);
                        }
                    }
                }
                for source in changed_merges {
                    if merge::active(connection, &source)?.is_some() {
                        merge::clear_tags(connection, &source)?;
                    } else if let Some(last) = undone
                        .iter()
                        .filter(|merge| merge.source.id == source)
                        .max_by_key(|merge| (&merge.created_at, &merge.revision_id))
                    {
                        merge::restore_tags(connection, last)?;
                    }
                }
                for (id, history) in &histories_to_apply {
                    history.apply(connection, id)?;
                }
                Ok(())
            })?;
        }
        let to_clear: Vec<&DirtyRecord> = marks
            .iter()
            .filter(|mark| {
                // An Attachment the manifest does not list gets its entry, with the
                // name it has then, when its bytes upload.
                match (renamed.get(&mark.id), manifest.attachments.get(&mark.id)) {
                    (Some(name), Some(listed)) => listed.name == *name,
                    _ => true,
                }
            })
            .collect();
        let remaining_dirty = to_clear.len() != marks.len();
        if !to_clear.is_empty() {
            write_scope::run(&self.connection, |connection| {
                let mut delete = connection.prepare_cached(
                    "DELETE FROM sync_dirty WHERE kind = ?1 AND id = ?2 AND mark = ?3",
                )?;
                for mark in to_clear {
                    delete.execute(params![mark.kind.as_str(), mark.id, mark.mark])?;
                }
                Ok(())
            })?;
        }
        let manifest = Arc::new(manifest);
        let clean = !had_pending
            && !has_unreadable
            && !histories_wrote_db
            && !needs_manifest_write
            && loaded_version_matches
            && !applied_incoming
            && !remaining_dirty
            && !has_unreadable_revision_notice(&self.connection)?;
        if clean {
            let next_expiry = next_revision_expiry_at(&self.connection)?;
            record_clean_attachment_sync(
                &self.connection,
                folder,
                manifest_version,
                next_expiry,
                Arc::clone(&manifest),
            )?;
        }
        Ok(manifest)
    }

    /// Fetch every Attachment not downloaded yet. One whose bytes are missing
    /// from the storage, fail the integrity check or cannot be saved here is
    /// left for later and does not stop the others or fail the run; one that
    /// another connection is fetching is left to it.
    pub(super) fn download_attachments(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        manifest: &Manifest,
    ) -> Result<(), Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id FROM sync_attachments WHERE state = 'not_downloaded' AND version IS NOT NULL AND failed IS NOT version ORDER BY id",
        )?;
        let waiting: Vec<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        drop(statement);
        if waiting.is_empty() {
            return self.download_attachment_histories(remote, folder, manifest);
        }
        let mut failed = None;
        let root = self.attachment_directory()?;
        for chunk in waiting.chunks(DOWNLOAD_BATCH) {
            self.download_attachment_batch(remote, folder, &root, chunk, &mut failed)?;
        }
        self.download_attachment_histories(remote, folder, manifest)?;
        failed.map_or(Ok(()), Err)
    }

    fn download_attachment_batch(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        root: &std::path::Path,
        ids: &[String],
        failed: &mut Option<Error>,
    ) -> Result<(), Error> {
        struct Job {
            attachment: attachments::Attachment,
            locator: String,
            sha256: String,
            version: String,
            size: u64,
            target: std::path::PathBuf,
            payload_id: String,
            existing: std::path::PathBuf,
        }
        struct Done {
            job: Job,
            staged: Option<tempfile::TempDir>,
            outcome: Option<Result<bool, Error>>,
        }
        let ids_json = serde_json::to_string(ids)?;
        let mut jobs = Vec::with_capacity(ids.len());
        {
            let mut stmt = self.connection.prepare_cached(
                "SELECT a.id, a.display_name, a.original_filename, a.size_bytes, a.locator, a.kind,
                        a.quarantined, a.added_at, a.purge_state, 0, s.sha256, s.version
                 FROM json_each(?1) j
                 JOIN sync_attachments s ON s.id = j.value
                 JOIN attachments a ON a.id = s.id
                 WHERE s.state = 'not_downloaded'
                   AND s.version IS NOT NULL
                   AND a.purge_state = 'retained'
                 ORDER BY j.key",
            )?;
            let mut rows = stmt.query([&ids_json])?;
            while let Some(row) = rows.next()? {
                let attachment = attachments::attachment_row(row)?;
                let sha256: String = row.get(10)?;
                let version: String = row.get(11)?;
                let Some(directory) = crate::attachment_revisions::managed_directory(&attachment)
                else {
                    continue;
                };
                let id = attachment.id.as_str();
                let payload_id = directory
                    .strip_prefix(&format!("revision-{id}-"))
                    .unwrap_or(id)
                    .to_owned();
                let target = root.join(directory);
                let existing = target.join("bytes").join(&attachment.original_filename);
                let size = attachment.size_bytes.unwrap_or_default();
                let locator = attachment.locator.clone();
                jobs.push(Job {
                    attachment,
                    locator,
                    sha256,
                    version,
                    size,
                    target,
                    payload_id,
                    existing,
                });
            }
        }
        if jobs.is_empty() {
            return Ok(());
        }
        if let Err(error) = fs::create_dir_all(root) {
            let reason = error.to_string();
            for job in &jobs {
                notify(
                    &self.connection,
                    &format!("attachment-save:{}", job.attachment.id),
                    &SyncNoticeKind::UnreadableFile {
                        path: format!("attachments/{}", job.attachment.original_filename),
                        reason: reason.clone(),
                    },
                )?;
            }
            return Ok(());
        }
        let claimed: Vec<Job> = write_scope::run(&self.connection, |connection| {
            let mut claimed = Vec::with_capacity(jobs.len());
            let mut update = connection.prepare_cached(
                "UPDATE sync_attachments SET state = 'downloading', progress = 0 WHERE id = ?1",
            )?;
            for job in jobs {
                let receipt = DownloadReceipt {
                    id: &job.attachment.id,
                    locator: &job.locator,
                    sha256: &job.sha256,
                    version: &job.version,
                };
                if receipt.matches(connection, "not_downloaded")? {
                    update.execute([&job.attachment.id])?;
                    claimed.push(job);
                }
            }
            if !claimed.is_empty() {
                touch(connection)?;
            }
            Ok(claimed)
        })?;
        if claimed.is_empty() {
            return Ok(());
        }
        let workers = DOWNLOAD_WORKERS.min(claimed.len());
        let job_meta: Vec<(String, String)> = claimed
            .iter()
            .map(|job| (job.attachment.id.clone(), job.version.clone()))
            .collect();
        let waiting = std::sync::Mutex::new(claimed.into_iter().enumerate());
        let stop = std::sync::atomic::AtomicBool::new(false);
        let done = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            let (progress_tx, progress_rx) = std::sync::mpsc::channel::<(usize, u64)>();
            for _ in 0..workers {
                let progress_tx = progress_tx.clone();
                let waiting = &waiting;
                let stop = &stop;
                let done = &done;
                scope.spawn(move || {
                    while !stop.load(std::sync::atomic::Ordering::Acquire) {
                        let next = waiting
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .next();
                        let Some((job_idx, job)) = next else {
                            break;
                        };
                        let (staged, outcome) = (|| -> (Option<tempfile::TempDir>, Result<bool, Error>) {
                            if job.existing.is_file() {
                                return match File::open(&job.existing)
                                    .map_err(Error::from)
                                    .and_then(|mut file| Ok(digest(&mut file)?))
                                {
                                    Ok(found) if found == (job.sha256.clone(), job.size) => {
                                        (None, Ok(true))
                                    }
                                    Ok(_) => (
                                        None,
                                        Err(Error::Attachment(format!(
                                            "'{}' has other content on this device than was uploaded; its files were left as they are",
                                            job.attachment.display_name
                                        ))),
                                    ),
                                    Err(error) => (None, Err(error)),
                                };
                            }
                            let staged = match tempfile::Builder::new()
                                .prefix(".upload-")
                                .tempdir_in(root)
                            {
                                Ok(dir) => dir,
                                Err(error) => return (None, Err(error.into())),
                            };
                            if let Err(error) = fs::create_dir(staged.path().join("bytes")) {
                                return (None, Err(error.into()));
                            }
                            let file = match File::create(
                                staged
                                    .path()
                                    .join("bytes")
                                    .join(&job.attachment.original_filename),
                            ) {
                                Ok(file) => file,
                                Err(error) => return (None, Err(error.into())),
                            };
                            let mut output = StagedReceiving {
                                file,
                                hash: Sha256::new(),
                                received: 0,
                                saved: 0,
                                last_reported: Instant::now(),
                                job_idx,
                                progress: &progress_tx,
                                fault: None,
                            };
                            let key = RemoteKey::new(RemoteKind::Attachment, &job.payload_id);
                            if let Err(error) =
                                remote.download(folder, &key, &job.version, &mut output)
                            {
                                let err = match output.fault.take() {
                                    Some(fault) => Error::Directory(fault),
                                    None => error.into(),
                                };
                                return (None, Err(err));
                            }
                            let StagedReceiving {
                                file,
                                hash,
                                received,
                                ..
                            } = output;
                            if let Err(error) = sync_file(&file) {
                                return (None, Err(error.into()));
                            }
                            drop(file);
                            if received < job.size {
                                return (
                                    None,
                                    Err(RemoteError::Other(
                                        "the download stopped before all of it arrived".into(),
                                    )
                                    .into()),
                                );
                            }
                            if (hex(hash), received) != (job.sha256.clone(), job.size) {
                                return (None, Ok(false));
                            }
                            (Some(staged), Ok(true))
                        })();
                        if matches!(
                            &outcome,
                            Err(error)
                                if !matches!(
                                    error,
                                    Error::Attachment(_)
                                        | Error::Directory(_)
                                        | Error::Remote(RemoteError::NotFound | RemoteError::Other(_))
                                )
                        ) {
                            stop.store(true, std::sync::atomic::Ordering::Release);
                        }
                        done.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push(Done {
                                job,
                                staged,
                                outcome: Some(outcome),
                            });
                    }
                });
            }
            drop(progress_tx);
            let mut latest: HashMap<usize, u64> = HashMap::new();
            while let Ok((job_idx, received)) = progress_rx.recv() {
                latest.insert(job_idx, received);
                while let Ok((job_idx, received)) = progress_rx.try_recv() {
                    latest.insert(job_idx, received);
                }
                let _ = write_scope::run(&self.connection, |connection| {
                    let mut stmt = connection.prepare_cached(
                        "UPDATE sync_attachments SET progress = ?2 WHERE id = ?1 AND state = 'downloading' AND version = ?3",
                    )?;
                    for (job_idx, received) in latest.drain() {
                        if let Some((id, version)) = job_meta.get(job_idx) {
                            stmt.execute(params![id, received, version])?;
                        }
                    }
                    Ok(())
                });
            }
        });
        let mut results = done.into_inner().unwrap_or_default();
        for (_, skipped) in waiting
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            results.push(Done {
                job: skipped,
                staged: None,
                outcome: None,
            });
        }
        // Install all staged files under a single upload lock and single directory fsync.
        if results.iter().any(|entry| entry.staged.is_some()) {
            let _uploads = attachments::lock_uploads(root)?;
            let mut renamed_any = false;
            let loop_result: Result<(), Error> = (|| {
                for entry in &mut results {
                    let Some(staged) = entry.staged.take() else {
                        continue;
                    };
                    let receipt = DownloadReceipt {
                        id: &entry.job.attachment.id,
                        locator: &entry.job.locator,
                        sha256: &entry.job.sha256,
                        version: &entry.job.version,
                    };
                    if !receipt.matches(&self.connection, "downloading")? {
                        entry.outcome = None;
                        continue;
                    }
                    if let Err(error) = fs::rename(staged.path(), &entry.job.target) {
                        let same = entry.job.existing.is_file()
                            && File::open(&entry.job.existing)
                                .map_err(Error::from)
                                .and_then(|mut file| Ok(digest(&mut file)?))
                                .is_ok_and(|found| {
                                    found == (entry.job.sha256.clone(), entry.job.size)
                                });
                        if !same {
                            entry.outcome = Some(Err(error.into()));
                            continue;
                        }
                    } else {
                        renamed_any = true;
                    }
                }
                Ok(())
            })();
            if renamed_any {
                attachments::sync_directory(root)?;
            }
            loop_result?;
        }
        let mut fatal = None;
        write_scope::run(&self.connection, |connection| {
            let mut touched = false;
            for entry in results {
                let receipt = DownloadReceipt {
                    id: &entry.job.attachment.id,
                    locator: &entry.job.locator,
                    sha256: &entry.job.sha256,
                    version: &entry.job.version,
                };
                if !receipt.matches(connection, "downloading")? {
                    continue;
                }
                let id = entry.job.attachment.id.as_str();
                let filename = entry.job.attachment.original_filename.as_str();
                let display_name = entry.job.attachment.display_name.as_str();
                let version = entry.job.version.as_str();
                let Some(outcome) = entry.outcome else {
                    connection
                        .prepare_cached(
                            "UPDATE sync_attachments SET state = 'not_downloaded', progress = 0 WHERE id = ?1",
                        )?
                        .execute([id])?;
                    touched = true;
                    continue;
                };
                let state = if matches!(outcome, Ok(true)) {
                    "downloaded"
                } else {
                    "not_downloaded"
                };
                connection
                    .prepare_cached(
                        "UPDATE sync_attachments SET state = ?2, progress = 0 WHERE id = ?1",
                    )?
                    .execute([id, state])?;
                touched = true;
                match outcome {
                    Ok(true) => {
                        connection
                            .prepare_cached(
                                "UPDATE sync_attachments SET attempts = 0, failed = NULL WHERE id = ?1",
                            )?
                            .execute([id])?;
                        connection
                            .prepare_cached(
                                "DELETE FROM sync_notices
                                 WHERE cause = 'attachment-save:' || ?1
                                    OR (cause >= 'attachment:' || ?1 || ':' AND cause < 'attachment:' || ?1 || ';')
                                    OR (cause >= 'attachment-fetch:' || ?1 || ':' AND cause < 'attachment-fetch:' || ?1 || ';')",
                            )?
                            .execute([id])?;
                    }
                    Ok(false) => {
                        connection
                            .prepare_cached(
                                "UPDATE sync_attachments SET failed = ?2 WHERE id = ?1",
                            )?
                            .execute([id, version])?;
                        notify(
                            connection,
                            &format!("attachment:{id}:{version}"),
                            &SyncNoticeKind::UnreadableFile {
                                path: format!("attachments/{filename}"),
                                reason: "the downloaded bytes are not the ones that were uploaded"
                                    .into(),
                            },
                        )?;
                    }
                    Err(Error::Remote(RemoteError::Other(reason))) => {
                        let attempts: u32 = connection
                            .prepare_cached(
                                "UPDATE sync_attachments SET attempts = attempts + 1 WHERE id = ?1 RETURNING attempts",
                            )?
                            .query_row([id], |row| row.get(0))?;
                        let message = format!("'{display_name}' could not be downloaded: {reason}");
                        if attempts < DOWNLOAD_ATTEMPTS {
                            failed.get_or_insert_with(|| RemoteError::Other(message).into());
                        } else {
                            connection
                                .prepare_cached(
                                    "UPDATE sync_attachments SET failed = ?2 WHERE id = ?1",
                                )?
                                .execute([id, version])?;
                            notify(
                                connection,
                                &format!("attachment-fetch:{id}:{version}"),
                                &SyncNoticeKind::UnreadableFile {
                                    path: format!("attachments/{filename}"),
                                    reason,
                                },
                            )?;
                        }
                    }
                    Err(error @ Error::Directory(_)) => {
                        connection
                            .prepare_cached(
                                "UPDATE sync_attachments SET attempts = attempts + 1, failed = CASE WHEN attempts + 1 >= ?3 THEN ?2 ELSE failed END WHERE id = ?1",
                            )?
                            .execute(params![id, version, DOWNLOAD_ATTEMPTS])?;
                        notify(
                            connection,
                            &format!("attachment-save:{id}"),
                            &SyncNoticeKind::UnreadableFile {
                                path: format!("attachments/{filename}"),
                                reason: error.to_string(),
                            },
                        )?;
                    }
                    Err(error @ Error::Attachment(_)) => {
                        notify(
                            connection,
                            &format!("attachment-save:{id}"),
                            &SyncNoticeKind::UnreadableFile {
                                path: format!("attachments/{filename}"),
                                reason: error.to_string(),
                            },
                        )?;
                    }
                    Err(Error::Remote(RemoteError::NotFound)) => {}
                    Err(error) => {
                        fatal.get_or_insert(error);
                    }
                }
            }
            if touched {
                touch(connection)?;
            }
            Ok(())
        })?;
        fatal.map_or(Ok(()), Err)
    }

    /// Give up the downloads that were under way when the app last stopped,
    /// so they start again. For the host to call once at launch, before its
    /// first run: while the app runs, a download under way belongs to the
    /// connection fetching it.
    pub fn reset_interrupted_downloads(&mut self) -> Result<(), Error> {
        let reset = self.connection.execute(
            "UPDATE sync_attachments SET state = 'not_downloaded', progress = 0 WHERE state = 'downloading'",
            [],
        )?;
        if reset > 0 {
            touch(&self.connection)?;
        }
        Ok(())
    }

    /// Fetch one Attachment's bytes now, for opening it. Does nothing when
    /// they are already here, and waits when another connection (a scheduled
    /// run, another open) is fetching them.
    pub fn download_attachment(
        &mut self,
        remote: &dyn RemoteStorage,
        id: &str,
    ) -> Result<(), Error> {
        let folder: Option<String> =
            self.connection
                .query_row("SELECT folder FROM sync_state", [], |row| row.get(0))?;
        let folder = folder.ok_or_else(|| {
            Error::Sync("this Workspace is not connected to a sync folder".into())
        })?;
        self.fetch_attachment(remote, &folder, id, true)
    }

    /// Whether each Attachment's bytes are on this device. Ids that are not
    /// Attachments of this Workspace are left out.
    pub fn attachment_availability(
        &self,
        ids: &[String],
    ) -> Result<Vec<AttachmentAvailability>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids_json = serde_json::to_string(ids)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT a.id, s.state, s.progress, a.size_bytes, s.failed IS NOT NULL
             FROM json_each(?1) j
             JOIN attachments a ON a.id = j.value
             LEFT JOIN sync_attachments s ON s.id = a.id
             ORDER BY j.key",
        )?;
        let rows = statement
            .query_map([&ids_json], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<u64>>(2)?,
                    row.get::<_, Option<u64>>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let failed_ids: Vec<&str> = rows
            .iter()
            .filter(|(_, state, _, _, gave_up)| {
                *gave_up && state.as_deref() == Some("not_downloaded")
            })
            .map(|(id, ..)| id.as_str())
            .collect();
        let mut failures: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        if !failed_ids.is_empty() {
            let mut notice_stmt = self.connection.prepare_cached(
                "SELECT json_extract(notice, '$.reason') FROM sync_notices
                 WHERE cause = 'attachment-save:' || ?1
                    OR (cause >= 'attachment:' || ?1 || ':' AND cause < 'attachment:' || ?1 || ';')
                    OR (cause >= 'attachment-fetch:' || ?1 || ':' AND cause < 'attachment-fetch:' || ?1 || ';')
                 ORDER BY rowid DESC LIMIT 1",
            )?;
            for id in failed_ids {
                let reason: Option<String> = notice_stmt
                    .query_row([id], |row| row.get(0))
                    .optional()?
                    .flatten();
                failures.insert(id.to_owned(), reason.unwrap_or_default());
            }
        }
        Ok(rows
            .into_iter()
            .map(|(id, state, progress, size, gave_up)| {
                let state = match state.as_deref() {
                    Some("downloading") => AttachmentAvailabilityState::Downloading,
                    Some("not_downloaded") => AttachmentAvailabilityState::NotDownloaded,
                    _ => AttachmentAvailabilityState::Downloaded,
                };
                let progress = match (state, progress, size) {
                    (AttachmentAvailabilityState::Downloading, Some(received), Some(size)) => {
                        Some((received.saturating_mul(100) / size.max(1)).min(100) as u8)
                    }
                    _ => None,
                };
                let failure = (gave_up && state == AttachmentAvailabilityState::NotDownloaded)
                    .then(|| failures.get(&id).cloned().unwrap_or_default());
                AttachmentAvailability {
                    id,
                    state,
                    progress,
                    failure,
                }
            })
            .collect())
    }

    /// Wait while another connection fetches an Attachment's bytes.
    fn await_download(&self, id: &str, name: &str) -> Result<(), Error> {
        let mut moved: (Option<u64>, Instant) = (None, Instant::now());
        loop {
            let progress: Option<u64> = self
                .connection
                .query_row(
                    "SELECT progress FROM sync_attachments WHERE id = ?1 AND state = 'downloading'",
                    [id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(progress) = progress else {
                return Ok(());
            };
            if moved.0 != Some(progress) {
                moved = (Some(progress), Instant::now());
            } else if moved.1.elapsed() > STALLED {
                return Err(Error::Attachment(format!(
                    "'{name}' is being downloaded and has not moved for a minute; try again"
                )));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Fetch one Attachment's bytes unless they are here. A row in state
    /// `downloading` belongs to the connection that set it: with `wait` this
    /// call waits for that download and uses its result, without it the
    /// Attachment is left to its owner.
    ///
    /// A fault of this device (no room, no permission, something in the way)
    /// needs the person, so it is told once per Attachment wherever in the
    /// fetch it happens. A failure of the storage for this one file fails the
    /// caller's run the first few times and then becomes a notice too; being
    /// offline or signed out is the caller's to report.
    fn fetch_attachment(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        id: &str,
        wait: bool,
    ) -> Result<(), Error> {
        loop {
            let attachment = attachments::read_attachment(&self.connection, id)?;
            let fetched = self.fetch_bytes(remote, folder, &attachment, wait);
            if matches!(fetched, Ok(false)) && wait {
                continue;
            }
            if let Err(error @ Error::Directory(_)) = &fetched {
                notify(
                    &self.connection,
                    &format!("attachment-save:{id}"),
                    &SyncNoticeKind::UnreadableFile {
                        path: format!("attachments/{}", attachment.original_filename),
                        reason: error.to_string(),
                    },
                )?;
            }
            return fetched.map(|_| ());
        }
    }

    // A superseded download returns false so an explicit open can fetch the new current bytes.
    fn fetch_bytes(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        attachment: &attachments::Attachment,
        wait: bool,
    ) -> Result<bool, Error> {
        if attachment.purge_state != AttachmentPurgeState::Retained {
            return Err(Error::Attachment(
                crate::attachment_cleanup::purge_unavailable(attachment),
            ));
        }
        let id = attachment.id.as_str();
        let filename = attachment.original_filename.as_str();
        let size = attachment.size_bytes.unwrap_or_default();

        type Row = (String, String, Option<String>, String);
        let row: Option<Row> = self
            .connection
            .query_row(
                "SELECT a.locator, s.sha256, s.version, s.state FROM sync_attachments s
                 JOIN attachments a ON a.id = s.id WHERE s.id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((locator, sha256, version, state)) = row else {
            return Ok(true);
        };
        if locator != attachment.locator {
            return Ok(false);
        }
        if state == "downloaded" {
            return Ok(true);
        }
        if state == "downloading" {
            if wait {
                self.await_download(id, &attachment.display_name)?;
            }
            return Ok(!wait);
        }
        let version = version.ok_or(RemoteError::NotFound)?;
        let receipt = DownloadReceipt {
            id,
            locator: &locator,
            sha256: &sha256,
            version: &version,
        };
        let root = self.attachment_directory()?;
        fs::create_dir_all(&root)?;
        let directory = crate::attachment_revisions::managed_directory(attachment)
            .ok_or_else(|| Error::Attachment("Invalid managed snapshot locator.".into()))?;
        let target = root.join(directory);
        let payload_id = directory
            .strip_prefix(&format!("revision-{id}-"))
            .unwrap_or(id);
        let existing = target.join("bytes").join(filename);
        let claimed = write_scope::run(&self.connection, |connection| {
            if !receipt.matches(connection, "not_downloaded")? {
                return Ok(false);
            }
            connection.execute(
                "UPDATE sync_attachments SET state = 'downloading', progress = 0 WHERE id = ?1",
                [id],
            )?;
            touch(connection)?;
            Ok(true)
        })?;
        if !claimed {
            return Ok(false);
        }

        let received = (|| -> Result<bool, Error> {
            if existing.is_file() {
                // Left by a download that finished just before the app stopped.
                if digest(&mut File::open(&existing)?)? == (sha256.clone(), size) {
                    return Ok(true);
                }
                return Err(Error::Attachment(format!(
                    "'{}' has other content on this device than was uploaded; its files were left as they are",
                    attachment.display_name
                )));
            }
            // The prefix that backups and upload recovery already skip.
            let staged = tempfile::Builder::new()
                .prefix(".upload-")
                .tempdir_in(&root)?;
            fs::create_dir(staged.path().join("bytes"))?;
            let mut output = Receiving {
                file: File::create(staged.path().join("bytes").join(filename))?,
                hash: Sha256::new(),
                received: 0,
                saved: 0,
                last_reported: Instant::now(),
                connection: &self.connection,
                receipt: &receipt,
                fault: None,
            };
            let key = RemoteKey::new(RemoteKind::Attachment, payload_id);
            if let Err(error) = remote.download(folder, &key, &version, &mut output) {
                return Err(match output.fault.take() {
                    Some(fault) => Error::Directory(fault),
                    None => error.into(),
                });
            }
            let Receiving {
                file,
                hash,
                received,
                ..
            } = output;
            file.sync_all()?;
            // Windows does not move a directory with an open file in it.
            drop(file);
            if received < size {
                // Cut short on the way, which need not say anything about the file.
                return Err(RemoteError::Other(
                    "the download stopped before all of it arrived".into(),
                )
                .into());
            }
            if (hex(hash), received) != (sha256.clone(), size) {
                return Ok(false);
            }
            let _uploads = attachments::lock_uploads(&root)?;
            if !receipt.matches(&self.connection, "downloading")? {
                return Ok(false);
            }
            if let Err(error) = fs::rename(staged.path(), &target) {
                // Something is there already. If it is these very bytes, they are here.
                let same = existing.is_file()
                    && digest(&mut File::open(&existing)?)? == (sha256.clone(), size);
                if !same {
                    return Err(error.into());
                }
            }
            attachments::sync_directory(&root)?;
            Ok(true)
        })();
        let finished = write_scope::run(&self.connection, |connection| {
            // Manifest sync may advance the current payload while the network call is open.
            // Obsolete work must leave the replacement's progress, notices and retry state alone.
            if !receipt.matches(connection, "downloading")? {
                return Ok(None);
            }
            let state = if matches!(received, Ok(true)) {
                "downloaded"
            } else {
                "not_downloaded"
            };
            connection.execute(
                "UPDATE sync_attachments SET state = ?2, progress = 0 WHERE id = ?1",
                [id, state],
            )?;
            touch(connection)?;
            let outcome = match received {
                Ok(true) => {
                    connection.execute(
                        "UPDATE sync_attachments SET attempts = 0, failed = NULL WHERE id = ?1",
                        [id],
                    )?;
                    // What was told about this Attachment's download is no longer true.
                    connection.execute(
                    "DELETE FROM sync_notices WHERE cause = 'attachment-save:' || ?1 OR cause LIKE 'attachment:' || ?1 || ':%' OR cause LIKE 'attachment-fetch:' || ?1 || ':%'",
                    [id],
                )?;
                    Ok(())
                }
                Ok(false) => {
                    connection.execute(
                        "UPDATE sync_attachments SET failed = ?2 WHERE id = ?1",
                        [id, version.as_str()],
                    )?;
                    let reason = "the downloaded bytes are not the ones that were uploaded";
                    notify(
                        connection,
                        &format!("attachment:{id}:{version}"),
                        &SyncNoticeKind::UnreadableFile {
                            path: format!("attachments/{filename}"),
                            reason: reason.into(),
                        },
                    )?;
                    Err(Error::Attachment(format!(
                        "'{}' could not be downloaded: {reason}",
                        attachment.display_name
                    )))
                }
                // A failure of the storage for this one file. It may pass, so the
                // first few fail the run, which tries again and leaves nothing to
                // read once it worked. One that keeps coming back is this file's
                // trouble: it is told once and left to an explicit download, so
                // that it does not fail every run from then on.
                Err(Error::Remote(RemoteError::Other(reason))) => {
                    let attempts: u32 = connection.query_row(
                    "UPDATE sync_attachments SET attempts = attempts + 1 WHERE id = ?1 RETURNING attempts",
                    [id],
                    |row| row.get(0),
                )?;
                    let message = format!(
                        "'{}' could not be downloaded: {reason}",
                        attachment.display_name
                    );
                    if attempts < DOWNLOAD_ATTEMPTS {
                        return Ok(Some(Err(RemoteError::Other(message).into())));
                    }
                    connection.execute(
                        "UPDATE sync_attachments SET failed = ?2 WHERE id = ?1",
                        [id, version.as_str()],
                    )?;
                    notify(
                        connection,
                        &format!("attachment-fetch:{id}:{version}"),
                        &SyncNoticeKind::UnreadableFile {
                            path: format!("attachments/{filename}"),
                            reason,
                        },
                    )?;
                    Err(Error::Attachment(message))
                }
                // A fault of this device after bytes arrived (a full disk, something
                // in the way). The caller tells the person; after a few runs it is
                // left to an explicit download like a failing storage, so the same
                // bytes are not fetched again by every run.
                Err(error @ Error::Directory(_)) => {
                    connection.execute(
                    "UPDATE sync_attachments SET attempts = attempts + 1, failed = CASE WHEN attempts + 1 >= ?3 THEN ?2 ELSE failed END WHERE id = ?1",
                    params![id, version, DOWNLOAD_ATTEMPTS],
                )?;
                    Err(error)
                }
                Err(error @ Error::Attachment(_)) => {
                    notify(
                        connection,
                        &format!("attachment-save:{id}"),
                        &SyncNoticeKind::UnreadableFile {
                            path: format!("attachments/{filename}"),
                            reason: error.to_string(),
                        },
                    )?;
                    Err(error)
                }
                Err(error) => Err(error),
            };
            Ok(Some(outcome))
        })?;
        finished.transpose().map(|finished| finished.is_some())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

    use super::*;
    use crate::{attachment_previews::OPENED, sync::remote::FakeRemote};

    /// Versions are applied inside the write transaction, and opening a file there for
    /// each one made every other save wait for as long as all of them took.
    #[test]
    fn an_idle_run_opens_only_the_earlier_versions_it_would_fetch() {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
        let remote = FakeRemote::new();
        workspace
            .sync_connect("fixture-drive", "fixture@example.invalid")
            .unwrap();
        workspace.sync_upload_workspace(&remote, "Fixture").unwrap();
        let replacement = directory.path().join("updated.txt");
        fs::write(&replacement, b"updated").unwrap();
        for index in 0..5 {
            let file = workspace
                .import_attachment_bytes(&index.to_string(), "notes.txt", b"original", |_, _| true)
                .unwrap();
            workspace
                .update_attachment_content(&file.id, &replacement, None)
                .unwrap();
        }
        assert_eq!(workspace.sync_now(&remote).unwrap().recovery, None);

        OPENED.with(|opened| opened.set(0));
        assert_eq!(workspace.sync_now(&remote).unwrap().recovery, None);
        assert_eq!(OPENED.with(std::cell::Cell::get), 5);
    }

    #[test]
    fn initial_upload_keeps_the_original_snapshot_if_the_file_is_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let mut syncing = Workspace::open(&path).unwrap();
        let original = syncing
            .import_attachment_bytes("request-1", "notes.txt", b"original", |_, _| true)
            .unwrap();
        let selected = awaiting_upload(&syncing.connection).unwrap();
        let mut editor = Workspace::open(&path).unwrap();
        let replacement = directory.path().join("updated.txt");
        fs::write(&replacement, b"updated").unwrap();
        editor
            .update_attachment_content(&original.id, &replacement, Some("editor"))
            .unwrap();

        assert!(awaiting_upload(&syncing.connection).unwrap().is_empty());
        let [selected] = selected.as_slice() else {
            panic!("one original snapshot should await upload");
        };
        assert_eq!(selected.id, original.id);
        let original_path =
            attachments::validate_attachment_bytes(&syncing.connection, selected).unwrap();
        assert_eq!(fs::read(original_path).unwrap(), b"original");
        assert_eq!(
            fs::read(syncing.attachment_open_path(&original.id).unwrap()).unwrap(),
            b"updated",
        );
    }

    #[test]
    fn a_write_that_fails_on_this_device_is_kept_apart_from_a_failure_of_the_storage() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("bytes");
        fs::write(&path, "").unwrap();
        let connection = Connection::open_in_memory().unwrap();
        let mut receiving = Receiving {
            // Opened for reading only, so no byte can be written to it.
            file: File::open(&path).unwrap(),
            hash: Sha256::new(),
            received: 0,
            saved: 0,
            last_reported: Instant::now(),
            connection: &connection,
            receipt: &DownloadReceipt {
                id: "attachment",
                locator: "attachment/bytes/file",
                sha256: "sha256",
                version: "version",
            },
            fault: None,
        };

        assert!(receiving.write_all(b"downloaded bytes").is_err());

        assert!(receiving.fault.is_some());
        assert_eq!(receiving.received, 0);
    }
}
