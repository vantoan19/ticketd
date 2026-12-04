//! The native drop grants a draft temporary access to those exact selected files.
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use tauri::{Emitter, Manager};
use ticketd_core::ChatAttachmentContent;

use crate::chats::{AttachmentInput, ChatFailure, Outcome};

const DROP_LIFETIME: Duration = Duration::from_secs(120);
const RECENT_DROPS: usize = 4;
const DROP_EVENT: &str = "chat-files-dropped";

#[derive(Default)]
pub(crate) struct DroppedFiles(Mutex<VecDeque<Batch>>);

struct Batch {
    id: String,
    received: Instant,
    paths: Vec<Option<PathBuf>>,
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
        let mut recent = self.0.lock().ok()?;
        let id = uuid::Uuid::new_v4().to_string();
        let names = paths
            .iter()
            .map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Unnamed file".to_owned())
            })
            .collect();
        recent.push_front(Batch {
            id: id.clone(),
            received: Instant::now(),
            paths: paths.iter().cloned().map(Some).collect(),
        });
        recent.truncate(RECENT_DROPS);
        Some(DropNotice { id, names })
    }

    fn take(&self, id: &str, index: usize) -> Option<PathBuf> {
        let mut recent = self.0.lock().ok()?;
        recent.retain(|batch| batch.received.elapsed() < DROP_LIFETIME);
        let batch = recent.iter_mut().find(|batch| batch.id == id)?;
        let path = batch.paths.get_mut(index)?.take();
        if batch.paths.iter().all(Option::is_none) {
            recent.retain(|batch| batch.id != id);
        }
        path
    }
}

pub(crate) fn notify(window: &tauri::Window, event: &tauri::WindowEvent) {
    let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, position }) = event else {
        return;
    };
    if window.label() != "main" {
        return;
    }
    let Some(notice) = window.state::<DroppedFiles>().remember(paths) else {
        return;
    };
    let _ = window.emit_to(window.label(), DROP_EVENT, (&notice, position));
}

fn refused(message: impl Into<String>) -> ChatFailure {
    ChatFailure {
        code: "invalid_attachment",
        message: message.into(),
        prepared_worktree: None,
    }
}

#[tauri::command]
pub async fn chat_capture_dropped_file(
    window: tauri::Window,
    drops: tauri::State<'_, DroppedFiles>,
    batch: String,
    index: usize,
) -> Outcome<AttachmentInput> {
    let path = (window.label() == "main")
        .then(|| drops.take(&batch, index))
        .flatten()
        .ok_or_else(|| refused("Drop the file again to attach it."))?;
    tauri::async_runtime::spawn_blocking(move || {
        let limit = crate::open_workspace()?.attachment_upload_limit()?;
        ChatAttachmentContent::from_selected_file(&path, limit)
            .map(AttachmentInput::from_content)
            .map_err(|error| refused(error.to_string()))
    })
    .await
    .map_err(|_| refused("The dropped file could not be read."))?
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ticketd_core::ChatAttachmentContent;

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
            .remember(&[good.clone(), large, dir.path().to_path_buf()])
            .unwrap();
        assert!(drops.take("unknown", 0).is_none());
        assert!(drops.take(&batch.id, 3).is_none());
        let selected = drops.take(&batch.id, 0).unwrap();
        assert_eq!(selected, good);
        assert!(drops.take(&batch.id, 0).is_none());
        let capture = ChatAttachmentContent::from_selected_file;
        assert_eq!(capture(&selected, 5).unwrap().bytes(), b"hello");
        assert!(capture(&drops.take(&batch.id, 1).unwrap(), 5).is_err());
        assert!(capture(&drops.take(&batch.id, 2).unwrap(), 5).is_err());
    }
}
