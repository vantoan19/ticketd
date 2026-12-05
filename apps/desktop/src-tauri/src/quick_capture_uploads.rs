//! Durable background upload queue for Quick Capture images when Settings › Files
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

use ticketd_core::drive::{
    DriveUploadDestination, GoogleDrive, GoogleTransport, PlatformCredentialStore,
};
use ticketd_core::{DocumentPatch, TicketPatch, Workspace, WriteRequest};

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
    #[serde(default)]
    pub attempts: u32,
}

#[derive(Clone)]
pub struct QuickCaptureUploadQueue {
    path: Result<PathBuf, String>,
    items: Arc<Mutex<Vec<PendingDriveUpload>>>,
    wake: Arc<Notify>,
}

pub fn load_queue(path: &Path) -> Vec<PendingDriveUpload> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "could not read quick capture upload queue"
            );
            return Vec::new();
        }
    };
    match serde_json::from_slice::<Vec<PendingDriveUpload>>(&bytes) {
        Ok(items) => items,
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "quick capture upload queue is corrupt; resetting queue"
            );
            Vec::new()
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

/// Promotes a record's reference from the local snapshot attachment ID to the
/// uploaded Google Drive attachment ID without failing if the record was edited
/// or deleted in the meantime.
pub fn promote_record_attachment(
    workspace: &mut Workspace,
    item: &PendingDriveUpload,
    replacement_id: &str,
) -> Result<(), ticketd_core::Error> {
    match &item.target {
        UploadTarget::Ticket { reference } => {
            let ticket = match workspace.show_ticket(reference) {
                Ok(ticket) => ticket,
                Err(_) => return Ok(()),
            };
            if let Some(updated_body) = replace_attachment_uri(
                &ticket.body,
                &item.workspace_id,
                &item.local_attachment_id,
                replacement_id,
            ) {
                let _ = workspace.change_ticket(
                    reference,
                    TicketPatch {
                        body: Some(updated_body),
                        expected_body: Some(ticket.body),
                        ..TicketPatch::default()
                    },
                );
            }
            let replace_req = format!("qc-replace-{}", item.id);
            let _ = workspace.write(
                Some(&replace_req),
                WriteRequest::ReplaceTicketAttachment {
                    reference: reference.clone(),
                    previous_id: item.local_attachment_id.clone(),
                    replacement_id: replacement_id.to_owned(),
                },
            );
            Ok(())
        }
        UploadTarget::Document { id } => {
            let doc = match workspace.show_document(id) {
                Ok(doc) => doc,
                Err(_) => return Ok(()),
            };
            if let Some(updated_body) = replace_attachment_uri(
                &doc.body,
                &item.workspace_id,
                &item.local_attachment_id,
                replacement_id,
            ) {
                let _ = workspace.change_document(
                    id,
                    DocumentPatch {
                        title: None,
                        body: Some(updated_body),
                        summary: None,
                        expected_updated_at: Some(doc.updated_at),
                    },
                );
            }
            Ok(())
        }
    }
}

enum ItemOutcome {
    Done,
    RetryLater,
}

fn process_one(item: &PendingDriveUpload) -> ItemOutcome {
    let local_path = match crate::open_workspace()
        .and_then(|w| w.attachment_open_path(&item.local_attachment_id))
    {
        Ok(path) => path,
        Err(error) => {
            // If the local snapshot is gone (purged/deleted), drop the stale queue entry.
            tracing::info!(
                error_kind = error.kind().code(),
                "local attachment no longer exists; dropping queued quick capture upload"
            );
            return ItemOutcome::Done;
        }
    };
    let bytes = match fs::read(&local_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(%error, "could not read local snapshot for queued quick capture upload");
            return ItemOutcome::Done;
        }
    };
    let transport = GoogleTransport::default();
    let provider = GoogleDrive::new(
        &item.destination.connection_id,
        &PlatformCredentialStore,
        &transport,
    );
    let uploaded = match crate::open_workspace().and_then(|mut w| {
        w.upload_drive_bytes(
            &item.request_id,
            &item.filename,
            &bytes,
            &item.destination,
            &provider,
            |_, _| true,
        )
    }) {
        Ok(attachment) => attachment,
        Err(error) => {
            tracing::warn!(
                error_kind = error.kind().code(),
                attempts = item.attempts + 1,
                "queued quick capture drive upload failed; will retry"
            );
            return ItemOutcome::RetryLater;
        }
    };

    if let Err(error) = crate::open_workspace()
        .and_then(|mut w| promote_record_attachment(&mut w, item, &uploaded.id))
    {
        tracing::warn!(
            error_kind = error.kind().code(),
            "uploaded quick capture file to drive but could not promote record reference"
        );
    } else {
        tracing::info!("promoted queued quick capture attachment to google drive");
    }
    ItemOutcome::Done
}

impl QuickCaptureUploadQueue {
    fn persist(&self, items: &[PendingDriveUpload]) {
        if let Ok(path) = &self.path
            && let Err(error) = save_queue(path, items)
        {
            tracing::warn!(%error, "could not persist quick capture upload queue");
        }
    }

    pub fn enqueue(&self, additions: Vec<PendingDriveUpload>) {
        if additions.is_empty() {
            return;
        }
        let snapshot = {
            let Ok(mut guard) = self.items.lock() else {
                return;
            };
            for item in additions {
                if !guard
                    .iter()
                    .any(|existing| existing.local_attachment_id == item.local_attachment_id)
                {
                    guard.push(item);
                }
            }
            guard.clone()
        };
        self.persist(&snapshot);
        self.wake.notify_one();
    }

    async fn drain_once(&self) -> bool {
        let pending = self
            .items
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        if pending.is_empty() {
            return false;
        }
        let mut any_remaining = false;
        for item in pending {
            let item_clone = item.clone();
            let outcome = tauri::async_runtime::spawn_blocking(move || process_one(&item_clone))
                .await
                .unwrap_or(ItemOutcome::RetryLater);
            let updated = {
                let Ok(mut guard) = self.items.lock() else {
                    return true;
                };
                match outcome {
                    ItemOutcome::Done => {
                        guard.retain(|entry| entry.id != item.id);
                    }
                    ItemOutcome::RetryLater => {
                        any_remaining = true;
                        if let Some(entry) = guard.iter_mut().find(|entry| entry.id == item.id) {
                            entry.attempts = entry.attempts.saturating_add(1);
                        }
                    }
                }
                guard.clone()
            };
            self.persist(&updated);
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
    let loaded = match &path {
        Ok(path) => load_queue(path),
        Err(error) => {
            tracing::warn!(%error, "could not resolve config directory for quick capture upload queue");
            Vec::new()
        }
    };
    let queue = QuickCaptureUploadQueue {
        path,
        items: Arc::new(Mutex::new(loaded)),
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
pub fn enqueue(app: &AppHandle, items: Vec<PendingDriveUpload>) {
    if let Some(queue) = app.try_state::<QuickCaptureUploadQueue>() {
        queue.enqueue(items);
    }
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
            attempts: 0,
        }
    }

    #[test]
    fn queue_persists_reloads_and_recovers_from_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(QUEUE_FILE);
        assert!(load_queue(&path).is_empty());

        let items = vec![sample_item("1"), sample_item("2")];
        save_queue(&path, &items).unwrap();
        assert_eq!(load_queue(&path), items);

        fs::write(&path, "{broken json").unwrap();
        assert!(load_queue(&path).is_empty());
    }

    #[test]
    fn replaces_canonical_attachment_uri_in_markdown_when_present() {
        let body = "Notes\n\n![shot.png](ticketd://attachment/ws-1/local-1)\n";
        let promoted = replace_attachment_uri(body, "ws-1", "local-1", "drive-9").unwrap();
        assert_eq!(
            promoted,
            "Notes\n\n![shot.png](ticketd://attachment/ws-1/drive-9)\n"
        );
        assert!(replace_attachment_uri("Edited away", "ws-1", "local-1", "drive-9").is_none());
    }
}
