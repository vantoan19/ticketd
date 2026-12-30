//! Durable background upload queue for Quick Capture images when Settings › Storage / Files
//! points at Google Drive.
//!
//! Quick Capture always saves captured images immediately as local Workspace
//! Attachments so creating a Ticket or Document never blocks or fails when offline
//! or when Google Drive is unreachable. When the Workspace upload destination is
//! Google Drive, each captured local attachment is recorded in
//! `app_config_dir()/quick-capture-uploads.json` and retried in the background
//! until Google Drive is reachable, then promoted cleanly on the target record.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use ticketd_core::drive::{DriveUploadDestination, GoogleDrive, PlatformCredentialStore};
use ticketd_core::{DocumentPatch, FailureKind, TicketPatch, Workspace, WriteRequest};

const QUEUE_FILE: &str = "quick-capture-uploads.json";
const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(15);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum UploadTarget {
    Ticket { reference: String },
    Document { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDriveUpload {
    pub id: String,
    pub request_id: String,
    pub local_attachment_id: String,
    pub workspace_id: String,
    pub filename: String,
    pub target: UploadTarget,
    pub destination: DriveUploadDestination,
    /// Set once the Drive upload succeeded so retries only replay record promotion
    /// without re-uploading bytes to Google Drive.
    #[serde(default)]
    pub uploaded_attachment_id: Option<String>,
    #[serde(default)]
    pub attempts: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadQueueOutcome {
    Loaded(Vec<PendingDriveUpload>),
    Missing,
    Corrupt,
    ReadError(String),
}

struct QueueInner {
    items: Vec<PendingDriveUpload>,
    /// True when the queue file on disk could not be read due to a non-NotFound I/O error.
    /// While true, we attempt to reload and merge before overwriting disk so existing
    /// queued entries are never clobbered by an incomplete snapshot.
    unreadable_on_disk: bool,
}

#[derive(Clone)]
pub struct QuickCaptureUploadQueue {
    path: Result<PathBuf, String>,
    inner: Arc<Mutex<QueueInner>>,
    wake: Arc<Notify>,
}

pub fn load_queue_status(path: &Path) -> LoadQueueOutcome {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return LoadQueueOutcome::Missing;
        }
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "could not read quick capture upload queue"
            );
            return LoadQueueOutcome::ReadError(error.to_string());
        }
    };
    match serde_json::from_slice::<Vec<PendingDriveUpload>>(&bytes) {
        Ok(items) => LoadQueueOutcome::Loaded(items),
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "quick capture upload queue is corrupt; resetting queue"
            );
            LoadQueueOutcome::Corrupt
        }
    }
}

pub fn save_queue(path: &Path, items: &[PendingDriveUpload]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Couldn't create queue folder: {error}"))?;
    }
    let payload = serde_json::to_vec_pretty(items)
        .map_err(|error| format!("Couldn't encode upload queue: {error}"))?;
    let tmp = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    fs::write(&tmp, payload).map_err(|error| format!("Couldn't write upload queue: {error}"))?;
    if let Err(error) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Couldn't persist upload queue: {error}"));
    }
    Ok(())
}

/// Replaces one canonical `ticketd://attachment/<workspace>/<old>` URI with the
/// newly uploaded Drive attachment URI inside a Markdown body if still present.
pub fn replace_attachment_uri(
    body: &str,
    workspace_id: &str,
    previous_id: &str,
    replacement_id: &str,
) -> Option<String> {
    let old_uri = format!("ticketd://attachment/{workspace_id}/{previous_id}");
    if !body.contains(&old_uri) {
        return None;
    }
    let new_uri = format!("ticketd://attachment/{workspace_id}/{replacement_id}");
    Some(body.replace(&old_uri, &new_uri))
}

#[derive(Debug, PartialEq, Eq)]
pub enum PromotionOutcome {
    Done,
    RetryLater,
}

/// Promotes a record's reference from the local snapshot attachment ID to the
/// uploaded Google Drive attachment ID.
///
/// - Deleted/missing records or deliberately removed references are terminal (`Done`).
/// - Concurrent body edits (`Conflict`) or transient storage failures return `RetryLater`
///   so the caller keeps the queue item (with `uploaded_attachment_id` already saved) and
///   replays promotion safely without re-uploading bytes.
/// - For Tickets, the Markdown body is promoted before replacing the Ticket's direct
///   attachment association so both steps stay consistent and replay-safe.
pub fn promote_record_attachment(
    workspace: &mut Workspace,
    item: &PendingDriveUpload,
    replacement_id: &str,
) -> PromotionOutcome {
    match &item.target {
        UploadTarget::Ticket { reference } => {
            let ticket = match workspace.show_ticket(reference) {
                Ok(ticket) => ticket,
                Err(error) if error.kind() == FailureKind::NotFound => {
                    return PromotionOutcome::Done;
                }
                Err(error) => {
                    tracing::warn!(
                        error_kind = error.diagnostic_name(),
                        "could not read ticket to promote quick capture attachment; will retry"
                    );
                    return PromotionOutcome::RetryLater;
                }
            };
            if ticket.trashed {
                return PromotionOutcome::Done;
            }
            if let Some(updated_body) = replace_attachment_uri(
                &ticket.body,
                &item.workspace_id,
                &item.local_attachment_id,
                replacement_id,
            ) && let Err(error) = workspace.change_ticket(
                reference,
                TicketPatch {
                    body: Some(updated_body),
                    expected_body: Some(ticket.body),
                    ..TicketPatch::default()
                },
            ) {
                if error.kind() == FailureKind::NotFound {
                    return PromotionOutcome::Done;
                }
                tracing::warn!(
                    error_kind = error.diagnostic_name(),
                    "could not update ticket body with Drive attachment URI; will retry"
                );
                return PromotionOutcome::RetryLater;
            }
            let replace_req = format!("qc-replace-{}", item.id);
            match workspace.write(
                Some(&replace_req),
                WriteRequest::ReplaceTicketAttachment {
                    reference: reference.clone(),
                    previous_id: item.local_attachment_id.clone(),
                    replacement_id: replacement_id.to_owned(),
                },
            ) {
                Ok(_) => PromotionOutcome::Done,
                Err(error) if error.kind() == FailureKind::NotFound => PromotionOutcome::Done,
                Err(error) => {
                    tracing::warn!(
                        error_kind = error.diagnostic_name(),
                        "could not replace ticket attachment association; will retry"
                    );
                    PromotionOutcome::RetryLater
                }
            }
        }
        UploadTarget::Document { id } => {
            let doc = match workspace.show_document(id) {
                Ok(doc) => doc,
                Err(error) if error.kind() == FailureKind::NotFound => {
                    return PromotionOutcome::Done;
                }
                Err(error) => {
                    tracing::warn!(
                        error_kind = error.diagnostic_name(),
                        "could not read document to promote quick capture attachment; will retry"
                    );
                    return PromotionOutcome::RetryLater;
                }
            };
            if doc.trashed {
                return PromotionOutcome::Done;
            }
            if let Some(updated_body) = replace_attachment_uri(
                &doc.body,
                &item.workspace_id,
                &item.local_attachment_id,
                replacement_id,
            ) && let Err(error) = workspace.change_document(
                id,
                DocumentPatch {
                    title: None,
                    body: Some(updated_body),
                    summary: None,
                    expected_updated_at: Some(doc.updated_at),
                },
            ) {
                if error.kind() == FailureKind::NotFound {
                    return PromotionOutcome::Done;
                }
                tracing::warn!(
                    error_kind = error.diagnostic_name(),
                    "could not update document body with Drive attachment URI; will retry"
                );
                return PromotionOutcome::RetryLater;
            }
            PromotionOutcome::Done
        }
    }
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

enum SnapshotRead {
    Bytes(Vec<u8>),
    TerminalMissing,
    RetryLater,
}

/// Reads verified bytes of a local snapshot via `Workspace::export_attachment`, which
/// supports every stored image type (including `.avif`) without consulting the native-open
/// allowlist. Drops the item only when the attachment is confirmed missing or purged.
fn read_local_snapshot(attachment_id: &str) -> SnapshotRead {
    let temp_path =
        std::env::temp_dir().join(format!("ticketd-qc-upload-{}", uuid::Uuid::new_v4()));
    let _cleanup = TempFileGuard(temp_path.clone());
    {
        let workspace = match crate::open_workspace() {
            Ok(workspace) => workspace,
            Err(error) => {
                tracing::warn!(
                    error_kind = error.diagnostic_name(),
                    "could not open workspace to read queued quick capture attachment; will retry"
                );
                return SnapshotRead::RetryLater;
            }
        };
        let attachment = match workspace.attachment(attachment_id) {
            Ok(attachment) => attachment,
            Err(error) if error.kind() == FailureKind::NotFound => {
                return SnapshotRead::TerminalMissing;
            }
            Err(error) => {
                tracing::warn!(
                    error_kind = error.diagnostic_name(),
                    "could not inspect queued quick capture attachment; will retry"
                );
                return SnapshotRead::RetryLater;
            }
        };
        if attachment.quarantined {
            return SnapshotRead::TerminalMissing;
        }
        if let Err(error) = workspace.export_attachment(attachment_id, &temp_path) {
            if error.kind() == FailureKind::NotFound {
                return SnapshotRead::TerminalMissing;
            }
            tracing::warn!(
                error_kind = error.diagnostic_name(),
                "could not export local snapshot for queued quick capture upload; will retry"
            );
            return SnapshotRead::RetryLater;
        }
    }
    match fs::read(&temp_path) {
        Ok(bytes) => SnapshotRead::Bytes(bytes),
        Err(error) => {
            tracing::warn!(
                %error,
                "could not read exported local snapshot for queued quick capture upload; will retry"
            );
            SnapshotRead::RetryLater
        }
    }
}

enum ItemOutcome {
    Done,
    RetryLater {
        uploaded_attachment_id: Option<String>,
    },
}

fn process_one(item: &PendingDriveUpload) -> ItemOutcome {
    let uploaded_id = if let Some(existing_id) = &item.uploaded_attachment_id {
        existing_id.clone()
    } else {
        let bytes = match read_local_snapshot(&item.local_attachment_id) {
            SnapshotRead::Bytes(bytes) => bytes,
            SnapshotRead::TerminalMissing => {
                tracing::info!(
                    "local attachment no longer exists; dropping queued quick capture upload"
                );
                return ItemOutcome::Done;
            }
            SnapshotRead::RetryLater => {
                return ItemOutcome::RetryLater {
                    uploaded_attachment_id: None,
                };
            }
        };
        let transport = crate::sync_commands::shared_google_transport();
        let provider = GoogleDrive::new(
            &item.destination.connection_id,
            &PlatformCredentialStore,
            transport,
        );
        match crate::open_workspace().and_then(|mut w| {
            w.upload_drive_bytes(
                &item.request_id,
                &item.filename,
                &bytes,
                &item.destination,
                &provider,
                |_, _| true,
            )
        }) {
            Ok(attachment) => attachment.id,
            Err(error) => {
                tracing::warn!(
                    error_kind = error.diagnostic_name(),
                    attempts = item.attempts + 1,
                    "queued quick capture drive upload failed; will retry"
                );
                return ItemOutcome::RetryLater {
                    uploaded_attachment_id: None,
                };
            }
        }
    };

    let mut workspace = match crate::open_workspace() {
        Ok(workspace) => workspace,
        Err(error) => {
            tracing::warn!(
                error_kind = error.diagnostic_name(),
                "uploaded quick capture file to drive but could not open workspace for promotion; will retry promotion"
            );
            return ItemOutcome::RetryLater {
                uploaded_attachment_id: Some(uploaded_id),
            };
        }
    };
    match promote_record_attachment(&mut workspace, item, &uploaded_id) {
        PromotionOutcome::Done => {
            tracing::info!("promoted queued quick capture attachment to google drive");
            ItemOutcome::Done
        }
        PromotionOutcome::RetryLater => ItemOutcome::RetryLater {
            uploaded_attachment_id: Some(uploaded_id),
        },
    }
}

fn merge_unique(dest: &mut Vec<PendingDriveUpload>, incoming: Vec<PendingDriveUpload>) {
    for item in incoming {
        if !dest
            .iter()
            .any(|existing| existing.local_attachment_id == item.local_attachment_id)
        {
            dest.push(item);
        }
    }
}

impl QuickCaptureUploadQueue {
    /// Persists the queue while holding `guard`, guaranteeing strict mutation-to-disk
    /// serialization and preserving any previously unreadable on-disk items once readable.
    fn persist_locked(&self, inner: &mut QueueInner) -> Result<(), String> {
        let path = match &self.path {
            Ok(path) => path,
            Err(error) => return Err(error.clone()),
        };
        if inner.unreadable_on_disk {
            match load_queue_status(path) {
                LoadQueueOutcome::Loaded(existing) => {
                    let mut merged = existing;
                    merge_unique(&mut merged, std::mem::take(&mut inner.items));
                    inner.items = merged;
                    inner.unreadable_on_disk = false;
                }
                LoadQueueOutcome::Missing | LoadQueueOutcome::Corrupt => {
                    inner.unreadable_on_disk = false;
                }
                LoadQueueOutcome::ReadError(error) => {
                    return Err(format!(
                        "Existing upload queue could not be read before saving: {error}"
                    ));
                }
            }
        }
        save_queue(path, &inner.items)
    }

    pub fn enqueue(&self, additions: Vec<PendingDriveUpload>) -> Result<(), String> {
        if additions.is_empty() {
            return Ok(());
        }
        let persist_result = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| "Quick capture upload queue lock was poisoned".to_owned())?;
            merge_unique(&mut guard.items, additions);
            self.persist_locked(&mut guard)
        };
        self.wake.notify_one();
        if let Err(error) = &persist_result {
            tracing::warn!(%error, "could not persist quick capture upload queue");
        }
        persist_result
    }

    fn snapshot_pending(&self) -> Vec<PendingDriveUpload> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        if guard.unreadable_on_disk
            && let Ok(path) = &self.path
        {
            match load_queue_status(path) {
                LoadQueueOutcome::Loaded(existing) => {
                    let mut merged = existing;
                    merge_unique(&mut merged, std::mem::take(&mut guard.items));
                    guard.items = merged;
                    guard.unreadable_on_disk = false;
                    let _ = save_queue(path, &guard.items);
                }
                LoadQueueOutcome::Missing | LoadQueueOutcome::Corrupt => {
                    guard.unreadable_on_disk = false;
                }
                LoadQueueOutcome::ReadError(_) => {}
            }
        }
        guard.items.clone()
    }

    fn record_item_outcome(&self, item_id: &str, outcome: ItemOutcome) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return true;
        };
        let remaining = match outcome {
            ItemOutcome::Done => {
                guard.items.retain(|entry| entry.id != item_id);
                false
            }
            ItemOutcome::RetryLater {
                uploaded_attachment_id,
            } => {
                if let Some(entry) = guard.items.iter_mut().find(|entry| entry.id == item_id) {
                    entry.attempts = entry.attempts.saturating_add(1);
                    if let Some(id) = uploaded_attachment_id {
                        entry.uploaded_attachment_id = Some(id);
                    }
                }
                true
            }
        };
        if let Err(error) = self.persist_locked(&mut guard) {
            tracing::warn!(%error, "could not persist quick capture upload queue after worker step");
        }
        remaining
    }

    async fn drain_once(&self) -> bool {
        let queue = self.clone();
        let pending = crate::command_dispatch::blocking(move || queue.snapshot_pending())
            .await
            .unwrap_or_default();
        if pending.is_empty() {
            return false;
        }
        let mut any_remaining = false;
        for item in pending {
            let queue = self.clone();
            let remaining = crate::command_dispatch::blocking(move || {
                let outcome = process_one(&item);
                queue.record_item_outcome(&item.id, outcome)
            })
            .await
            .unwrap_or(true);
            if remaining {
                any_remaining = true;
            }
        }
        any_remaining
    }
}

/// Initializes the persistent background Drive upload queue and starts its retry worker.
pub fn start(app: &AppHandle) {
    let path = app
        .path()
        .app_config_dir()
        .map(|dir| dir.join(QUEUE_FILE))
        .map_err(|error| error.to_string());
    let (loaded, unreadable_on_disk) = match &path {
        Ok(path) => match load_queue_status(path) {
            LoadQueueOutcome::Loaded(items) => (items, false),
            LoadQueueOutcome::Missing | LoadQueueOutcome::Corrupt => (Vec::new(), false),
            LoadQueueOutcome::ReadError(_) => (Vec::new(), true),
        },
        Err(error) => {
            tracing::warn!(%error, "could not resolve config directory for quick capture upload queue");
            (Vec::new(), false)
        }
    };
    let queue = QuickCaptureUploadQueue {
        path,
        inner: Arc::new(Mutex::new(QueueInner {
            items: loaded,
            unreadable_on_disk,
        })),
        wake: Arc::new(Notify::new()),
    };
    app.manage(queue.clone());

    tauri::async_runtime::spawn(async move {
        let mut delay = INITIAL_RETRY_DELAY;
        loop {
            let remaining = queue.drain_once().await;
            if remaining {
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {
                        delay = (delay * 2).min(MAX_RETRY_DELAY);
                    }
                    _ = queue.wake.notified() => {
                        delay = INITIAL_RETRY_DELAY;
                    }
                }
            } else {
                delay = INITIAL_RETRY_DELAY;
                queue.wake.notified().await;
            }
        }
    });
}

/// Enqueues local Quick Capture attachments for background Google Drive upload.
/// Returns `Ok(())` only when the queue was durably persisted to disk.
pub async fn enqueue(app: &AppHandle, items: Vec<PendingDriveUpload>) -> Result<(), String> {
    let Some(queue) = app.try_state::<QuickCaptureUploadQueue>() else {
        return Err("Quick capture upload queue is not initialized".to_owned());
    };
    let queue = queue.inner().clone();
    crate::command_dispatch::blocking(move || queue.enqueue(items))
        .await
        .map_err(|error| format!("Could not persist quick capture upload queue: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str) -> PendingDriveUpload {
        PendingDriveUpload {
            id: id.to_owned(),
            request_id: format!("req-{id}"),
            local_attachment_id: format!("att-{id}"),
            workspace_id: "ws-1".to_owned(),
            filename: "shot.png".to_owned(),
            target: UploadTarget::Ticket {
                reference: "T-AA1".to_owned(),
            },
            destination: DriveUploadDestination {
                connection_id: "conn-1".to_owned(),
                folder_id: "folder-1".to_owned(),
                resource_key: None,
            },
            uploaded_attachment_id: None,
            attempts: 0,
        }
    }

    #[test]
    fn queue_persists_reloads_and_recovers_from_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(QUEUE_FILE);
        assert_eq!(load_queue_status(&path), LoadQueueOutcome::Missing);

        let items = vec![sample_item("1"), sample_item("2")];
        save_queue(&path, &items).unwrap();
        assert_eq!(load_queue_status(&path), LoadQueueOutcome::Loaded(items));

        fs::write(&path, b"{corrupt").unwrap();
        assert_eq!(load_queue_status(&path), LoadQueueOutcome::Corrupt);
    }

    #[test]
    fn unreadable_queue_merges_existing_items_when_access_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(QUEUE_FILE);
        save_queue(&path, &[sample_item("a")]).unwrap();

        let queue = QuickCaptureUploadQueue {
            path: Ok(path.clone()),
            inner: Arc::new(Mutex::new(QueueInner {
                items: Vec::new(),
                unreadable_on_disk: true,
            })),
            wake: Arc::new(Notify::new()),
        };

        queue.enqueue(vec![sample_item("b")]).unwrap();
        let LoadQueueOutcome::Loaded(reloaded) = load_queue_status(&path) else {
            panic!("expected loaded queue");
        };
        let ids: Vec<&str> = reloaded.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[test]
    fn replaces_canonical_attachment_uri_in_markdown_when_present() {
        let body = "Note\n\n![shot.png](ticketd://attachment/ws-1/att-old)";
        let updated = replace_attachment_uri(body, "ws-1", "att-old", "att-new").unwrap();
        assert_eq!(
            updated,
            "Note\n\n![shot.png](ticketd://attachment/ws-1/att-new)"
        );
        assert_eq!(
            replace_attachment_uri("Edited away", "ws-1", "att-old", "att-new"),
            None
        );
    }
}
