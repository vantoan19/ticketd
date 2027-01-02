//! The native drop grants a draft temporary access to those exact selected files.
use crate::command_dispatch::blocking;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use tauri::{Emitter, Manager};
use ticketd_core::SelectedChatFile;

use crate::chats::{AttachmentInput, ChatFailure, Outcome};

const DROP_LIFETIME: Duration = Duration::from_secs(120);
const RECENT_DROPS: usize = 4;
const FILES_PER_DROP: usize = 32;
const DROP_EVENT: &str = "chat-files-dropped";

#[derive(Clone, Default)]
pub(crate) struct DroppedFiles(Arc<Mutex<VecDeque<Batch>>>);

struct Batch {
    id: String,
    received: Instant,
    files: Vec<Option<Result<SelectedChatFile, String>>>,
}

#[derive(serde::Serialize)]
struct DropNotice {
    id: String,
    names: Vec<String>,
}

impl DroppedFiles {
    fn remember(&self, paths: &[PathBuf]) -> Option<DropNotice> {
        if paths.is_empty() {
            return None;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let names = paths
            .iter()
            .map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Unnamed file".to_owned())
            })
            .collect();
        let files = paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                Some(if index < FILES_PER_DROP {
                    SelectedChatFile::open(path).map_err(|error| error.to_string())
                } else {
                    Err(format!("Drop up to {FILES_PER_DROP} files at a time."))
                })
            })
            .collect();
        let mut recent = self.0.lock().ok()?;
        recent.push_front(Batch {
            id: id.clone(),
            received: Instant::now(),
            files,
        });
        recent.truncate(RECENT_DROPS);
        Some(DropNotice { id, names })
    }

    fn take(&self, id: &str, index: usize) -> Option<Result<SelectedChatFile, String>> {
        let mut recent = self.0.lock().ok()?;
        recent.retain(|batch| batch.received.elapsed() < DROP_LIFETIME);
        let batch = recent.iter_mut().find(|batch| batch.id == id)?;
        let file = batch.files.get_mut(index)?.take();
        if batch.files.iter().all(Option::is_none) {
            recent.retain(|batch| batch.id != id);
        }
        file
    }

    fn expire(&self, id: &str) {
        if let Ok(mut recent) = self.0.lock() {
            recent.retain(|batch| batch.id != id);
        }
    }
}

struct DropJob {
    window: tauri::Window,
    drops: DroppedFiles,
    paths: Vec<PathBuf>,
    position: tauri::PhysicalPosition<f64>,
}

fn drop_queue() -> &'static tokio::sync::mpsc::UnboundedSender<DropJob> {
    static QUEUE: OnceLock<tokio::sync::mpsc::UnboundedSender<DropJob>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DropJob>();
        tauri::async_runtime::spawn(async move {
            while let Some(job) = rx.recv().await {
                let drops = job.drops.clone();
                let paths = job.paths;
                let notice = match blocking(move || drops.remember(&paths)).await {
                    Ok(Some(notice)) => notice,
                    _ => continue,
                };
                let (drops, id) = (job.drops, notice.id.clone());
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(DROP_LIFETIME).await;
                    drops.expire(&id);
                });
                let _ =
                    job.window
                        .emit_to(job.window.label(), DROP_EVENT, (&notice, &job.position));
            }
        });
        tx
    })
}

pub(crate) fn notify(window: &tauri::Window, event: &tauri::WindowEvent) {
    let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, position }) = event else {
        return;
    };
    if window.label() != "main" || paths.is_empty() {
        return;
    }
    let _ = drop_queue().send(DropJob {
        window: window.clone(),
        drops: window.state::<DroppedFiles>().inner().clone(),
        paths: paths.clone(),
        position: *position,
    });
}

fn refused(message: impl Into<String>) -> ChatFailure {
    ChatFailure {
        code: "invalid_attachment",
        message: message.into(),
        prepared_worktree: None,
        restart_at: None,
    }
}

#[tauri::command]
pub async fn chat_capture_dropped_file(
    window: tauri::Window,
    drops: tauri::State<'_, DroppedFiles>,
    batch: String,
    index: usize,
) -> Outcome<AttachmentInput> {
    let file = (window.label() == "main")
        .then(|| drops.take(&batch, index))
        .flatten()
        .ok_or_else(|| refused("Drop the file again to attach it."))?
        .map_err(refused)?;
    blocking(move || {
        let limit = crate::open_workspace()?.attachment_upload_limit()?;
        file.capture(limit)
            .map(AttachmentInput::from_content)
            .map_err(|error| refused(error.to_string()))
    })
    .await
    .map_err(|_| refused("The dropped file could not be read."))?
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::DroppedFiles;

    #[test]
    fn a_drop_grants_each_selected_file_once_and_capture_limits_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("notes.txt");
        let large = dir.path().join("oversized.log");
        fs::write(&good, "hello").unwrap();
        fs::write(&large, "123456").unwrap();
        let drops = DroppedFiles::default();
        let batch = drops
            .remember(&[good, large, dir.path().to_path_buf()])
            .unwrap();
        assert!(drops.take("unknown", 0).is_none());
        assert!(drops.take(&batch.id, 3).is_none());
        let selected = drops.take(&batch.id, 0).unwrap().unwrap();
        assert!(drops.take(&batch.id, 0).is_none());
        assert_eq!(selected.capture(5).unwrap().bytes(), b"hello");
        assert!(
            drops
                .take(&batch.id, 1)
                .unwrap()
                .unwrap()
                .capture(5)
                .is_err()
        );
        assert!(drops.take(&batch.id, 2).unwrap().is_err());
    }

    #[test]
    fn capture_keeps_the_selected_file_when_its_name_is_reused() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("notes.txt");
        fs::write(&name, "selected").unwrap();
        let drops = DroppedFiles::default();
        let notice = drops.remember(std::slice::from_ref(&name)).unwrap();
        fs::rename(&name, dir.path().join("original.txt")).unwrap();
        fs::write(&name, "replacement").unwrap();

        let selected = drops.take(&notice.id, 0).unwrap().unwrap();
        let content = selected.capture(100).unwrap();
        assert_eq!(content.name(), "notes.txt");
        assert_eq!(content.bytes(), b"selected");
    }
}

command_family![chat_capture_dropped_file,];
