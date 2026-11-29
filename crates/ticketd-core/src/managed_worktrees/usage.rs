//! Shared checkout use and exclusive removal, coordinated outside the checkout.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use uuid::Uuid;

use super::{FileIdentity, RECORDS, StoredWorktree, error};
use crate::{Error, Workspace};

/// Holds a shared lock for the lifetime of each admitted runtime and its children.
#[derive(Clone, Debug)]
pub struct ManagedWorktreeUse(Arc<Vec<File>>);

impl PartialEq for ManagedWorktreeUse {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ManagedWorktreeUse {}

/// Excludes startup and other removal attempts until removal is reconciled.
#[derive(Debug)]
pub struct ManagedWorktreeRemovalClaim {
    _lock: File,
}

impl Workspace {
    /// An advisory indication for review. Final removal has to claim exclusive use.
    pub fn managed_worktree_in_use(&self, id: Uuid) -> Result<bool, Error> {
        let Some(stored) = self.stored_worktree(id)? else {
            return Ok(false);
        };
        let Some(root) = self.local_usage_root(&stored)? else {
            return Ok(false);
        };
        let lock = usage_file(&root, id)?;
        Ok(!try_lock(fs2::FileExt::try_lock_exclusive(&lock))?)
    }

    /// Rechecks the checkout's identity after gaining sole access. Callers keep the
    /// returned claim through their remaining checks, Git, and reconciliation.
    pub fn claim_managed_worktree_removal(
        &self,
        id: Uuid,
    ) -> Result<ManagedWorktreeRemovalClaim, Error> {
        let stored = self
            .stored_worktree(id)?
            .ok_or_else(|| error("the worktree is no longer recorded"))?;
        let root = self
            .local_usage_root(&stored)?
            .ok_or_else(|| error("the worktree does not belong to this Workspace folder"))?;
        let lock = usage_file(&root, id)?;
        if !try_lock(fs2::FileExt::try_lock_exclusive(&lock))? {
            return Err(error(
                "a Chat or Automation is using this worktree, or removal is already in progress",
            ));
        }
        let mut worktree = stored.worktree;
        worktree.verify(&stored.creation);
        worktree.require_available()?;
        Ok(ManagedWorktreeRemovalClaim { _lock: lock })
    }

    /// Takes a shared claim for the actual working directory, including an alias
    /// or a nested repository inside a managed worktree.
    pub fn acquire_managed_worktree_use(
        &self,
        folder: &Path,
    ) -> Result<Option<ManagedWorktreeUse>, Error> {
        let mut query = self
            .connection
            .prepare(&format!("{RECORDS} WHERE ready = 1"))?;
        let records = query
            .query_map([], StoredWorktree::read)?
            .collect::<Result<Vec<_>, _>>()?;
        if records.is_empty() {
            return Ok(None);
        }
        let canonical = folder.canonicalize().ok();
        let ancestors = canonical
            .as_deref()
            .into_iter()
            .flat_map(Path::ancestors)
            .filter_map(|ancestor| FileIdentity::read(ancestor).ok())
            .collect::<Vec<_>>();
        let mut locks = Vec::new();
        for row in records {
            let mut stored = StoredWorktree::decode(row)?;
            let checkout = &stored.worktree.path;
            if !folder.starts_with(checkout)
                && !canonical
                    .as_ref()
                    .is_some_and(|path| path.starts_with(checkout))
                && !ancestors.contains(&stored.creation.folder_identity)
            {
                continue;
            }
            let Some(root) = self.local_usage_root(&stored)? else {
                continue;
            };
            let lock = usage_file(&root, stored.worktree.id)?;
            if !try_lock(fs2::FileExt::try_lock_shared(&lock))? {
                return Err(error(
                    "this worktree is being removed. Try again, or pick another folder",
                ));
            }
            stored.worktree.verify(&stored.creation);
            stored.worktree.require_available()?;
            if canonical.as_ref() != folder.canonicalize().ok().as_ref() || !folder.is_dir() {
                return Err(error(
                    "the worktree folder changed. Check it again, or pick another folder",
                ));
            }
            locks.push(lock);
        }
        Ok((!locks.is_empty()).then(|| ManagedWorktreeUse(Arc::new(locks))))
    }

    fn local_usage_root(&self, stored: &StoredWorktree) -> Result<Option<PathBuf>, Error> {
        let root = self.worktree_root_path()?;
        let root = match fs::canonicalize(root) {
            Ok(root) => root,
            Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(cause) => return Err(cause.into()),
        };
        Ok((stored.ready && stored.worktree.path.parent() == Some(&root)).then_some(root))
    }
}

fn usage_file(root: &Path, id: Uuid) -> Result<File, Error> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(format!(".use-{id}.lock")))
        .map_err(|cause| error(format!("could not open the worktree usage lock: {cause}")))
}

fn try_lock(result: io::Result<()>) -> Result<bool, Error> {
    match result {
        Ok(()) => Ok(true),
        Err(cause) if cause.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
            Ok(false)
        }
        Err(cause) => Err(error(format!("could not lock worktree use: {cause}"))),
    }
}
