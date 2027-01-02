use std::path::{Path, PathBuf};

use rusqlite::params;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Inspection, StorageDepth, StorageEntryReview, StorageFreed, StorageItem};
use crate::{
    Chat, Error, Workspace, WorktreeRemovalBlocker,
    managed_worktrees::FileIdentity,
    worktree_storage::boundary::{self, BareRepositories, Entry},
};

pub(crate) fn scratch_id(root: &Path, child: &Path) -> Option<Uuid> {
    if child.parent()? != root {
        return None;
    }
    let name = child.file_name()?.to_str()?;
    let id = Uuid::parse_str(name).ok()?;
    (name == id.to_string()).then_some(id)
}

struct Folder {
    saved_path: PathBuf,
    root: PathBuf,
    name: String,
    identity: FileIdentity,
}

impl Folder {
    fn path(&self) -> PathBuf {
        self.root.join(&self.name)
    }

    fn unchanged(&self) -> bool {
        self.identity.matches(&self.path())
            && FileIdentity::read(&self.saved_path).as_ref().ok() == Some(&self.identity)
    }

    fn scan(&self, fingerprint: bool) -> Result<(u64, Option<String>), WorktreeRemovalBlocker> {
        use WorktreeRemovalBlocker::{FilesystemBoundary, UnsupportedSubmodule, Unverified};
        let path = self.path();
        let mut total = 0u64;
        let mut paths = Vec::new();
        let mut blocker = None;
        let mut bare = BareRepositories::default();
        boundary::walk(
            &path,
            |path| !path.ancestors().skip(1).any(is_git_entry),
            |_| fingerprint,
            |path, entry| {
                if is_git_entry(path) {
                    blocker = Some(UnsupportedSubmodule);
                    return;
                }
                bare.see(path, &entry);
                let mut digest = Sha256::new();
                match entry {
                    Entry::Directory => digest.update(b"directory"),
                    Entry::Link(target) => {
                        digest.update(b"link");
                        digest.update(target.as_os_str().as_encoded_bytes());
                    }
                    #[cfg(windows)]
                    Entry::Junction(target) => {
                        digest.update(b"junction");
                        digest.update(target.as_os_str().as_encoded_bytes());
                    }
                    Entry::File {
                        bytes,
                        modified,
                        contents,
                    } => {
                        total = total.saturating_add(bytes);
                        digest.update(b"file");
                        if let Some((seconds, nanos)) = modified {
                            digest.update(seconds.to_le_bytes());
                            digest.update(nanos.to_le_bytes());
                        }
                        if let Some(contents) = contents {
                            digest.update(contents);
                        }
                    }
                    _ => {
                        blocker = Some(FilesystemBoundary);
                        return;
                    }
                }
                if fingerprint {
                    paths.push((path.to_owned(), digest.finalize()));
                }
            },
        )
        .map_err(|_| FilesystemBoundary)?;
        if let Some(blocker) = blocker {
            return Err(blocker);
        }
        if bare.found() {
            return Err(UnsupportedSubmodule);
        }
        if !self.unchanged() {
            return Err(Unverified);
        }
        let fingerprint = if fingerprint {
            paths.sort_unstable_by(|(first, _), (second, _)| first.cmp(second));
            let mut digest = Sha256::new();
            digest.update(self.saved_path.as_os_str().as_encoded_bytes());
            digest.update([0]);
            digest.update(serde_json::to_vec(&self.identity).map_err(|_| Unverified)?);
            for (path, hash) in paths {
                digest.update(path.as_os_str().as_encoded_bytes());
                digest.update([0]);
                digest.update(hash);
            }
            Some(format!("{:x}", digest.finalize()))
        } else {
            None
        };
        Ok((total, fingerprint))
    }
}

fn is_git_entry(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
}

impl Workspace {
    /// The scratch root is also used for Harness discovery. Only registered
    /// per-Chat children may appear in Storage.
    pub fn managed_chat_folders(&self) -> Result<PathBuf, Error> {
        let mut root = self.file_path()?.into_os_string();
        root.push(".chats");
        // Keep the Workspace spelling for new Chat folders, including the
        // Windows verbatim prefix when the opened Workspace uses it.
        Ok(PathBuf::from(root))
    }

    fn chat_storage_folder(
        &self,
        id: Uuid,
    ) -> Result<Result<Folder, WorktreeRemovalBlocker>, Error> {
        use WorktreeRemovalBlocker::{FilesystemBoundary, Missing, Unverified};
        let root = self.managed_chat_folders()?;
        let name = id.to_string();
        let saved_path = root.join(&name);
        if !self.is_managed_scratch_folder(&saved_path)? {
            return Ok(Err(Unverified));
        }
        match FileIdentity::read(&root).and_then(|_| root.canonicalize()) {
            Ok(canonical) => {
                let child = canonical.join(&name);
                let identity = match FileIdentity::read(&child) {
                    Ok(identity) => identity,
                    Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(Err(Missing));
                    }
                    Err(_) => return Ok(Err(Unverified)),
                };
                if !boundary::is_on_parent_mount(&canonical).unwrap_or(false)
                    || !boundary::is_on_parent_mount(&child).unwrap_or(false)
                {
                    return Ok(Err(FilesystemBoundary));
                }
                Ok(Ok(Folder {
                    saved_path,
                    root: canonical,
                    name,
                    identity,
                }))
            }
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(Err(Missing)),
            Err(_) => Ok(Err(Unverified)),
        }
    }

    pub(crate) fn is_managed_scratch_folder(&self, path: &Path) -> Result<bool, Error> {
        let Some(path) = path.to_str() else {
            return Ok(false);
        };
        let aliases = crate::projects::stored_path_variants(path);
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM chats WHERE execution_folder IN (?1, ?2) AND folder_managed != 0)",
            params![&aliases[0], aliases.get(1)],
            |row| row.get(0),
        )?)
    }

    /// Whether the Chat's folder is one ticketd made itself that is no longer there,
    /// so it can be made again: this Workspace's own root, the Chat's own folder,
    /// and nothing, not even a link, in its place. A chosen folder is never made.
    pub(crate) fn chat_folder_can_return(&self, chat: &Chat) -> Result<bool, Error> {
        let folder = Path::new(&chat.execution_folder);
        let root = self.managed_chat_folders()?;
        let absent = |cause: std::io::Error| cause.kind() == std::io::ErrorKind::NotFound;
        Ok(chat.folder_managed
            && folder.parent().is_some_and(|parent| {
                crate::projects::paths_match(parent, &root) && scratch_id(parent, folder).is_some()
            })
            && std::fs::symlink_metadata(folder).is_err_and(absent)
            && FileIdentity::read(&root).map_or_else(absent, |_| true)
            && self.is_managed_scratch_folder(folder)?)
    }

    /// Makes an empty Chat folder again after the tidy or "Free up space" removed it.
    pub(crate) fn restore_chat_folder(&self, chat: &Chat) -> Result<(), Error> {
        if !self.chat_folder_can_return(chat)? {
            return Ok(());
        }
        let folder = Path::new(&chat.execution_folder);
        std::fs::create_dir_all(self.managed_chat_folders()?)?;
        match std::fs::create_dir(folder) {
            Err(cause) if cause.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(cause.into());
            }
            _ => {}
        }
        // A folder recorded as removed is never measured again.
        if let Some(name) = folder.file_name().and_then(|name| name.to_str()) {
            self.connection.execute(
                "DELETE FROM disk_storage_measurements WHERE kind = 'chat_folder' AND id = ?1",
                [name],
            )?;
        }
        Ok(())
    }

    fn scratch_has_active_chat(&self, folder: &Folder) -> Result<bool, Error> {
        let saved = folder
            .saved_path
            .to_str()
            .map(crate::projects::stored_path_variants);
        let canonical = folder.path();
        let canonical = canonical
            .to_str()
            .map(crate::projects::stored_path_variants);
        let saved = saved.as_deref().unwrap_or_default();
        let canonical = canonical.as_deref().unwrap_or_default();
        Ok(self.connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM chats c JOIN chat_turns t ON t.chat_id = c.id
                  WHERE c.execution_folder IN (?1, ?2, ?3, ?4) AND t.state = 'active'
            )",
            params![
                saved.first(),
                saved.get(1),
                canonical.first(),
                canonical.get(1)
            ],
            |row| row.get(0),
        )?)
    }

    pub(super) fn chat_storage_path(&self, id: Uuid) -> Result<Option<PathBuf>, Error> {
        Ok(self
            .chat_storage_folder(id)?
            .ok()
            .map(|folder| folder.path()))
    }

    pub(super) fn inspect_chat_storage(&self, id: Uuid) -> Result<Option<Inspection>, Error> {
        let folder = match self.chat_storage_folder(id)? {
            Ok(folder) => folder,
            Err(WorktreeRemovalBlocker::Unverified) => {
                return Ok(Some(Inspection::blocked(
                    None,
                    WorktreeRemovalBlocker::Unverified,
                )));
            }
            Err(blocker) => return Ok(Some(Inspection::blocked(None, blocker))),
        };
        match folder.scan(false) {
            Ok((bytes, _))
                if self.scratch_has_active_chat(&folder)?
                    || self.scratch_folder_in_use(&folder.root, id)? =>
            {
                Ok(Some(Inspection::blocked(
                    Some(bytes),
                    WorktreeRemovalBlocker::ActiveUse,
                )))
            }
            Ok((bytes, _)) => Ok(Some(Inspection {
                bytes: Some(bytes),
                last_file_edit: None,
                reclaimable_bytes: bytes,
                blocker: None,
            })),
            Err(blocker) => Ok(Some(Inspection::blocked(None, blocker))),
        }
    }

    pub(super) fn review_chat_storage(
        &self,
        id: Uuid,
        depth: StorageDepth,
    ) -> Result<StorageEntryReview, Error> {
        let mut review = StorageEntryReview::new(StorageItem::ChatFolder(id));
        if depth == StorageDepth::BuildFiles {
            review.blocker = Some(WorktreeRemovalBlocker::NoBuildFiles);
            return Ok(review);
        }
        match self.chat_storage_folder(id)? {
            Ok(folder)
                if self.scratch_has_active_chat(&folder)?
                    || self.scratch_folder_in_use(&folder.root, id)? =>
            {
                review.blocker = Some(WorktreeRemovalBlocker::ActiveUse);
            }
            Ok(folder) => match folder.scan(true) {
                Ok((bytes, fingerprint)) => {
                    review.removal_depth = Some(StorageDepth::Everything);
                    review.bytes = Some(bytes);
                    review.fingerprint = fingerprint;
                }
                Err(blocker) => review.blocker = Some(blocker),
            },
            Err(blocker) => review.blocker = Some(blocker),
        }
        Ok(review)
    }

    /// The cleanup may remove a trusted scratch folder only with an atomic
    /// empty-directory removal. A zero-byte file or an empty child still stays.
    pub(super) fn tidy_empty_chat_folder(&mut self, id: Uuid) -> Result<(), Error> {
        let Ok(folder) = self.chat_storage_folder(id)? else {
            return Ok(());
        };
        if std::fs::read_dir(folder.path())?.next().is_some() {
            return Ok(());
        }
        let review = self.review_chat_storage(id, StorageDepth::Everything)?;
        if review.fingerprint.is_none() {
            return Ok(());
        }
        let Ok(_claim) = self.claim_storage_folder_removal(&folder.root, id) else {
            return Ok(());
        };
        if self.scratch_has_active_chat(&folder)?
            || !folder.unchanged()
            || !self.is_managed_scratch_folder(&folder.saved_path)?
        {
            return Ok(());
        }
        match std::fs::remove_dir(folder.path()) {
            Ok(()) => self.save_storage_inspection(
                StorageItem::ChatFolder(id),
                Inspection::blocked(None, WorktreeRemovalBlocker::Removed),
            ),
            Err(cause)
                if cause.kind() == std::io::ErrorKind::DirectoryNotEmpty
                    || cause.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(())
            }
            Err(cause) => Err(cause.into()),
        }
    }

    pub(super) fn free_chat_storage(
        &self,
        id: Uuid,
        depth: StorageDepth,
        fingerprint: &str,
    ) -> Result<StorageFreed, Error> {
        let item = StorageItem::ChatFolder(id);
        if depth != StorageDepth::Everything {
            return Ok(StorageFreed::ReviewAgain { item });
        }
        let folder = match self.chat_storage_folder(id)? {
            Ok(folder) => folder,
            Err(blocker) => return Ok(StorageFreed::Stayed { item, blocker }),
        };
        let Ok(_claim) = self.claim_storage_folder_removal(&folder.root, id) else {
            return Ok(StorageFreed::Stayed {
                item,
                blocker: WorktreeRemovalBlocker::ActiveUse,
            });
        };
        let (bytes, fresh) = match folder.scan(true) {
            Ok(scan) => scan,
            Err(blocker) => return Ok(StorageFreed::Stayed { item, blocker }),
        };
        if self.scratch_has_active_chat(&folder)? {
            return Ok(StorageFreed::Stayed {
                item,
                blocker: WorktreeRemovalBlocker::ActiveUse,
            });
        }
        if fresh.as_deref() != Some(fingerprint)
            || !self.is_managed_scratch_folder(&folder.saved_path)?
            || !folder.unchanged()
        {
            return Ok(StorageFreed::ReviewAgain { item });
        }
        boundary::remove_tree(&folder.root, Path::new(&folder.name))?;
        self.save_storage_inspection(
            item,
            Inspection::blocked(None, WorktreeRemovalBlocker::Removed),
        )?;
        Ok(StorageFreed::Freed { item, bytes })
    }
}
