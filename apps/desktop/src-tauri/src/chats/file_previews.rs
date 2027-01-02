use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ticketd_core::chat_line_comments::{self, LineComment, LineCommentContent, LineCommentRead};
use ticketd_core::{
    Chat, ChatArchive, ChatFilePreviewReceipt, ChatFileRefreshError, ChatLocalFilePreview,
    ChatRecording, ClickedChatFileConsent, RefreshableChatFilePreview, chat_file_comment_revision,
    preview_clicked_chat_file_with_refresh, preview_local_chat_file_with_refresh,
    preview_picked_file,
};
use uuid::Uuid;

use crate::chat_recording::RecordingListener;

use super::{
    ChatFailure, Chats, Outcome, RESTORING_WORKSPACE, comment_changed, failed, local_file_failure,
    lock, stale,
};

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CommentSendAction {
    Send,
    Queue,
    Continue,
    SubAgent,
}

#[derive(Deserialize)]
pub(crate) struct CommentSendGuard {
    action: CommentSendAction,
    recipient: Option<String>,
    lines: Vec<LineComment>,
    selections: Vec<SelectionCommentCheck>,
    pictures: Vec<PictureCommentCheck>,
}

#[derive(Deserialize)]
struct SelectionCommentCheck {
    source: SelectionCommentSource,
    recipient: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SelectionCommentSource {
    File {
        path: String,
        revision: String,
    },
    Sent {
        id: String,
    },
    Managed {
        workspace: String,
        id: String,
        revision: String,
    },
}

#[derive(Deserialize)]
struct PictureCommentCheck {
    source: PictureCommentSource,
    recipient: Option<String>,
    digest: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum PictureCommentSource {
    Step {
        id: String,
    },
    Local {
        path: String,
    },
    Working {
        path: String,
        revision: Option<String>,
    },
    Sent {
        id: String,
    },
    Managed {
        workspace: String,
        id: String,
        locator: String,
    },
}

const MAX_FILE_PREVIEWS: usize = 128;
const MAX_ARCHIVE_PREVIEWS: usize = 8;
const MAX_RECORDINGS: usize = 32;
const RECORDING_OPEN_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) struct RecordingPreview {
    id: Uuid,
    chat_id: String,
    folder: String,
    opened: Instant,
    source: Option<ChatRecording>,
    original: Option<std::sync::Arc<ticketd_core::CheckedChatFile>>,
    _listener: Option<RecordingListener>,
}

#[derive(Clone)]
pub(super) struct FilePreviewReceipt {
    id: Uuid,
    chat_id: String,
    generation: u64,
    folder: String,
    requested_path: String,
    source: ChatFilePreviewReceipt,
    version: u64,
}

pub(super) struct PickedFileReceipt {
    id: Uuid,
    window: String,
    generation: u64,
    source: ChatFilePreviewReceipt,
}

pub(super) struct ArchivePreview {
    id: Uuid,
    chat_id: String,
    folder: String,
    source: Arc<ChatArchive>,
}

#[derive(Debug, Serialize)]
pub struct ChatFilePreview {
    #[serde(flatten)]
    preview: ChatLocalFilePreview,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    refresh: Option<RefreshFields>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recording_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    archive_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PickedFilePreview {
    path: String,
    view: ChatFilePreview,
    recording_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    external_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct RefreshFields {
    refresh_id: String,
    refresh_version: u64,
    refresh_paused: bool,
    size: u64,
    modified_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
}

impl FilePreviewReceipt {
    fn fields(&self, archived: bool, preview: &ChatLocalFilePreview) -> Option<RefreshFields> {
        let (size, modified_ms) = self.source.stamp()?;
        let revision = if matches!(
            preview,
            ChatLocalFilePreview::Text { .. }
                | ChatLocalFilePreview::Csv { .. }
                | ChatLocalFilePreview::Html { .. }
                | ChatLocalFilePreview::Word { .. }
                | ChatLocalFilePreview::Pdf { .. }
                | ChatLocalFilePreview::Spreadsheet { .. }
                | ChatLocalFilePreview::Image { .. }
                | ChatLocalFilePreview::Svg { .. }
        ) {
            Some(self.source.comment_revision())
        } else {
            None
        };
        Some(RefreshFields {
            refresh_id: self.id.simple().to_string(),
            refresh_version: self.version,
            refresh_paused: archived,
            size,
            modified_ms,
            revision,
        })
    }
}

impl Chats {
    fn preview_chat(&self, chat_id: &str, generation: u64) -> Outcome<Chat> {
        self.check_restore_generation(generation)?;
        let chat = self.workspace()?.chat(chat_id)?;
        if chat.trashed {
            return Err(stale("The Chat is no longer active."));
        }
        self.check_restore_generation(generation)?;
        Ok(chat)
    }

    fn validate_preview_chat(&self, chat: &Chat, generation: u64) -> Outcome<()> {
        let current = self.preview_chat(&chat.id, generation)?;
        if current.execution_folder != chat.execution_folder || current.archived != chat.archived {
            return Err(stale(
                "The Chat or its folder changed. Open the file again.",
            ));
        }
        Ok(())
    }

    fn keep_file_preview(
        &self,
        chat: &Chat,
        generation: u64,
        path: &str,
        (preview, mut source, recording, archive): RefreshableChatFilePreview,
    ) -> Outcome<ChatFilePreview> {
        if chat.archived
            && let ChatLocalFilePreview::Log { page } = &preview
            && let Some(source) = &mut source
        {
            source
                .pin_archived_log(page)
                .map_err(|_| stale("The log changed. Open it again."))?;
        }
        let mut restore = lock(&self.restore_state);
        if restore.replacing || restore.generation != generation {
            return Err(failed(RESTORING_WORKSPACE));
        }
        let refresh = source
            .filter(|_| !chat.archived || matches!(preview, ChatLocalFilePreview::Log { .. }))
            .and_then(|source| {
                let receipt = FilePreviewReceipt {
                    id: Uuid::new_v4(),
                    chat_id: chat.id.clone(),
                    generation,
                    folder: chat.execution_folder.clone(),
                    requested_path: path.to_owned(),
                    source,
                    version: 0,
                };
                let fields = receipt.fields(chat.archived, &preview)?;
                if restore.file_previews.len() == MAX_FILE_PREVIEWS {
                    restore.file_previews.pop_front();
                }
                restore.file_previews.push_back(receipt);
                Some(fields)
            });
        let recording_id = if let Some(recording) = recording {
            restore.recordings.retain(|entry| {
                entry.source.is_none() || entry.opened.elapsed() < RECORDING_OPEN_TIMEOUT
            });
            if restore.recordings.len() == MAX_RECORDINGS {
                return Err(failed(
                    "Close a recording tab before opening another recording.",
                ));
            }
            let id = Uuid::new_v4();
            restore.recordings.push(RecordingPreview {
                id,
                chat_id: chat.id.clone(),
                folder: chat.execution_folder.clone(),
                opened: Instant::now(),
                original: recording.original(),
                source: Some(recording),
                _listener: None,
            });
            Some(id.simple().to_string())
        } else {
            None
        };
        let archive_id = archive.map(|source| {
            let id = Uuid::new_v4();
            if restore.archive_previews.len() == MAX_ARCHIVE_PREVIEWS {
                restore.archive_previews.pop_front();
            }
            restore.archive_previews.push_back(ArchivePreview {
                id,
                chat_id: chat.id.clone(),
                folder: chat.execution_folder.clone(),
                source: Arc::new(source),
            });
            id.simple().to_string()
        });
        Ok(ChatFilePreview {
            preview,
            refresh,
            recording_id,
            archive_id,
        })
    }

    pub fn preview_archive_entry(
        &self,
        chat_id: &str,
        archive_id: &str,
        path: &str,
    ) -> Outcome<ChatLocalFilePreview> {
        let expired = || stale("The ZIP preview expired. Open the archive again.");
        let id = Uuid::parse_str(archive_id).map_err(|_| expired())?;
        let generation = lock(&self.restore_state).generation;
        let chat = if chat_id.is_empty() {
            self.check_restore_generation(generation)?;
            None
        } else {
            Some(self.preview_chat(chat_id, generation)?)
        };
        let source = lock(&self.restore_state)
            .archive_previews
            .iter()
            .find(|entry| {
                entry.id == id
                    && entry.chat_id == chat_id
                    && entry.folder == chat.as_ref().map_or("", |chat| &chat.execution_folder)
            })
            .map(|entry| Arc::clone(&entry.source))
            .ok_or_else(expired)?;
        let preview = source.entry(path);
        if let Some(chat) = chat {
            self.validate_preview_chat(&chat, generation)?;
        } else {
            self.check_restore_generation(generation)?;
        }
        if !lock(&self.restore_state)
            .archive_previews
            .iter()
            .any(|entry| entry.id == id)
        {
            return Err(expired());
        }
        Ok(preview)
    }

    pub fn open_recording(
        &self,
        chat_id: &str,
        recording_id: &str,
        origin: String,
    ) -> Outcome<String> {
        self.start_recording(chat_id, recording_id, |source| {
            RecordingListener::start(source, origin)
        })
    }

    pub(super) fn start_recording(
        &self,
        chat_id: &str,
        recording_id: &str,
        start: impl FnOnce(ChatRecording) -> std::io::Result<(String, RecordingListener)>,
    ) -> Outcome<String> {
        let expired = || stale("This recording preview expired. Open the file again.");
        let id = Uuid::parse_str(recording_id).map_err(|_| expired())?;
        let generation = lock(&self.restore_state).generation;
        let chat = self.preview_chat(chat_id, generation)?;
        let mut restore = lock(&self.restore_state);
        if restore.replacing || restore.generation != generation {
            return Err(failed(RESTORING_WORKSPACE));
        }
        let entry = restore
            .recordings
            .iter_mut()
            .find(|entry| {
                entry.id == id
                    && entry.chat_id == chat_id
                    && entry.folder == chat.execution_folder
                    && entry.opened.elapsed() < RECORDING_OPEN_TIMEOUT
            })
            .ok_or_else(expired)?;
        let source = entry.source.take().ok_or_else(expired)?;
        let (url, listener) =
            start(source).map_err(|_| failed("Could not start the recording player."))?;
        entry._listener = Some(listener);
        Ok(url)
    }

    pub fn recording_original(
        &self,
        chat_id: &str,
        recording_id: &str,
    ) -> Outcome<std::sync::Arc<ticketd_core::CheckedChatFile>> {
        let unavailable = || stale("Open the original local recording again.");
        let id = Uuid::parse_str(recording_id).map_err(|_| unavailable())?;
        let generation = lock(&self.restore_state).generation;
        let chat = self.preview_chat(chat_id, generation)?;
        let restore = lock(&self.restore_state);
        if restore.replacing || restore.generation != generation {
            return Err(failed(RESTORING_WORKSPACE));
        }
        restore
            .recordings
            .iter()
            .find(|entry| {
                entry.id == id
                    && entry.chat_id == chat_id
                    && entry.folder == chat.execution_folder
                    // A failed listener still leaves the checked original in the open tab.
                    && entry.source.is_none()
            })
            .and_then(|entry| entry.original.clone())
            .ok_or_else(unavailable)
    }

    pub fn close_recording(&self, recording_id: &str) {
        if let Ok(id) = Uuid::parse_str(recording_id) {
            lock(&self.restore_state)
                .recordings
                .retain(|entry| entry.id != id);
        }
    }

    pub fn preview_local_file(&self, chat_id: &str, path: &str) -> Outcome<ChatFilePreview> {
        let generation = lock(&self.restore_state).generation;
        let chat = self.preview_chat(chat_id, generation)?;
        let preview = preview_local_chat_file_with_refresh(
            Path::new(&chat.execution_folder),
            Path::new(path),
        )
        .map_err(|error| local_file_failure(path, error))?;
        self.validate_preview_chat(&chat, generation)?;
        self.keep_file_preview(&chat, generation, path, preview)
    }

    pub fn validate_line_comments(
        &self,
        chat_id: &str,
        comments: &[LineComment],
        recipient: Option<String>,
    ) -> Outcome<Option<String>> {
        let generation = lock(&self.restore_state).generation;
        let chat = self.preview_chat(chat_id, generation)?;
        let answering = || -> Outcome<Option<String>> {
            Ok(self
                .workspace()?
                .chat_agents(chat_id)?
                .answering
                .map(|agent| agent.id))
        };
        let addressed = match &recipient {
            Some(id) => Some(id.clone()),
            None => answering()?,
        };
        chat_line_comments::validate(comments, addressed.as_deref(), |read| match read {
            LineCommentRead::File { path, revision } => {
                self.read_line_comment_file(&chat, generation, path, revision)
            }
            LineCommentRead::Diff { path, tool_id } => self
                .file_diff(chat_id, path, *tool_id)
                .map(|diff| Some(LineCommentContent::Diff(diff))),
            LineCommentRead::Comparison { tool_id, scope } => self
                .turn_changes(chat_id, *tool_id, *scope)
                .map(|comparison| Some(LineCommentContent::Comparison(comparison))),
        })
        .map_err(failed)?;
        self.validate_preview_chat(&chat, generation)?;
        if recipient.is_none() && answering()? != addressed {
            return Err(failed(
                "The recipient changed during comment verification. Check the recipient and send the draft again.",
            ));
        }
        Ok(addressed)
    }

    pub(super) fn validate_comment_send(
        &self,
        chat_id: &str,
        action: CommentSendAction,
        recipient: Option<&str>,
        guard: &CommentSendGuard,
    ) -> Outcome<()> {
        if action != guard.action {
            return Err(comment_changed(
                "The send action changed. Check the draft and try again.",
            ));
        }
        if matches!(
            action,
            CommentSendAction::Queue | CommentSendAction::SubAgent
        ) && !guard.pictures.is_empty()
        {
            return Err(comment_changed(
                "Send the draft in the main Chat to share its picture comments.",
            ));
        }
        let check_error = |error: ChatFailure| match error.code {
            "failed" | "stale" | "gone" => comment_changed(error.message),
            _ => error,
        };
        let generation = lock(&self.restore_state).generation;
        let require_recipient = |expected: Option<&str>| {
            if expected == guard.recipient.as_deref() {
                Ok(())
            } else {
                Err(comment_changed(
                    "The recipient changed. Remove the comment or address the original recipient.",
                ))
            }
        };
        if recipient.is_some() {
            require_recipient(recipient)?;
        }
        for selection in &guard.selections {
            require_recipient(selection.recipient.as_deref())?;
            match &selection.source {
                SelectionCommentSource::File { path, revision } => {
                    self.check_file_comment_revision(chat_id, path, revision)
                        .map_err(check_error)?;
                }
                SelectionCommentSource::Sent { id } => {
                    self.attachment_preview(chat_id, id).map_err(check_error)?;
                }
                SelectionCommentSource::Managed {
                    workspace,
                    id,
                    revision,
                } => {
                    self.workspace()?
                        .check_attachment_selection_revision(workspace, id, revision)
                        .map_err(|error| comment_changed(error.to_string()))?;
                }
            }
        }
        for picture in &guard.pictures {
            require_recipient(picture.recipient.as_deref())?;
            let current = match &picture.source {
                PictureCommentSource::Step { id } => {
                    !self.read_step_picture(chat_id, id, true)?.is_empty()
                }
                PictureCommentSource::Local { path } => self
                    .workspace()?
                    .chat_local_image_has_digest(chat_id, Path::new(path), &picture.digest)
                    .unwrap_or(false),
                PictureCommentSource::Working {
                    path,
                    revision: Some(revision),
                } => self
                    .check_file_comment_revision(chat_id, path, revision)
                    .is_ok(),
                PictureCommentSource::Working { revision: None, .. } => false,
                PictureCommentSource::Sent { id } => self.attachment_preview(chat_id, id).is_ok(),
                PictureCommentSource::Managed {
                    workspace,
                    id,
                    locator,
                } => self
                    .check_managed_comment_source(workspace, id, locator)
                    .is_ok(),
            };
            if !current {
                return Err(comment_changed(
                    "A picture comment is unavailable or changed. Replace or remove its picture, then send again.",
                ));
            }
        }
        let addressed = self
            .validate_line_comments(chat_id, &guard.lines, recipient.map(str::to_owned))
            .map_err(check_error)?;
        require_recipient(addressed.as_deref())?;
        self.check_restore_generation(generation)?;
        Ok(())
    }

    fn check_managed_comment_source(
        &self,
        workspace: &str,
        id: &str,
        locator: &str,
    ) -> Outcome<()> {
        let preview = self.workspace()?.attachment_viewer_preview(workspace, id);
        if !preview.is_ok_and(|preview| {
            matches!(
                preview.status,
                ticketd_core::PreviewStatus::Available | ticketd_core::PreviewStatus::Unsupported
            ) && preview.attachment.locator == locator
        }) {
            return Err(comment_changed(
                "The original File changed or is unavailable. Open it and add the comment again, or remove the comment.",
            ));
        }
        Ok(())
    }

    fn comment_file_receipt(
        &self,
        chat: &Chat,
        generation: u64,
        path: &str,
        revision: &str,
    ) -> Option<FilePreviewReceipt> {
        lock(&self.restore_state)
            .file_previews
            .iter()
            .rev()
            .find(|entry| {
                entry.chat_id == chat.id
                    && entry.generation == generation
                    && entry.folder == chat.execution_folder
                    && entry.requested_path == path
                    && entry.source.comment_revision() == revision
            })
            .cloned()
    }

    fn read_line_comment_file(
        &self,
        chat: &Chat,
        generation: u64,
        path: &str,
        revision: &str,
    ) -> Outcome<Option<LineCommentContent>> {
        let receipt = self.comment_file_receipt(chat, generation, path, revision);
        let content = LineCommentContent::file(
            Path::new(&chat.execution_folder),
            Path::new(path),
            receipt.as_ref().map(|entry| &entry.source),
        )?;
        self.require_current_comment_receipt(receipt)?;
        Ok(content)
    }

    pub fn check_file_comment_revision(
        &self,
        chat_id: &str,
        path: &str,
        revision: &str,
    ) -> Outcome<()> {
        let generation = lock(&self.restore_state).generation;
        let chat = self.preview_chat(chat_id, generation)?;
        let receipt = self.comment_file_receipt(&chat, generation, path, revision);
        let current = chat_file_comment_revision(
            Path::new(&chat.execution_folder),
            Path::new(path),
            receipt.as_ref().map(|entry| &entry.source),
        );
        self.require_current_comment_receipt(receipt)?;
        self.validate_preview_chat(&chat, generation)?;
        if current.ok().flatten().as_deref() != Some(revision) {
            return Err(stale(
                "The original file changed or is unavailable. Open it and add the comment again, or remove the comment.",
            ));
        }
        Ok(())
    }

    fn require_current_comment_receipt(&self, receipt: Option<FilePreviewReceipt>) -> Outcome<()> {
        // A closed or updated receipt cannot authorize delivery of an outside source.
        if let Some(receipt) = receipt
            && !lock(&self.restore_state)
                .file_previews
                .iter()
                .any(|entry| entry.id == receipt.id && entry.version == receipt.version)
        {
            return Err(stale("The file preview expired. Open the file again."));
        }
        Ok(())
    }

    pub fn preview_clicked_file(
        &self,
        chat_id: &str,
        path: &str,
        mut consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
    ) -> Outcome<Option<ChatFilePreview>> {
        let generation = lock(&self.restore_state).generation;
        let chat = self.preview_chat(chat_id, generation)?;
        let preview = preview_clicked_chat_file_with_refresh(
            Path::new(&chat.execution_folder),
            Path::new(path),
            |request| consent(request) && self.validate_preview_chat(&chat, generation).is_ok(),
        );
        self.validate_preview_chat(&chat, generation)?;
        preview
            .map_err(|error| match error {
                ticketd_core::Error::Directory(ref io)
                    if io.kind() == std::io::ErrorKind::InvalidInput =>
                {
                    ChatFailure {
                        code: "not_regular_file",
                        message: "Choose an ordinary file to preview.".into(),
                        prepared_worktree: None,
                        restart_at: None,
                    }
                }
                ticketd_core::Error::Directory(ref io)
                    if io.raw_os_error().is_some() && io.kind() != std::io::ErrorKind::NotFound =>
                {
                    failed("The file could not be opened safely.")
                }
                error => local_file_failure(path, error),
            })?
            .map(|preview| self.keep_file_preview(&chat, generation, path, preview))
            .transpose()
    }

    pub fn pick_file_preview(
        &self,
        window: &str,
        origin: String,
        choose: impl FnOnce() -> Option<std::path::PathBuf>,
        consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
    ) -> Outcome<Option<PickedFilePreview>> {
        self.pick_file_with_player(window, choose, consent, |recording| {
            RecordingListener::start(recording, origin)
        })
    }

    pub(super) fn pick_file_with_player(
        &self,
        window: &str,
        choose: impl FnOnce() -> Option<std::path::PathBuf>,
        mut consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
        start: impl FnOnce(ChatRecording) -> std::io::Result<(String, RecordingListener)>,
    ) -> Outcome<Option<PickedFilePreview>> {
        let generation = lock(&self.restore_state).generation;
        self.check_restore_generation(generation)?;
        let Some(path) = choose() else {
            return Ok(None);
        };
        self.check_restore_generation(generation)?;
        let path_display = path.to_string_lossy().into_owned();
        let Some(picked) = preview_picked_file(&path, |request| {
            consent(request) && self.check_restore_generation(generation).is_ok()
        })
        .map_err(|error| local_file_failure(&path_display, error))?
        else {
            return Ok(None);
        };
        let (mut preview, _, recording, archive) = picked.preview;

        let mut restore = lock(&self.restore_state);
        if restore.replacing || restore.generation != generation {
            return Err(failed(RESTORING_WORKSPACE));
        }
        let (recording_id, recording_url) = if let Some(recording) = recording {
            restore.recordings.retain(|entry| {
                entry.source.is_none() || entry.opened.elapsed() < RECORDING_OPEN_TIMEOUT
            });
            if restore.recordings.len() == MAX_RECORDINGS {
                return Err(failed(
                    "Close a recording tab before opening another recording.",
                ));
            }
            if let Ok((url, listener)) = start(recording) {
                let id = Uuid::new_v4();
                restore.recordings.push(RecordingPreview {
                    id,
                    chat_id: String::new(),
                    folder: String::new(),
                    opened: Instant::now(),
                    source: None,
                    original: None,
                    _listener: Some(listener),
                });
                (Some(id.simple().to_string()), Some(url))
            } else {
                preview = ChatLocalFilePreview::Unreadable {
                    reason:
                        "Could not start the recording player. Open the original in another app."
                            .into(),
                };
                (None, None)
            }
        } else {
            (None, None)
        };
        let archive_id = archive.map(|source| {
            let id = Uuid::new_v4();
            if restore.archive_previews.len() == MAX_ARCHIVE_PREVIEWS {
                restore.archive_previews.pop_front();
            }
            restore.archive_previews.push_back(ArchivePreview {
                id,
                chat_id: String::new(),
                folder: String::new(),
                source: Arc::new(source),
            });
            id.simple().to_string()
        });
        let external_id = picked.original.map(|source| {
            let id = Uuid::new_v4();
            if restore.picked_file_receipts.len() == MAX_FILE_PREVIEWS {
                restore.picked_file_receipts.pop_front();
            }
            restore.picked_file_receipts.push_back(PickedFileReceipt {
                id,
                window: window.to_owned(),
                generation,
                source,
            });
            id.simple().to_string()
        });
        Ok(Some(PickedFilePreview {
            path: path_display,
            view: ChatFilePreview {
                preview,
                refresh: None,
                recording_id,
                archive_id,
            },
            recording_url,
            external_id,
        }))
    }

    pub fn picked_file_original(
        &self,
        window: &str,
        receipt_id: &str,
        consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
    ) -> Outcome<ticketd_core::CheckedChatFile> {
        let expired = || stale("Pick the original file again.");
        let id = Uuid::parse_str(receipt_id).map_err(|_| expired())?;
        let find = |restore: &super::RestoreState| {
            if restore.replacing {
                return Err(failed(RESTORING_WORKSPACE));
            }
            restore
                .picked_file_receipts
                .iter()
                .find(|entry| {
                    entry.id == id
                        && entry.window == window
                        && entry.generation == restore.generation
                })
                .map(|entry| entry.source.clone())
                .ok_or_else(expired)
        };
        let source = find(&lock(&self.restore_state))?;
        let original = source.checked_pick(consent).ok_or_else(expired)?;
        find(&lock(&self.restore_state))?;
        Ok(original)
    }

    pub fn close_file_preview(&self, chat_id: &str, refresh_id: &str) {
        if let Ok(id) = Uuid::parse_str(refresh_id) {
            let mut restore = lock(&self.restore_state);
            if chat_id.is_empty() {
                restore.picked_file_receipts.retain(|entry| entry.id != id);
            }
            restore
                .file_previews
                .retain(|entry| entry.id != id || entry.chat_id != chat_id);
            restore
                .archive_previews
                .retain(|entry| entry.id != id || entry.chat_id != chat_id);
        }
    }

    pub fn file_preview_original(
        &self,
        chat_id: &str,
        refresh_id: &str,
    ) -> Outcome<ticketd_core::CheckedChatFile> {
        let expired = || stale("Open the original file again.");
        let id = Uuid::parse_str(refresh_id).map_err(|_| expired())?;
        let generation = lock(&self.restore_state).generation;
        let chat = self.preview_chat(chat_id, generation)?;
        let source = lock(&self.restore_state)
            .file_previews
            .iter()
            .find(|entry| {
                entry.id == id
                    && entry.chat_id == chat_id
                    && entry.generation == generation
                    && entry.folder == chat.execution_folder
            })
            .map(|entry| entry.source.clone())
            .ok_or_else(expired)?;
        let original = source.checked_original().ok_or_else(expired)?;
        self.validate_preview_chat(&chat, generation)?;
        Ok(original)
    }

    pub fn reread_file(
        &self,
        chat_id: &str,
        refresh_id: &str,
        before: Option<u64>,
        viewed_version: Option<u64>,
    ) -> Outcome<Option<ChatFilePreview>> {
        let expired = || stale("The file preview expired. Open the file again.");
        let log_changed = || ChatFailure {
            code: "log_changed",
            message: "The log changed. Open it again to read earlier lines.".into(),
            prepared_worktree: None,
            restart_at: None,
        };
        let id = Uuid::parse_str(refresh_id).map_err(|_| expired())?;
        let (generation, receipt) = {
            let restore = lock(&self.restore_state);
            if restore.replacing {
                return Err(failed(RESTORING_WORKSPACE));
            }
            let receipt = restore
                .file_previews
                .iter()
                .find(|receipt| {
                    receipt.id == id
                        && receipt.chat_id == chat_id
                        && receipt.generation == restore.generation
                })
                .ok_or_else(expired)?;
            (restore.generation, receipt.clone())
        };
        let forget = || self.close_file_preview(chat_id, refresh_id);
        let chat = self
            .preview_chat(chat_id, generation)
            .inspect_err(|_| forget())?;
        if chat.execution_folder != receipt.folder {
            forget();
            return Err(expired());
        }
        if chat.archived && before.is_none() {
            return Ok(None);
        }

        let out_of_date = viewed_version.is_some_and(|viewed| viewed != receipt.version);
        let mut source = receipt.source.clone();
        let preview = if let Some(before) = before {
            if out_of_date || (chat.archived && !source.has_archived_log_pin()) {
                return Err(log_changed());
            }
            source
                .earlier_log(before)
                .map(|page| Some(ChatLocalFilePreview::Log { page }))
        } else {
            source.refresh(out_of_date)
        };
        self.validate_preview_chat(&chat, generation)?;
        let mut restore = lock(&self.restore_state);
        if restore.replacing || restore.generation != generation {
            return Err(failed(RESTORING_WORKSPACE));
        }
        let index = restore
            .file_previews
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(expired)?;
        let entry = &mut restore.file_previews[index];
        // A late read must not overwrite a newer revision that another request delivered.
        if entry.version != receipt.version {
            return if before.is_some() {
                Err(log_changed())
            } else {
                Ok(None)
            };
        }
        match preview {
            Ok(preview) => {
                let refresh = if before.is_some() {
                    None
                } else {
                    if !entry.source.same_revision(&source) {
                        entry.version += 1;
                    }
                    entry.source = source;
                    preview
                        .as_ref()
                        .and_then(|preview| entry.fields(false, preview))
                };
                Ok(preview.map(|preview| ChatFilePreview {
                    preview,
                    refresh,
                    recording_id: None,
                    archive_id: None,
                }))
            }
            Err(ChatFileRefreshError::Changed) if before.is_some() => Err(log_changed()),
            Err(ChatFileRefreshError::Changed) => Ok(None),
            Err(error) => {
                // Paging can race with polling. Let each read report source loss itself.
                if before.is_none() {
                    restore.file_previews.remove(index);
                }
                Err(match error {
                    ChatFileRefreshError::Gone => ChatFailure {
                        code: "gone",
                        message: "The original file was removed or moved.".into(),
                        prepared_worktree: None,
                        restart_at: None,
                    },
                    ChatFileRefreshError::Replaced => ChatFailure {
                        code: "replaced",
                        message: "Another file replaced the original. Open the file again.".into(),
                        prepared_worktree: None,
                        restart_at: None,
                    },
                    ChatFileRefreshError::Changed | ChatFileRefreshError::Unavailable(_) => {
                        failed("The file could not be refreshed safely. Open the file again.")
                    }
                })
            }
        }
    }
}
