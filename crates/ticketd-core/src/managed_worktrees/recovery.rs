//! Recreate an absent checkout without resetting its branch or adopting another folder.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    AdminIdentity, Creation, FileIdentity, ManagedWorktree, StoredWorktree, Workspace,
    WorktreeAvailability, WorktreeOwner, admin_target, error, pending, resolve_commit,
};
use crate::{Chat, Error};

mod registration;
use registration::{
    branch_is_gone, create_branch, is_outdated, prepare_registration, recovery_admin,
    restore_missing_gitfile, retire_unpublished_registration, unlock_recovery_registration,
    verify_tip,
};
pub(super) use registration::{clear_original_registration, recovery_branch};

#[derive(Deserialize, Serialize)]
pub(super) struct RestoreIntent {
    staged_path: PathBuf,
    identity: FileIdentity,
    branch: String,
    commit: String,
    nonce: Uuid,
    admin: Option<AdminIdentity>,
    /// The branch was gone, so this recovery makes it as a first start does.
    #[serde(default)]
    start: bool,
}

impl RestoreIntent {
    fn lock_reason(&self) -> String {
        format!("ticketd worktree recovery {}", self.nonce)
    }

    fn stage(
        root: &Path,
        branch: String,
        commit: String,
    ) -> Result<(Self, tempfile::TempDir), Error> {
        let stage = tempfile::Builder::new()
            .prefix(".restore-")
            .tempdir_in(root)?;
        Ok((
            Self {
                staged_path: stage.path().to_owned(),
                identity: FileIdentity::read(stage.path())?,
                branch,
                commit,
                nonce: Uuid::new_v4(),
                admin: None,
                start: false,
            },
            stage,
        ))
    }
}

impl Workspace {
    /// At startup, finish previously attempted operations on this Workspace's
    /// worktrees. Ordinary removed worktrees still wait until someone needs them.
    pub fn finish_interrupted_worktree_operations(&self) -> Result<(), Error> {
        let Some(root) = self.canonical_worktree_root()? else {
            return Ok(());
        };
        let rows = {
            let mut statement = self.connection.prepare(&format!(
                "{} WHERE ready = 1 AND (
                    json_type(creation, '$.restoring') = 'object'
                    OR json_type(creation, '$.removing_branch') = 'text'
                )",
                super::RECORDS
            ))?;
            statement
                .query_map([], StoredWorktree::read)?
                .collect::<Result<Vec<_>, _>>()?
        };
        if rows.is_empty() {
            return Ok(());
        }
        let lock = Self::worktree_creation_lock(&root)?;
        if let Err(cause) = fs2::FileExt::try_lock_exclusive(&lock) {
            if cause.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
                return Ok(());
            }
            return Err(cause.into());
        }
        for row in rows {
            let mut stored = StoredWorktree::decode(row)?;
            if stored.worktree.path.parent() != Some(&root) {
                continue;
            }
            let id = stored.worktree.id;
            let result = if stored.creation.restoring.is_some() {
                self.restore_worktree_locked(id, &root).map(|_| ())
            } else {
                self.reconcile_interrupted_removal(&mut stored)
            };
            if let Err(cause) = result {
                tracing::debug!(worktree_id = %id, error_kind = cause.kind().code(), "worktree recovery needs attention");
            }
        }
        Ok(())
    }

    /// Prepare the original folder on demand. An alternate working folder
    /// previously selected for this Chat still takes precedence.
    pub fn prepare_chat_execution_folder(&self, chat: &Chat) -> Result<(), Error> {
        let folder = Path::new(&chat.execution_folder);
        if let Some(id) = self.chat_worktree_id(&chat.id)?
            && let Some(stored) = self.stored_worktree(id)?
            && stored.matches_execution_folder(folder)
        {
            self.restore_managed_worktree(id)?;
            return Ok(());
        }
        self.restore_chat_folder(chat)
    }

    /// Restore this Workspace's recorded checkout, or report what prevents it.
    pub fn restore_managed_worktree(&self, id: Uuid) -> Result<ManagedWorktree, Error> {
        let stored = self.recovery_record(id)?;
        let root = self
            .local_usage_root(&stored)?
            .ok_or_else(|| error("the worktree belongs to a different Workspace folder"))?;
        if stored.worktree.still_at_original_folder(&stored.creation)
            && stored.creation.restoring.is_none()
            && stored.creation.removing_branch.is_none()
        {
            return Ok(stored.with_available_checkout());
        }
        let _lock = Self::lock_worktree_creation(&root)?;
        self.restore_worktree_locked(id, &root)
    }

    pub(super) fn restore_worktree_locked(
        &self,
        id: Uuid,
        root: &Path,
    ) -> Result<ManagedWorktree, Error> {
        let mut stored = self.recovery_record(id)?;
        if self.local_usage_root(&stored)?.as_deref() != Some(root) {
            return Err(error(
                "the worktree belongs to a different Workspace folder",
            ));
        }
        if stored.worktree.still_at_original_folder(&stored.creation)
            && stored.creation.restoring.is_none()
            && stored.creation.removing_branch.is_none()
        {
            return Ok(stored.with_available_checkout());
        }
        let claim = self.lock_managed_worktree_removal(id)?;
        // A Storage operation could have finished since the first read.
        stored = self.recovery_record(id)?;
        if stored.creation.cleanup_staged {
            self.finish_automatic_retirement(&mut stored, &claim)?;
        }
        if !stored
            .creation
            .repository_identity
            .matches(&stored.creation.repository)
        {
            return Err(error(
                "the original Git repository is unavailable. Restore it and try again",
            ));
        }

        // A crash can leave a finished removal without its receipt.
        if !stored.creation.cleanup_staged
            && stored
                .owner
                .as_ref()
                .is_some_and(WorktreeOwner::one_worktree)
        {
            self.finish_removal_if_absent(&mut stored)?;
        }
        self.drop_outdated_intent(&mut stored, root)?;

        if stored.creation.restoring.is_none() {
            if stored.creation.removing_branch.is_none()
                && stored.creation.removed_branch.is_none()
                && restore_missing_gitfile(&stored)?
            {
                return Ok(stored.with_available_checkout());
            }
            if stored.worktree.still_at_original_folder(&stored.creation) {
                stored.creation.removing_branch = None;
                stored.creation.removal_commit = None;
                self.save_recovery_receipt(&stored)?;
                return Ok(stored.with_available_checkout());
            }
            stored.worktree.verify(&stored.creation);
            if stored.worktree.availability == WorktreeAvailability::Moved
                && let Some(admin) = &stored.creation.admin
            {
                let target = admin_target(&admin.path)?;
                return Err(error(format!(
                    "the worktree is already checked out at {}",
                    target.parent().unwrap_or(&target).display()
                )));
            }
            require_absent(&stored.worktree.path)?;
            let removed = stored.creation.removed_branch.clone();
            let gone = match removed {
                Some(branch) if stored.can_start_again() && branch_is_gone(&stored, &branch)? => {
                    Some((branch, self.first_start_commit(&stored.creation)?))
                }
                _ => None,
            };
            let start = gone.is_some();
            let (branch, commit) = match gone {
                Some(found) => found,
                None => recovery_branch(&stored)?,
            };
            self.check_worktree_space(root)?;
            let (mut intent, stage) = RestoreIntent::stage(root, branch, commit)?;
            intent.start = start;
            stored.creation.restoring = Some(intent);
            self.save_recovery_receipt(&stored)?;
            let _ = stage.keep();
        }
        if let Some(intent) = stored
            .creation
            .restoring
            .as_ref()
            .filter(|intent| intent.start)
        {
            create_branch(&stored, intent)?;
        }
        self.reserve_after_interrupted_git_cleanup(&mut stored, root)?;
        let intent = stored
            .creation
            .restoring
            .as_ref()
            .ok_or_else(pending::incomplete)?;
        let reference = format!("refs/heads/{}", intent.branch);
        verify_tip(&stored, intent)?;
        if !intent.identity.matches(&stored.worktree.path) {
            require_absent(&stored.worktree.path)?;
            if intent.staged_path.parent() != Some(root)
                || !intent.identity.matches(&intent.staged_path)
                || fs::read_dir(&intent.staged_path)?.next().is_some()
            {
                return Err(pending::incomplete());
            }
            clear_original_registration(&stored, &claim, &reference)?;
            publish_directory(&intent.staged_path, &stored.worktree.path)?;
        }

        let checkout = &stored.worktree;
        if !intent.identity.matches(&checkout.path)
            || checkout.path.canonicalize()? != checkout.path
        {
            return Err(occupied(&checkout.path));
        }

        if intent.admin.is_none() {
            let admin = prepare_registration(&stored, intent, &reference, &claim)?;
            let intent = stored
                .creation
                .restoring
                .as_mut()
                .ok_or_else(pending::incomplete)?;
            intent.admin = Some(admin);
            self.save_recovery_receipt(&stored)?;
        }
        let intent = stored
            .creation
            .restoring
            .as_ref()
            .ok_or_else(pending::incomplete)?;
        let verify_admin = || recovery_admin(&stored, intent, &reference);
        let admin = verify_admin()?;
        unlock_recovery_registration(&stored, intent, &admin, &claim)?;
        let checkout = &stored.worktree;
        let checkout = ManagedWorktree {
            branch: intent.branch.clone(),
            ..checkout.clone()
        };
        pending::populate_verified(
            &checkout,
            &stored.creation,
            &admin,
            &intent.commit,
            stored.hooks(),
            verify_admin,
        )?;
        verify_tip(&stored, intent)?;
        let branch = intent.branch.clone();
        let identity = intent.identity.clone();
        if stored.worktree.branch != branch {
            stored
                .creation
                .requested_branch
                .get_or_insert_with(|| stored.worktree.branch.clone());
            stored.worktree.branch = branch;
        }
        stored.creation.folder_identity = identity;
        stored.creation.admin = Some(admin);
        stored.creation.removing_branch = None;
        stored.creation.removal_commit = None;
        stored.creation.removed_branch = None;
        stored.creation.removed_at = None;
        stored.creation.restoring = None;
        self.save_recovery_receipt(&stored)?;
        Ok(stored.with_available_checkout())
    }

    /// Where a first start would begin a branch now.
    fn first_start_commit(&self, creation: &Creation) -> Result<String, Error> {
        let base = self
            .worktree_branch_choices(&creation.source)?
            .map_or_else(|| creation.base_ref.clone(), |choices| choices.default_ref);
        resolve_commit(&creation.source, &base)
    }

    /// An interrupted recovery of a Ticket or Plan's checkout must not hold it to a
    /// branch that has changed since. Nothing is published until the registration
    /// is saved, so only this recovery's own empty folders are cleared.
    fn drop_outdated_intent(&self, stored: &mut StoredWorktree, root: &Path) -> Result<(), Error> {
        if !stored.can_start_again() {
            return Ok(());
        }
        let Some(intent) = &stored.creation.restoring else {
            return Ok(());
        };
        if intent.admin.is_some() || !is_outdated(stored, intent)? {
            return Ok(());
        }
        retire_unpublished_registration(stored, intent)?;
        for folder in [&stored.worktree.path, &intent.staged_path] {
            if folder.parent() == Some(root) && intent.identity.matches(folder) {
                // Refuses a folder that holds anything.
                fs::remove_dir(folder)?;
            }
        }
        stored.creation.restoring = None;
        self.save_recovery_receipt(stored)
    }

    fn reserve_after_interrupted_git_cleanup(
        &self,
        stored: &mut StoredWorktree,
        root: &Path,
    ) -> Result<(), Error> {
        let intent = stored
            .creation
            .restoring
            .as_ref()
            .ok_or_else(pending::incomplete)?;
        // Git can roll back the destination directory on an unsuccessful add.
        if intent.admin.is_some()
            || !is_absent(&intent.staged_path)?
            || !is_absent(&stored.worktree.path)?
        {
            return Ok(());
        }
        verify_tip(stored, intent)?;
        retire_unpublished_registration(stored, intent)?;
        let (mut replacement, stage) =
            RestoreIntent::stage(root, intent.branch.clone(), intent.commit.clone())?;
        replacement.start = intent.start;
        stored.creation.restoring = Some(replacement);
        self.save_recovery_receipt(stored)?;
        let _ = stage.keep();
        Ok(())
    }

    fn recovery_record(&self, id: Uuid) -> Result<StoredWorktree, Error> {
        self.stored_worktree(id)?
            .filter(|stored| stored.ready)
            .ok_or_else(|| error("the worktree has no completed checkout in this Workspace"))
    }

    fn save_recovery_receipt(&self, stored: &StoredWorktree) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE managed_worktrees SET branch = ?2, creation = ?3 WHERE id = ?1 AND ready = 1",
            params![
                stored.worktree.id.to_string(),
                stored.worktree.branch,
                serde_json::to_string(&stored.creation)?,
            ],
        )?;
        Ok(())
    }
}

impl StoredWorktree {
    pub(super) fn matches_execution_folder(&self, folder: &Path) -> bool {
        crate::projects::paths_match(&self.worktree.path, folder)
            || folder.canonicalize().as_ref().ok() == Some(&self.worktree.path)
    }

    pub(super) fn execution_folder_admissible(&self, allow_recovery: bool) -> bool {
        self.worktree.still_at_original_folder(&self.creation)
            || (allow_recovery
                && (is_absent(&self.worktree.path).unwrap_or(false)
                    || self
                        .creation
                        .restoring
                        .as_ref()
                        .is_some_and(|intent| intent.identity.matches(&self.worktree.path))))
    }

    fn with_available_checkout(mut self) -> ManagedWorktree {
        self.worktree.availability = WorktreeAvailability::Available;
        self.worktree
    }
}

fn occupied(path: &Path) -> Error {
    error(format!(
        "the worktree's place at {} is taken. Move what is there before trying again",
        path.display()
    ))
}

fn is_absent(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(cause) => Err(cause.into()),
        Ok(_) => Ok(false),
    }
}

fn require_absent(path: &Path) -> Result<(), Error> {
    if is_absent(path)? {
        Ok(())
    } else {
        Err(occupied(path))
    }
}

pub(super) fn publish_directory(staged: &Path, destination: &Path) -> Result<(), Error> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let published = rustix::fs::renameat_with(
        rustix::fs::CWD,
        staged,
        rustix::fs::CWD,
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(io::Error::from);
    // On Windows, renaming a directory cannot replace another directory or file.
    #[cfg(windows)]
    let published = fs::rename(staged, destination);
    if let Err(cause) = published {
        require_absent(destination)?;
        return Err(cause.into());
    }
    Ok(())
}
