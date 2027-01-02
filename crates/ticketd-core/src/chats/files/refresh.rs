use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::Error;

use super::{
    ChatArchive, ChatLocalFilePreview, ChatLogPage, ChatRecording, OpenedLocalFile, ScopedPath,
    local_preview_extension, local_preview_limit, local_unreadable, log_page, open_local,
    preview_local_bytes,
};

const LARGE_PREVIEW_BYTES: u64 = 1024 * 1024;
const LARGE_PREVIEW_AUDIT: Duration = Duration::from_secs(30);

/// A checked local preview and its optional in-memory authority to reread the source.
pub type RefreshableChatFilePreview = (
    ChatLocalFilePreview,
    Option<ChatFilePreviewReceipt>,
    Option<ChatRecording>,
    Option<ChatArchive>,
);

/// Identifies the opened file and its revision without keeping open handles.
#[derive(Clone, Debug)]
pub struct ChatFilePreviewReceipt {
    scope: PathBuf,
    path: PathBuf,
    identity: FileIdentity,
    parents: Vec<FileIdentity>,
    revision: FileRevision,
    digest: [u8; 32],
    archived_log: Option<[u8; 32]>,
    verified_at: Instant,
}

#[derive(Debug)]
pub enum ChatFileRefreshError {
    Gone,
    Replaced,
    Changed,
    Unavailable(Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileIdentity {
    #[cfg(windows)]
    id: fs_id::FileID,
    #[cfg(unix)]
    id: (u64, u64),
    // A filesystem can reuse an inode after deletion.
    created: SystemTime,
}

impl FileIdentity {
    fn read(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        #[cfg(unix)]
        let id = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        #[cfg(windows)]
        let id = fs_id::FileID::new(file)?;
        Ok(Self {
            id,
            created: metadata.created()?,
        })
    }

    fn add_to_revision(self, digest: &mut Sha256) {
        #[cfg(windows)]
        let (storage, file) = (self.id.storage_id(), self.id.internal_file_id());
        #[cfg(unix)]
        let (storage, file) = (self.id.0, u128::from(self.id.1));
        digest.update(storage.to_le_bytes());
        digest.update(file.to_le_bytes());
        add_revision_time(digest, self.created);
    }
}

fn add_revision_time(digest: &mut Sha256, time: SystemTime) {
    let (before_epoch, elapsed) = match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => (false, elapsed),
        Err(error) => (true, error.duration()),
    };
    digest.update([u8::from(before_epoch)]);
    digest.update(elapsed.as_secs().to_le_bytes());
    digest.update(elapsed.subsec_nanos().to_le_bytes());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileRevision {
    pub(super) size: u64,
    modified: SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl FileRevision {
    pub(super) fn read(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    fn modified_ms(self) -> Option<u64> {
        self.modified
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis()
            .try_into()
            .ok()
    }
}

impl ChatFilePreviewReceipt {
    pub(super) fn source_matches(&self, revision: FileRevision) -> bool {
        self.reopen()
            .is_ok_and(|(_, current)| current.revision == revision)
    }

    /// Resolve the same local file for a separate, explicit external action.
    pub fn checked_original(&self) -> Option<super::CheckedChatFile> {
        let (opened, current) = self.reopen().ok()?;
        (current.revision == self.revision).then(|| super::CheckedChatFile {
            root: self.scope.clone(),
            path: self.path.clone(),
            opened,
        })
    }

    /// The picker grant is for one preview. Ask again before protected I/O.
    pub fn checked_pick(
        &self,
        mut consent: impl FnMut(super::ClickedChatFileConsent<'_>) -> bool,
    ) -> Option<super::CheckedChatFile> {
        let (opened, direct) =
            super::open_clicked(&self.scope, &self.path, &mut consent).ok()??;
        if !direct {
            return None;
        }
        let current = Self::capture(&self.scope, &self.path, &opened).ok()?;
        (current.identity == self.identity
            && current.parents == self.parents
            && current.revision == self.revision)
            .then(|| super::CheckedChatFile {
                root: self.scope.clone(),
                path: self.path.clone(),
                opened,
            })
    }

    pub(super) fn capture(scope: &Path, path: &Path, opened: &OpenedLocalFile) -> io::Result<Self> {
        Ok(Self {
            scope: scope.to_owned(),
            path: path.to_owned(),
            identity: FileIdentity::read(&opened.file)?,
            parents: opened
                .directories
                .iter()
                .map(FileIdentity::read)
                .collect::<io::Result<_>>()?,
            revision: FileRevision::read(&opened.file)?,
            digest: [0; 32],
            archived_log: None,
            verified_at: Instant::now(),
        })
    }

    pub fn stamp(&self) -> Option<(u64, u64)> {
        Some((self.revision.size, self.revision.modified_ms()?))
    }

    pub fn same_revision(&self, other: &Self) -> bool {
        self.revision == other.revision && self.digest == other.digest
    }

    /// An opaque comparison value for a saved comment, without reread authority.
    pub fn comment_revision(&self) -> String {
        let mut digest = Sha256::new();
        digest.update(b"chat file comment revision 1");
        self.identity.add_to_revision(&mut digest);
        for parent in &self.parents {
            parent.add_to_revision(&mut digest);
        }
        digest.update(self.revision.size.to_le_bytes());
        add_revision_time(&mut digest, self.revision.modified);
        #[cfg(unix)]
        {
            digest.update(self.revision.changed.0.to_le_bytes());
            digest.update(self.revision.changed.1.to_le_bytes());
        }
        digest.update(self.digest);
        format!("{:x}", digest.finalize())
    }

    fn reopen(&self) -> Result<(OpenedLocalFile, Self), ChatFileRefreshError> {
        use ChatFileRefreshError::{Gone, Replaced, Unavailable};

        let opened = open_local(&self.scope, &self.path, false, true).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Gone
            } else {
                Unavailable(error.into())
            }
        })?;
        let current = Self::capture(&self.scope, &self.path, &opened)
            .map_err(|error| Unavailable(error.into()))?;
        if current.identity != self.identity {
            return Err(Replaced);
        }
        if current.parents != self.parents {
            return Err(Unavailable(super::invalid(
                "The file's folder changed. Open the file again.",
            )));
        }
        Ok((opened, current))
    }

    /// Bind an authorized in-folder source to bytes already supplied by its owner.
    pub fn capture_matching(folder: &Path, path: &Path, expected: &[u8]) -> Option<Self> {
        if expected.is_empty() || expected.len() as u64 > super::LOCAL_IMAGE_BYTES {
            return None;
        }
        let scoped = ScopedPath::new(folder, path).ok()?;
        let path = scoped.root.join(scoped.path);
        let opened = open_local(&scoped.root, &path, false, true).ok()?;
        let mut receipt = Self::capture(&scoped.root, &path, &opened).ok()?;
        let bytes = opened.read(expected.len() as u64).ok()?;
        (bytes == expected && receipt.finish(&opened.file, &bytes)).then_some(receipt)
    }

    /// Read the same file and byte revision. A different revision ends the grant.
    pub fn read_unchanged(&self) -> Option<Vec<u8>> {
        self.read_unchanged_checked().ok()
    }

    /// Check the live receipt and report why its verified file cannot be read.
    pub fn read_unchanged_checked(&self) -> Result<Vec<u8>, ChatFileRefreshError> {
        use ChatFileRefreshError::{Changed, Unavailable};
        let (opened, mut current) = self.reopen()?;
        if current.revision != self.revision {
            return Err(Changed);
        }
        let bytes = opened
            .read(self.revision.size)
            .map_err(|error| Unavailable(error.into()))?;
        (current.finish(&opened.file, &bytes) && current.digest == self.digest)
            .then_some(bytes)
            .ok_or(Changed)
    }

    /// Only archived logs lack a live refresh and need to pin even the unread pages.
    pub fn pin_archived_log(&mut self, page: &ChatLogPage) -> Result<(), ChatFileRefreshError> {
        let (opened, current) = self.reopen()?;
        if current.revision != self.revision {
            return Err(ChatFileRefreshError::Changed);
        }
        self.archived_log = Some(self.log_digest(&opened.file, page)?);
        Ok(())
    }

    pub fn has_archived_log_pin(&self) -> bool {
        self.archived_log.is_some()
    }

    fn log_digest(
        &self,
        mut file: &File,
        page: &ChatLogPage,
    ) -> Result<[u8; 32], ChatFileRefreshError> {
        use ChatFileRefreshError::{Changed, Unavailable};
        use std::io::{Read, Seek};
        let unavailable = |error: io::Error| Unavailable(error.into());
        file.rewind().map_err(unavailable)?;
        let mut hash = Sha256::new();
        // Verify the displayed range in the same pass that pins the whole log.
        let start = io::copy(&mut file.take(page.start), &mut hash).map_err(unavailable)?;
        if start != page.start {
            return Err(Changed);
        }
        let mut buffer = [0; 8192];
        for chunk in page.text.as_bytes().chunks(buffer.len()) {
            let read = &mut buffer[..chunk.len()];
            file.read_exact(read).map_err(unavailable)?;
            if read != chunk {
                return Err(Changed);
            }
            hash.update(chunk);
        }
        let end = start + page.text.len() as u64;
        let remaining = self.revision.size.saturating_sub(end);
        let rest = io::copy(&mut file.take(remaining.saturating_add(1)), &mut hash)
            .map_err(unavailable)?;
        if end + rest != self.revision.size || FileRevision::read(file).ok() != Some(self.revision)
        {
            return Err(Changed);
        }
        Ok(hash.finalize().into())
    }

    pub fn earlier_log(&self, before: u64) -> Result<ChatLogPage, ChatFileRefreshError> {
        use ChatFileRefreshError::{Changed, Unavailable};
        let (opened, current) = self.reopen()?;
        if !self
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
        {
            return Err(Unavailable(super::invalid(
                "That part of the log is unavailable.",
            )));
        }
        if current.revision != self.revision {
            return Err(Changed);
        }
        let page = log_page::page(&opened, self.revision.size, before).map_err(Unavailable)?;
        if let Some(pin) = self.archived_log {
            if self.log_digest(&opened.file, &page)? != pin {
                return Err(Changed);
            }
        } else if FileRevision::read(&opened.file).ok() != Some(self.revision) {
            return Err(Changed);
        }
        Ok(page)
    }

    pub fn refresh(
        &mut self,
        force: bool,
    ) -> Result<Option<ChatLocalFilePreview>, ChatFileRefreshError> {
        use ChatFileRefreshError::Unavailable;
        let (opened, mut current) = self.reopen()?;
        // Equal metadata does not always mean equal bytes. Audit large previews less often.
        if !force
            && current.revision == self.revision
            && self.revision.size > LARGE_PREVIEW_BYTES
            && self.verified_at.elapsed() < LARGE_PREVIEW_AUDIT
        {
            return Ok(None);
        }
        let interrupted = || {
            Unavailable(super::invalid(
                "The file changed while reading it. Open the file again.",
            ))
        };
        let preview = if let Some(mut page) =
            log_page::preview(&self.path, &opened).map_err(Unavailable)?
        {
            // With no overlap in the window, check the previous tail before keeping the reader's place.
            let end = self.revision.size;
            if end > 0
                && page.start >= end
                && let Ok(previous) = log_page::page(&opened, page.total_bytes, end)
                && Sha256::digest(previous.text.as_bytes())[..] == self.digest
            {
                page.continued_from = Some(end);
            }
            if !current.finish_log(&opened.file, &page) {
                return Err(ChatFileRefreshError::Changed);
            }
            (force || !self.same_revision(&current)).then_some(ChatLocalFilePreview::Log { page })
        } else {
            let bytes = opened
                .read(local_preview_limit(&self.path))
                .map_err(Unavailable)?;
            if !current.finish(&opened.file, &bytes) {
                return Err(interrupted());
            }
            (force || !self.same_revision(&current)).then(|| preview_local_bytes(&self.path, bytes))
        };
        *self = current;
        Ok(preview)
    }

    fn finish(&mut self, file: &File, bytes: &[u8]) -> bool {
        self.finish_digest(file, bytes.len() as u64, bytes)
    }

    fn finish_log(&mut self, file: &File, page: &ChatLogPage) -> bool {
        self.finish_digest(file, page.total_bytes, page.text.as_bytes())
    }

    fn finish_digest(&mut self, file: &File, size: u64, bytes: &[u8]) -> bool {
        if !FileRevision::read(file).is_ok_and(|revision| revision == self.revision)
            || self.revision.size != size
            || self.stamp().is_none()
        {
            return false;
        }
        self.digest = Sha256::digest(bytes).into();
        true
    }
}

pub(super) fn read_comment_file(
    folder: &Path,
    path: &Path,
    receipt: Option<&ChatFilePreviewReceipt>,
) -> Result<Option<(ChatFilePreviewReceipt, Vec<u8>)>, Error> {
    let (source, bytes) = if let Some(receipt) = receipt {
        let Some(bytes) = receipt.read_unchanged() else {
            return Ok(None);
        };
        (receipt.clone(), bytes)
    } else {
        let scoped = ScopedPath::new(folder, path)?;
        let path = scoped.root.join(scoped.path);
        let opened = open_local(&scoped.root, &path, false, true)?;
        let mut source = ChatFilePreviewReceipt::capture(&scoped.root, &path, &opened)?;
        let Some(bytes) = opened.read_bounded(local_preview_limit(&path))? else {
            return Ok(None);
        };
        if !source.finish(&opened.file, &bytes) {
            return Ok(None);
        }
        (source, bytes)
    };
    Ok(Some((source, bytes)))
}

pub(in crate::chats) fn read_line_comment_file(
    folder: &Path,
    path: &Path,
    receipt: Option<&ChatFilePreviewReceipt>,
) -> Result<Option<(String, String)>, Error> {
    let Some((source, bytes)) = read_comment_file(folder, path, receipt)? else {
        return Ok(None);
    };
    Ok(match preview_local_bytes(&source.path, bytes) {
        ChatLocalFilePreview::Text { text }
        | ChatLocalFilePreview::Html { text }
        | ChatLocalFilePreview::Csv { text } => Some((source.comment_revision(), text)),
        _ => None,
    })
}

pub fn preview_local_chat_file_with_refresh(
    folder: &Path,
    path: &Path,
) -> Result<RefreshableChatFilePreview, Error> {
    let scoped = ScopedPath::new(folder, path)?;
    let path = scoped.root.join(scoped.path);
    let opened = open_local(&scoped.root, &path, false, true)?;
    preview_with_refresh(&scoped.root, &path, opened, true)
}

pub(super) fn preview_with_refresh(
    scope: &Path,
    path: &Path,
    opened: OpenedLocalFile,
    refreshable: bool,
) -> Result<RefreshableChatFilePreview, Error> {
    if ChatRecording::recognizes(path) {
        return Ok(match ChatRecording::probe(&opened)? {
            Some(mut recording) => {
                if refreshable {
                    recording.original = Some(std::sync::Arc::new(super::CheckedChatFile {
                        root: scope.to_owned(),
                        path: path.to_owned(),
                        opened,
                    }));
                }
                (recording.preview(), None, Some(recording), None)
            }
            None => (
                local_unreadable("This recording format could not be recognized."),
                None,
                None,
                None,
            ),
        });
    }
    let receipt = refreshable
        .then(|| ChatFilePreviewReceipt::capture(scope, path, &opened).ok())
        .flatten();
    if local_preview_extension(path) == "zip" {
        return Ok(match ChatArchive::open(opened, receipt) {
            Ok(archive) => (archive.preview(), None, None, Some(archive)),
            Err(reason) => (local_unreadable(&reason), None, None, None),
        });
    }
    if let Some(page) = log_page::preview(path, &opened)? {
        let receipt = receipt
            .and_then(|mut receipt| receipt.finish_log(&opened.file, &page).then_some(receipt));
        return Ok((ChatLocalFilePreview::Log { page }, receipt, None, None));
    }
    let Some(bytes) = opened.read_bounded(local_preview_limit(path))? else {
        return Ok((
            local_unreadable("This file is too large to preview."),
            None,
            None,
            None,
        ));
    };
    let receipt =
        receipt.and_then(|mut receipt| receipt.finish(&opened.file, &bytes).then_some(receipt));
    Ok((preview_local_bytes(path, bytes), receipt, None, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_working_preview_audits_unchanged_metadata_on_a_bounded_cadence() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("report.html");
        let html = |marker: &str| {
            format!(
                "<html><p>{marker}</p>{}</html>",
                "x".repeat(LARGE_PREVIEW_BYTES as usize)
            )
        };
        std::fs::write(&path, html("before")).unwrap();
        let (_, receipt, _, _) =
            preview_local_chat_file_with_refresh(folder.path(), &path).unwrap();
        let mut receipt = receipt.unwrap();
        std::fs::write(&path, html("after!")).unwrap();
        // Model a filesystem that reports the same revision metadata for both writes.
        receipt.revision = receipt.reopen().unwrap().1.revision;
        assert!(receipt.refresh(false).unwrap().is_none());
        receipt.verified_at -= LARGE_PREVIEW_AUDIT;
        assert!(receipt.refresh(false).unwrap().is_some());
        assert!(receipt.refresh(false).unwrap().is_none());
        std::fs::remove_file(path).unwrap();
        assert!(matches!(
            receipt.refresh(false),
            Err(ChatFileRefreshError::Gone)
        ));
    }
}
