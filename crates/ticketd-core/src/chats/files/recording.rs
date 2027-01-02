use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::{ChatLocalFilePreview, CheckedChatFile, OpenedLocalFile, local_preview_extension};
use crate::attachment_previews;

/// A recording read through the exact file handle checked by the Chat resolver.
#[derive(Debug)]
pub struct ChatRecording {
    file: Mutex<File>,
    media_type: &'static str,
    length: u64,
    pub(super) original: Option<Arc<CheckedChatFile>>,
}

impl ChatRecording {
    pub(super) fn recognizes(path: &Path) -> bool {
        matches!(
            local_preview_extension(path).as_str(),
            "mp4" | "mov" | "m4v" | "m4a" | "webm" | "wav" | "ogg" | "ogv" | "oga" | "mp3"
        )
    }

    pub(super) fn probe(opened: &OpenedLocalFile) -> io::Result<Option<Self>> {
        let mut header = Vec::new();
        let mut file = &opened.file;
        file.by_ref().take(64 * 1024).read_to_end(&mut header)?;
        file.seek(SeekFrom::Start(0))?;
        let Some(media_type) = attachment_previews::classify(&header)
            .filter(|kind| kind.starts_with("video/") || kind.starts_with("audio/"))
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            file: Mutex::new(opened.file.try_clone()?),
            media_type,
            length: opened.file.metadata()?.len(),
            original: None,
        }))
    }

    /// The system player may only open the same checked, direct local file.
    pub fn original(&self) -> Option<Arc<CheckedChatFile>> {
        self.original.clone()
    }

    pub fn preview(&self) -> ChatLocalFilePreview {
        ChatLocalFilePreview::Recording {
            media_type: self.media_type,
            total_bytes: self.length,
        }
    }

    pub fn media_type(&self) -> &'static str {
        self.media_type
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.length.saturating_sub(offset).min(buffer.len() as u64) as usize;
        let mut file = self
            .file
            .lock()
            .map_err(|_| io::Error::other("Could not read the recording."))?;
        file.seek(SeekFrom::Start(offset))?;
        file.read(&mut buffer[..length])
    }
}
