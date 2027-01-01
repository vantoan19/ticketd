use std::path::Path;

use serde::Serialize;
use ticketd_core::{
    Chat, ChatFilePreviewReceipt, ChatFileRefreshError, ChatLocalFilePreview,
    ClickedChatFileConsent, RefreshableChatFilePreview, preview_clicked_chat_file_with_refresh,
    preview_local_chat_file_with_refresh,
};
use uuid::Uuid;

use super::{
    ChatFailure, Chats, Outcome, RESTORING_WORKSPACE, failed, local_file_failure, lock, stale,
};

const MAX_FILE_PREVIEWS: usize = 128;

#[derive(Clone)]
pub(super) struct FilePreviewReceipt {
    id: Uuid,
    chat_id: String,
    generation: u64,
    folder: String,
    source: ChatFilePreviewReceipt,
}

#[derive(Debug, Serialize)]
pub struct ChatFilePreview {
    #[serde(flatten)]
    preview: ChatLocalFilePreview,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    refresh: Option<RefreshFields>,
}

#[derive(Debug, Serialize)]
struct RefreshFields {
    refresh_id: String,
    size: u64,
    modified_ms: u64,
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
        (preview, source): RefreshableChatFilePreview,
    ) -> Outcome<ChatFilePreview> {
        let mut restore = lock(&self.restore_state);
        if restore.replacing || restore.generation != generation {
            return Err(failed(RESTORING_WORKSPACE));
        }
        let refresh = source.filter(|_| !chat.archived).and_then(|source| {
            let (size, modified_ms) = source.stamp()?;
            let id = Uuid::new_v4();
            if restore.file_previews.len() == MAX_FILE_PREVIEWS {
                restore.file_previews.pop_front();
            }
            restore.file_previews.push_back(FilePreviewReceipt {
                id,
                chat_id: chat.id.clone(),
                generation,
                folder: chat.execution_folder.clone(),
                source,
            });
            Some(RefreshFields {
                refresh_id: id.simple().to_string(),
                size,
                modified_ms,
            })
        });
        Ok(ChatFilePreview { preview, refresh })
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
        self.keep_file_preview(&chat, generation, preview)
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
                    }
                }
                ticketd_core::Error::Directory(ref io)
                    if io.raw_os_error().is_some() && io.kind() != std::io::ErrorKind::NotFound =>
                {
                    failed("The file could not be opened safely.")
                }
                error => local_file_failure(path, error),
            })?
            .map(|preview| self.keep_file_preview(&chat, generation, preview))
            .transpose()
    }

    pub fn refresh_file(
        &self,
        chat_id: &str,
        refresh_id: &str,
    ) -> Outcome<Option<ChatFilePreview>> {
        self.reread_file(chat_id, refresh_id, None)
    }

    pub fn reread_file(
        &self,
        chat_id: &str,
        refresh_id: &str,
        before: Option<u64>,
    ) -> Outcome<Option<ChatFilePreview>> {
        let expired = || stale("The file preview expired. Open the file again.");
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
        let forget = || {
            lock(&self.restore_state)
                .file_previews
                .retain(|receipt| receipt.id != id);
        };
        let chat = self
            .preview_chat(chat_id, generation)
            .inspect_err(|_| forget())?;
        if chat.archived || chat.execution_folder != receipt.folder {
            forget();
            return Err(expired());
        }

        let preview = if let Some(before) = before {
            receipt
                .source
                .earlier_log(before)
                .map(|page| Some((ChatLocalFilePreview::Log { page }, receipt.source)))
        } else {
            receipt.source.refresh()
        };
        self.validate_preview_chat(&chat, generation)
            .inspect_err(|_| forget())?;
        match preview {
            Ok(Some((preview, _))) if before.is_some() => Ok(Some(ChatFilePreview {
                preview,
                refresh: None,
            })),
            Ok(Some((preview, receipt))) => self
                .keep_file_preview(&chat, generation, (preview, Some(receipt)))
                .map(Some),
            Ok(None) => Ok(None),
            Err(error) => {
                forget();
                Err(match error {
                    ChatFileRefreshError::Gone => ChatFailure {
                        code: "gone",
                        message: "The original file was removed or moved.".into(),
                        prepared_worktree: None,
                    },
                    ChatFileRefreshError::Replaced => ChatFailure {
                        code: "replaced",
                        message: "Another file replaced the original. Open the file again.".into(),
                        prepared_worktree: None,
                    },
                    ChatFileRefreshError::Unavailable(_) => {
                        failed("The file could not be refreshed safely. Open the file again.")
                    }
                })
            }
        }
    }
}
