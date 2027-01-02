use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::Error;

use super::{
    ChatLocalFilePreview, ChatLogPage, ChatRecording, OpenedLocalFile, ScopedPath,
    local_preview_limit, local_unreadable, log_page, open_local, preview_local_bytes,
};

/// A checked local preview and its optional in-memory authority to reread the source.
pub type RefreshableChatFilePreview = (
    ChatLocalFilePreview,
    Option<ChatFilePreviewReceipt>,
    Option<ChatRecording>,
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
}

#[derive(Debug)]
pub enum ChatFileRefreshError {
    Gone,
    Replaced,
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
struct FileRevision {
    size: u64,
    modified: SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl FileRevision {
    fn read(file: &File) -> io::Result<Self> {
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
    fn capture(scope: &Path, path: &Path, opened: &OpenedLocalFile) -> io::Result<Self> {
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
        })
    }

    pub fn stamp(&self) -> Option<(u64, u64)> {
        Some((self.revision.size, self.revision.modified_ms()?))
    }

    /// An opaque comparison value for a saved comment, without reread authority.
    pub fn comment_revision(&self, chat_folder: &Path) -> Option<String> {
        ScopedPath::new(chat_folder, &self.path).ok()?;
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
        Some(format!("{:x}", digest.finalize()))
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

    pub fn earlier_log(&self, before: u64) -> Result<ChatLogPage, ChatFileRefreshError> {
        use ChatFileRefreshError::Unavailable;
        let changed = || Unavailable(super::invalid("The log changed. Open it again."));
        let (opened, current) = self.reopen()?;
        if current.revision != self.revision
            || !self
                .path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
        {
            return Err(changed());
        }
        let page = log_page::page(&opened, self.revision.size, before).map_err(Unavailable)?;
        if !FileRevision::read(&opened.file).is_ok_and(|revision| revision == self.revision) {
            return Err(changed());
        }
        Ok(page)
    }

    pub fn refresh(&self) -> Result<Option<(ChatLocalFilePreview, Self)>, ChatFileRefreshError> {
        use ChatFileRefreshError::Unavailable;
        let (opened, mut current) = self.reopen()?;
        let bytes = opened
            .read(local_preview_limit(&self.path))
            .map_err(Unavailable)?;
        if !current.finish(&opened.file, &bytes) {
            return Err(Unavailable(super::invalid(
                "The file changed while reading it. Open the file again.",
            )));
        }
        if current.revision == self.revision && current.digest == self.digest {
            return Ok(None);
        }
        let preview = preview_local_bytes(&self.path, bytes);
        Ok(Some((preview, current)))
    }

    fn finish(&mut self, file: &File, bytes: &[u8]) -> bool {
        if !FileRevision::read(file).is_ok_and(|revision| revision == self.revision)
            || self.revision.size != bytes.len() as u64
            || self.stamp().is_none()
        {
            return false;
        }
        // A write can preserve both size and modification time.
        self.digest = Sha256::digest(bytes).into();
        true
    }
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
            Some(recording) => (recording.preview(), None, Some(recording)),
            None => (
                local_unreadable("This recording format could not be recognized."),
                None,
                None,
            ),
        });
    }
    let receipt = refreshable
        .then(|| ChatFilePreviewReceipt::capture(scope, path, &opened).ok())
        .flatten();
    if let Some(page) = log_page::preview(path, &opened)? {
        let receipt = receipt.filter(|receipt| {
            FileRevision::read(&opened.file).is_ok_and(|revision| revision == receipt.revision)
        });
        return Ok((ChatLocalFilePreview::Log { page }, receipt, None));
    }
    let Some(bytes) = opened.read_bounded(local_preview_limit(path))? else {
        return Ok((
            local_unreadable("This file is too large to preview."),
            None,
            None,
        ));
    };
    let receipt =
        receipt.and_then(|mut receipt| receipt.finish(&opened.file, &bytes).then_some(receipt));
    Ok((preview_local_bytes(path, bytes), receipt, None))
}
