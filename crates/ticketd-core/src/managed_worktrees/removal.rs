//! A fresh review authorizes removal of one verified, idle checkout.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Creation, ManagedWorktreeRemovalClaim, StoredWorktree, WorktreeAvailability, checked_git,
    error,
    recovery::{clear_original_registration, publish_directory, recovery_branch},
    resolve_commit,
};
use crate::{
    Error, Workspace,
    disk_storage::{
        CleanupEligibility, Inspection, StorageDepth, StorageEntryReview, StorageFreed, StorageItem,
    },
    git::{Hooks, command},
    worktree_storage::{
        self,
        boundary::{self, BareRepositories, Entry},
    },
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeRemovalBlocker {
    ActiveUse,
    LocalChanges,
    Unverified,
    Missing,
    Moved,
    Removed,
    PartialRemoval,
    DetachedHead,
    GitLocked,
    GitOperation,
    UnsupportedSubmodule,
    HiddenIndexChanges,
    FilesystemBoundary,
    GitUnavailable,
    IgnoredFiles,
    NoBuildFiles,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct WorktreeRemovalPreview {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub size_bytes: Option<u64>,
    pub clean: Option<bool>,
    pub ignored_paths: Vec<String>,
    pub related_chats: Vec<String>,
    pub blocker: Option<WorktreeRemovalBlocker>,
    pub review: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorktreeRemovalOutcome {
    Removed { branch: String },
    ReviewAgain,
    GitRefused { details: String },
    PartialRemoval { details: String },
}

impl Workspace {
    /// Advisory usage is checked outside the exclusive removal claim.
    pub fn preview_managed_worktree_removal(
        &self,
        id: Uuid,
    ) -> Result<WorktreeRemovalPreview, Error> {
        self.preview_managed_worktree_removal_excluding_terminals(id, &[])
    }

    /// Advisory preview that ignores only the caller's known running terminal
    /// markers when deciding whether `ActiveUse` blocks removal. Any unrelated
    /// active claim (such as a Chat harness, Automation, external process, or
    /// unowned terminal marker) still produces `WorktreeRemovalBlocker::ActiveUse`.
    pub fn preview_managed_worktree_removal_excluding_terminals(
        &self,
        id: Uuid,
        owned_terminal_markers: &[Uuid],
    ) -> Result<WorktreeRemovalPreview, Error> {
        let mut stored = self.removal_record(id)?;
        self.reconcile_interrupted_removal(&mut stored)?;
        let (mut preview, git_review) = self.inspect_removal(&stored)?;
        if let Some(git_review) = git_review {
            match git_review.fingerprint(&stored) {
                Ok(scan) => {
                    preview.size_bytes = Some(scan.bytes);
                    preview.review = Some(scan.fingerprint);
                }
                Err(blocker) => preview.blocker = Some(blocker),
            }
        }
        if preview.blocker.is_none() {
            match self.managed_worktree_unrelated_use(id, owned_terminal_markers) {
                Ok(false) => {}
                Ok(true) => preview.blocker = Some(WorktreeRemovalBlocker::ActiveUse),
                Err(_) => preview.blocker = Some(WorktreeRemovalBlocker::Unverified),
            }
        }
        if preview.blocker.is_some() {
            preview.review = None;
        }
        let mut related = self.connection.prepare(
            "SELECT chats.title FROM chats
             LEFT JOIN chat_worktrees ON chat_worktrees.chat_id = chats.id
             WHERE chats.trashed = 0 AND chats.automation_run_id IS NULL
               AND (chat_worktrees.worktree_id = ?1 OR chats.execution_folder = ?2)
             ORDER BY chats.archived, chats.created_at DESC, chats.id LIMIT 5",
        )?;
        preview.related_chats = related
            .query_map(
                params![id.to_string(), super::path_text(&preview.path)?],
                |row| {
                    Ok(row
                        .get::<_, Option<String>>(0)?
                        .unwrap_or_else(|| "Untitled Chat".into()))
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(preview)
    }

    /// A reviewed checkout may be removed only while startup and other removal
    /// attempts are excluded. The claim remains held until Git and the receipt agree.
    pub fn remove_managed_worktree(
        &mut self,
        id: Uuid,
        review: &str,
        acknowledge_ignored: bool,
    ) -> Result<WorktreeRemovalOutcome, Error> {
        self.remove_reviewed_worktree(id, review, acknowledge_ignored, false, None)
    }

    fn remove_reviewed_worktree(
        &self,
        id: Uuid,
        review: &str,
        acknowledge_ignored: bool,
        storage: bool,
        cleanup: Option<&CleanupEligibility>,
    ) -> Result<WorktreeRemovalOutcome, Error> {
        let Ok(claim) = self.lock_managed_worktree_removal(id) else {
            return Ok(self
                .removal_record(id)?
                .creation
                .removed_branch
                .map_or(WorktreeRemovalOutcome::ReviewAgain, |branch| {
                    WorktreeRemovalOutcome::Removed { branch }
                }));
        };
        let mut stored = self.removal_record(id)?;
        if let Some(branch) = stored.creation.removed_branch.clone() {
            return Ok(WorktreeRemovalOutcome::Removed { branch });
        }
        let finished = if stored.creation.cleanup_staged {
            self.finish_automatic_retirement(&mut stored, &claim)?
        } else {
            self.finish_removal_if_absent(&mut stored)?
        };
        if let Some(branch) = finished {
            return Ok(WorktreeRemovalOutcome::Removed { branch });
        }
        let (preview, git_review) =
            self.inspect_removal_for(&stored, storage.then_some(StorageDepth::Everything))?;
        if preview.blocker == Some(WorktreeRemovalBlocker::PartialRemoval) {
            return Ok(WorktreeRemovalOutcome::PartialRemoval {
                details: String::new(),
            });
        }
        let Some(git_review) = git_review else {
            return Ok(WorktreeRemovalOutcome::ReviewAgain);
        };
        if let Some(eligibility) = cleanup {
            return self.retire_reviewed_worktree(
                &mut stored,
                &claim,
                &git_review,
                review,
                eligibility,
            );
        }
        // Save intent before Git can remove the checkout or its administration data.
        let prior_intent = std::mem::replace(&mut stored.creation.removing_branch, preview.branch);
        let prior_commit = std::mem::replace(&mut stored.creation.removal_commit, preview.commit);
        self.save_removal_receipt(&stored)?;
        let git_process = claim.prepare_child()?;

        // Git's own safety check excludes ignored files. Check reviewed file data
        // and the attached branch after saving intent, with the usage claim held.
        let directories = if storage {
            worktree_review(&stored, &git_review, StorageDepth::Everything)
                .ok()
                .filter(|(fresh, _)| {
                    fresh.removal_depth == Some(StorageDepth::Everything)
                        && fresh.fingerprint.as_deref() == Some(review)
                })
                .map(|(_, directories)| directories)
        } else {
            git_review
                .fingerprint(&stored)
                .is_ok_and(|scan| scan.fingerprint == review)
                .then(Vec::new)
        };
        if directories.is_none() || (!git_review.ignored.is_empty() && !acknowledge_ignored) {
            git_process.confirm_exit();
            stored.creation.removing_branch = prior_intent;
            stored.creation.removal_commit = prior_commit;
            self.save_removal_receipt(&stored)?;
            if directories.is_none() {
                return Ok(WorktreeRemovalOutcome::ReviewAgain);
            }
            return Err(error(
                "acknowledge the ignored files before removing this worktree",
            ));
        }
        // Git checks for unsaved tracked and untracked work. Strip the reviewed
        // build directories with the filesystem boundary before Git removes the
        // checkout so Git never has to traverse ignored junctions.
        if storage {
            for directory in directories.unwrap_or_default() {
                if let Err(cause) = boundary::remove_tree(&stored.worktree.path, &directory) {
                    git_process.confirm_exit();
                    stored.creation.removing_branch = prior_intent;
                    stored.creation.removal_commit = prior_commit;
                    self.save_removal_receipt(&stored)?;
                    return Err(cause.into());
                }
            }
            if !matches!(
                self.inspect_removal(&stored),
                Ok((_, Some(ref git))) if git.ignored.is_empty()
            ) {
                git_process.confirm_exit();
                stored.creation.removing_branch = prior_intent;
                stored.creation.removal_commit = prior_commit;
                self.save_removal_receipt(&stored)?;
                return Ok(WorktreeRemovalOutcome::ReviewAgain);
            }
        }
        let launched = repo_git(&stored.creation).and_then(|mut git| {
            git.args(["-c", "status.showUntrackedFiles=all"])
                .args(["worktree", "remove", "--"])
                .arg(crate::restore::reported_path(stored.worktree.path.clone()))
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
        });
        let child = match launched {
            Ok(child) => child,
            Err(cause) => {
                git_process.confirm_exit();
                stored.creation.removing_branch = prior_intent;
                stored.creation.removal_commit = prior_commit;
                self.save_removal_receipt(&stored)?;
                return Err(error(format!(
                    "could not run Git to remove the worktree: {cause}"
                )));
            }
        };
        // The reservation still protects the checkout if publication fails.
        // Wait for ordinary Git to finish so an interrupted deletion can be reconciled.
        let _ = git_process.record_pid(child.id());
        let result = child.wait_with_output().map_err(|cause| {
            error(format!(
                "could not confirm Git finished removing the worktree: {cause}"
            ))
        })?;
        git_process.confirm_exit();
        if let Some(branch) = self.finish_removal_if_absent(&mut stored)? {
            return Ok(WorktreeRemovalOutcome::Removed { branch });
        }
        if self.removal_leftover(&stored)? {
            return Ok(WorktreeRemovalOutcome::PartialRemoval {
                details: String::from_utf8_lossy(&result.stderr).trim().to_owned(),
            });
        }
        if !result.status.success() {
            if stored.worktree.availability(&stored.creation) == WorktreeAvailability::Available {
                stored.creation.removing_branch = None;
                stored.creation.removal_commit = None;
                self.save_removal_receipt(&stored)?;
            }
            return Ok(WorktreeRemovalOutcome::GitRefused {
                details: String::from_utf8_lossy(&result.stderr).trim().to_owned(),
            });
        }
        Ok(WorktreeRemovalOutcome::GitRefused {
            details: "Git did not remove both the folder and its linked registration.".into(),
        })
    }

    fn retire_reviewed_worktree(
        &self,
        stored: &mut StoredWorktree,
        claim: &ManagedWorktreeRemovalClaim,
        git: &GitReview,
        fingerprint: &str,
        eligibility: &CleanupEligibility,
    ) -> Result<WorktreeRemovalOutcome, Error> {
        let Ok((fresh, directories)) = worktree_review(stored, git, StorageDepth::Everything)
        else {
            return Ok(WorktreeRemovalOutcome::ReviewAgain);
        };
        if fresh.removal_depth != Some(StorageDepth::Everything)
            || fresh.fingerprint.as_deref() != Some(fingerprint)
            || git.reference.strip_prefix("refs/heads/") != Some(stored.worktree.branch.as_str())
        {
            return Ok(WorktreeRemovalOutcome::ReviewAgain);
        }
        let checkout = &stored.worktree.path;
        let root = checkout
            .parent()
            .ok_or_else(|| error("the checkout has no storage root"))?;
        let stage = root.join(cleanup_stage_name(stored.worktree.id));
        if !absent(&stage)? {
            return Err(error("the cleanup staging path is already occupied"));
        }
        stored.creation.removing_branch = Some(stored.worktree.branch.clone());
        stored.creation.removal_commit = Some(git.commit.clone());
        stored.creation.cleanup_staged = true;
        self.save_removal_receipt(stored)?;
        // Opening the Ticket, changing its completion, or setting Keep while
        // we inspected the checkout invalidates this automatic review.
        if self.cleanup_eligibility(stored.worktree.id)?.as_ref() != Some(eligibility) {
            self.cancel_automatic_retirement(stored)?;
            return Ok(WorktreeRemovalOutcome::ReviewAgain);
        }

        // Make the entire checkout disappear from its public path before any
        // recursive deletion. An interruption can only leave bytes in staging.
        if let Err(cause) = publish_directory(checkout, &stage) {
            self.cancel_automatic_retirement(stored)?;
            return Err(cause);
        }
        crate::backup_archive::sync_directory(root)?;
        if !stored.creation.folder_identity.matches(&stage) {
            return Err(error("the staged worktree identity changed"));
        }
        for directory in directories {
            boundary::remove_tree(&stage, &directory)?;
        }
        Ok(match self.finish_automatic_retirement(stored, claim)? {
            Some(branch) => WorktreeRemovalOutcome::Removed { branch },
            None => WorktreeRemovalOutcome::ReviewAgain,
        })
    }

    fn cancel_automatic_retirement(&self, stored: &mut StoredWorktree) -> Result<(), Error> {
        stored.creation.cleanup_staged = false;
        stored.creation.removing_branch = None;
        stored.creation.removal_commit = None;
        self.save_removal_receipt(stored)
    }

    pub(super) fn finish_automatic_retirement(
        &self,
        stored: &mut StoredWorktree,
        claim: &ManagedWorktreeRemovalClaim,
    ) -> Result<Option<String>, Error> {
        let checkout = &stored.worktree.path;
        let root = checkout
            .parent()
            .ok_or_else(|| error("the checkout has no storage root"))?;
        let name = cleanup_stage_name(stored.worktree.id);
        let stage = root.join(&name);
        let stage_missing = absent(&stage)?;
        if !absent(checkout)? {
            if stage_missing && stored.worktree.still_at_original_folder(&stored.creation) {
                self.cancel_automatic_retirement(stored)?;
                return Ok(None);
            }
            return Err(error(
                "the original path is occupied during worktree cleanup recovery",
            ));
        }
        if !stored
            .creation
            .repository_identity
            .matches(&stored.creation.repository)
            || (!stage_missing
                && (!stored.creation.folder_identity.matches(&stage)
                    || stage.canonicalize()? != stage))
        {
            return Err(error(
                "the cleanup staging path or original repository could not be verified",
            ));
        }

        let (branch, _) = recovery_branch(stored)?;
        if !self.removal_registration_absent(stored)? {
            // With a verified, absent checkout, clear exactly its registration.
            // This also refuses an unexpected ref, staged index, or Git operation.
            clear_original_registration(stored, claim, &format!("refs/heads/{branch}"))?;
        }
        if !self.removal_registration_absent(stored)? || !absent(checkout)? {
            return Err(error(
                "the worktree's original path or registration changed during cleanup",
            ));
        }
        if !stage_missing {
            if !stored.creation.folder_identity.matches(&stage) {
                return Err(error("the staged worktree identity changed"));
            }
            boundary::remove_retired_checkout(root, &name)?;
            crate::backup_archive::sync_directory(root)?;
        }
        self.finish_removal_if_absent(stored)
    }

    pub(crate) fn review_worktree_storage(
        &self,
        id: Uuid,
        depth: StorageDepth,
    ) -> Result<StorageEntryReview, Error> {
        let item = StorageItem::Worktree(id);
        let mut review = StorageEntryReview::new(item);
        let Some(mut stored) = self.stored_worktree(id)? else {
            review.blocker = Some(WorktreeRemovalBlocker::Unverified);
            return Ok(review);
        };
        self.reconcile_interrupted_removal(&mut stored)?;
        let (preview, git) = self.inspect_removal_for(&stored, Some(depth))?;
        review.blocker = preview.blocker;
        let Some(git) = git else {
            return Ok(review);
        };
        if self.managed_worktree_in_use(id)? {
            review.blocker = Some(WorktreeRemovalBlocker::ActiveUse);
            return Ok(review);
        }
        match worktree_review(&stored, &git, depth) {
            Ok((review, _)) => Ok(review),
            Err(blocker) => {
                review.blocker = Some(blocker);
                Ok(review)
            }
        }
    }

    pub(crate) fn inspect_worktree_storage(&self, id: Uuid) -> Result<Option<Inspection>, Error> {
        use WorktreeRemovalBlocker::{ActiveUse, IgnoredFiles, LocalChanges};
        let Some(mut stored) = self.stored_worktree(id)? else {
            return Ok(None);
        };
        self.reconcile_interrupted_removal(&mut stored)?;
        let (preview, git) = self.inspect_removal_for(&stored, Some(StorageDepth::BuildFiles))?;
        let Some(git) = git else {
            return Ok(preview
                .blocker
                .map(|blocker| Inspection::blocked(preview.size_bytes, blocker)));
        };
        if self.managed_worktree_in_use(id)? {
            return Ok(Some(Inspection::blocked(preview.size_bytes, ActiveUse)));
        }
        let root = &stored.worktree.path;
        let ignored = git.ignored.iter().map(Vec::as_slice).collect();
        let scan = match filesystem_state(root, &ignored, false) {
            Ok(scan) => scan,
            Err(blocker) => return Ok(Some(Inspection::blocked(preview.size_bytes, blocker))),
        };
        let blocker = if preview.clean == Some(false) {
            Some(LocalChanges)
        } else if git.ignored.len() != scan.directories.len() {
            Some(IgnoredFiles)
        } else {
            None
        };
        Ok(Some(Inspection {
            bytes: Some(scan.bytes),
            last_file_edit: worktree_storage::measure(root).last_file_edit,
            reclaimable_bytes: if blocker.is_none() {
                scan.bytes
            } else {
                scan.build_bytes
            },
            blocker,
        }))
    }

    pub(crate) fn free_worktree_storage(
        &mut self,
        id: Uuid,
        depth: StorageDepth,
        fingerprint: &str,
    ) -> Result<StorageFreed, Error> {
        self.apply_worktree_storage(id, depth, fingerprint, None)
    }

    pub(crate) fn apply_worktree_storage(
        &self,
        id: Uuid,
        depth: StorageDepth,
        fingerprint: &str,
        cleanup: Option<&CleanupEligibility>,
    ) -> Result<StorageFreed, Error> {
        let item = StorageItem::Worktree(id);
        if depth == StorageDepth::Everything {
            let review = self.review_worktree_storage(id, depth)?;
            if review.fingerprint.as_deref() != Some(fingerprint) {
                return Ok(changed_storage_review(&review));
            }
            if review.removal_depth == Some(StorageDepth::Everything) {
                return Ok(
                    match self.remove_reviewed_worktree(id, fingerprint, true, true, cleanup)? {
                        WorktreeRemovalOutcome::Removed { .. } => StorageFreed::Freed {
                            item,
                            bytes: review.bytes.unwrap_or_default(),
                        },
                        WorktreeRemovalOutcome::ReviewAgain => StorageFreed::ReviewAgain { item },
                        WorktreeRemovalOutcome::GitRefused { .. }
                        | WorktreeRemovalOutcome::PartialRemoval { .. } => {
                            StorageFreed::Failed { item }
                        }
                    },
                );
            }
        }
        let Ok(_claim) = self.claim_managed_worktree_removal(id) else {
            let review = self.review_worktree_storage(id, depth)?;
            return Ok(changed_storage_review(&review));
        };
        let stored = self.removal_record(id)?;
        let (preview, git) = self.inspect_removal_for(&stored, Some(depth))?;
        let Some(git) = git else {
            return Ok(stayed_after_review(item, preview.blocker));
        };
        let (review, directories) = match worktree_review(&stored, &git, depth) {
            Ok(review) => review,
            Err(blocker) => return Ok(stayed_after_review(item, Some(blocker))),
        };
        if review.removal_depth != Some(StorageDepth::BuildFiles)
            || review.fingerprint.as_deref() != Some(fingerprint)
            || (cleanup.is_some() && self.cleanup_eligibility(id)?.as_ref() != cleanup)
        {
            return Ok(changed_storage_review(&review));
        }
        for directory in directories {
            boundary::remove_tree(&stored.worktree.path, &directory)?;
        }
        let bytes = review.bytes.unwrap_or_default();
        let remaining = preview.size_bytes.map(|total| total.saturating_sub(bytes));
        let blocker = if preview.clean == Some(false) {
            Some(WorktreeRemovalBlocker::LocalChanges)
        } else if !review.kept_paths.is_empty() {
            Some(WorktreeRemovalBlocker::IgnoredFiles)
        } else {
            None
        };
        self.save_storage_inspection(
            item,
            Inspection {
                bytes: remaining,
                last_file_edit: None,
                reclaimable_bytes: if blocker.is_none() {
                    remaining.unwrap_or_default()
                } else {
                    0
                },
                blocker,
            },
        )?;
        Ok(StorageFreed::Freed { item, bytes })
    }

    pub(super) fn reconcile_interrupted_removal(
        &self,
        stored: &mut StoredWorktree,
    ) -> Result<(), Error> {
        if stored.creation.removing_branch.is_some()
            && let Ok(claim) = self.lock_managed_worktree_removal(stored.worktree.id)
        {
            // The inventory record may predate an attempt that held this lock.
            *stored = self.removal_record(stored.worktree.id)?;
            if stored.creation.cleanup_staged {
                self.finish_automatic_retirement(stored, &claim)?;
            } else {
                self.finish_removal_if_absent(stored)?;
            }
        }
        Ok(())
    }

    pub(super) fn finish_removal_if_absent(
        &self,
        stored: &mut StoredWorktree,
    ) -> Result<Option<String>, Error> {
        let Some(branch) = &stored.creation.removing_branch else {
            return Ok(None);
        };
        let path = &stored.worktree.path;
        if !absent(path).unwrap_or(false)
            || !self.removal_registration_absent(stored)?
            || !absent(path).unwrap_or(false)
        {
            return Ok(None);
        }
        let branch = branch.clone();
        stored.creation.removing_branch = None;
        stored.creation.cleanup_staged = false;
        stored.creation.removed_branch = Some(branch.clone());
        stored.creation.removed_at = Some(chrono::Utc::now());
        self.save_removal_receipt(stored)?;
        self.connection.execute(
            "DELETE FROM disk_storage_measurements WHERE kind = 'worktree' AND id = ?1",
            [stored.worktree.id.to_string()],
        )?;
        Ok(Some(branch))
    }

    fn removal_leftover(&self, stored: &StoredWorktree) -> Result<bool, Error> {
        let path = &stored.worktree.path;
        let is_original = || {
            stored.creation.folder_identity.matches(path)
                && path.canonicalize().as_ref().ok() == Some(path)
        };
        Ok(stored.creation.removing_branch.is_some()
            && is_original()
            && self.removal_registration_absent(stored)?
            && is_original())
    }

    fn removal_registration_absent(&self, stored: &StoredWorktree) -> Result<bool, Error> {
        let creation = &stored.creation;
        let Some(admin) = &creation.admin else {
            return Ok(false);
        };
        let path = &stored.worktree.path;
        let local_root = self.worktree_root_path()?;
        let missing_admin = || {
            local_root.canonicalize().ok().as_deref() == path.parent()
                && creation.repository_identity.matches(&creation.repository)
                && absent(&admin.path).unwrap_or(false)
        };
        Ok(stored.ready
            && missing_admin()
            && matches!(git_registration(creation, path), Ok(None))
            && missing_admin())
    }

    fn save_removal_receipt(&self, stored: &StoredWorktree) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE managed_worktrees SET creation = ?2 WHERE id = ?1",
            params![
                stored.worktree.id.to_string(),
                serde_json::to_string(&stored.creation)?
            ],
        )?;
        Ok(())
    }

    fn removal_record(&self, id: Uuid) -> Result<StoredWorktree, Error> {
        self.stored_worktree(id)?
            .ok_or_else(|| error("the worktree is no longer recorded"))
    }

    fn inspect_removal(
        &self,
        stored: &StoredWorktree,
    ) -> Result<(WorktreeRemovalPreview, Option<GitReview>), Error> {
        self.inspect_removal_for(stored, None)
    }

    fn inspect_removal_for(
        &self,
        stored: &StoredWorktree,
        storage_depth: Option<StorageDepth>,
    ) -> Result<(WorktreeRemovalPreview, Option<GitReview>), Error> {
        let mut preview = WorktreeRemovalPreview {
            path: stored.worktree.path.clone(),
            branch: stored.creation.removed_branch.clone(),
            commit: None,
            size_bytes: None,
            clean: None,
            ignored_paths: Vec::new(),
            related_chats: Vec::new(),
            blocker: None,
            review: None,
        };
        if self.removal_leftover(stored)? {
            preview.branch = stored.creation.removing_branch.clone();
            preview.blocker = Some(WorktreeRemovalBlocker::PartialRemoval);
            return Ok((preview, None));
        }
        let available = stored.ready
            && self.worktree_root_path()?.canonicalize().ok().as_deref() == preview.path.parent();
        preview.blocker = match stored.worktree.availability(&stored.creation) {
            WorktreeAvailability::Available if available => {
                match inspect_git(stored, &mut preview, storage_depth) {
                    Ok(git_review) => return Ok((preview, Some(git_review))),
                    Err(blocker) => Some(blocker),
                }
            }
            WorktreeAvailability::Available | WorktreeAvailability::Unverified => {
                Some(WorktreeRemovalBlocker::Unverified)
            }
            WorktreeAvailability::Missing => Some(WorktreeRemovalBlocker::Missing),
            WorktreeAvailability::Moved => Some(WorktreeRemovalBlocker::Moved),
            WorktreeAvailability::Removed => Some(WorktreeRemovalBlocker::Removed),
        };
        Ok((preview, None))
    }
}

fn cleanup_stage_name(id: Uuid) -> String {
    format!(".cleanup-{id}")
}

fn repo_git(creation: &Creation) -> io::Result<Command> {
    let mut git = command(&creation.repository, Hooks::Off)?;
    git.arg("--git-dir")
        .arg(crate::restore::reported_path(creation.repository.clone()))
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.ignoreStat=false",
            "-c",
            "core.trustctime=true",
            "-c",
            "core.checkStat=default",
        ]);
    Ok(git)
}

fn absent(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(cause) => Err(cause),
    }
}

fn read_head(root: &Path) -> Result<(String, Option<String>), Error> {
    let result = checked_git(
        root,
        &["rev-parse", "HEAD^{commit}", "--symbolic-full-name", "HEAD"],
        "could not resolve Git HEAD",
    )?;
    let stdout = std::str::from_utf8(&result.stdout)
        .map_err(|_| error("Git returned a ref that is not valid Unicode"))?;
    let mut lines = stdout.lines();
    let Some(commit) = lines.next().filter(|line| !line.is_empty()) else {
        return Err(error("Git did not return a HEAD commit"));
    };
    let reference = lines
        .next()
        .filter(|line| !line.is_empty() && *line != "HEAD")
        .map(str::to_owned);
    if lines.next().is_some() {
        return Err(error("Git returned unexpected HEAD output"));
    }
    Ok((commit.to_owned(), reference))
}

fn inspect_git(
    stored: &StoredWorktree,
    preview: &mut WorktreeRemovalPreview,
    storage_depth: Option<StorageDepth>,
) -> Result<GitReview, WorktreeRemovalBlocker> {
    use WorktreeRemovalBlocker::{
        DetachedHead, GitLocked, GitUnavailable, LocalChanges, Unverified,
    };
    let root = &stored.worktree.path;
    // Guard Git itself against unexpected mounts and nested Git metadata.
    let size = if storage_depth.is_some() {
        checkout_boundaries(root, true)?
    } else {
        check_checkout_boundaries(root)?
    };
    preview.size_bytes = Some(size);
    let (registration, head, index_check, status) = std::thread::scope(|scope| {
        let registration = scope.spawn(|| git_registration(&stored.creation, root));
        let head = scope.spawn(|| read_head(root));
        let index_check = scope.spawn(|| check_index(root));
        let status = checked_git(
            root,
            &[
                "--no-optional-locks",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.ignoreStat=false",
                "-c",
                "core.trustctime=true",
                "-c",
                "core.checkStat=default",
                "-c",
                "core.untrackedCache=false",
                "status",
                "--porcelain=v1",
                "-z",
                "--no-renames",
                "--untracked-files=all",
                "--ignored=matching",
                "--ignore-submodules=none",
            ],
            "could not check Git status",
        );
        let registration = registration
            .join()
            .unwrap_or_else(|_| Err(error("could not inspect Git worktree registration")));
        let head = head
            .join()
            .unwrap_or_else(|_| Err(error("could not resolve Git HEAD")));
        let index_check = index_check.join().unwrap_or(Err(GitUnavailable));
        (registration, head, index_check, status)
    });
    let registration = registration
        .map_err(|_| GitUnavailable)?
        .ok_or(Unverified)?;
    let (commit, head_ref) = head.map_err(|_| GitUnavailable)?;
    let reference = head_ref.ok_or(DetachedHead)?;
    let branch = reference.strip_prefix("refs/heads/").ok_or(DetachedHead)?;
    preview.branch = Some(branch.to_owned());
    preview.commit = Some(commit.clone());
    if registration.locked {
        return Err(GitLocked);
    }
    if registration.branch.as_deref() != Some(reference.as_bytes())
        || registration.commit.as_deref() != Some(commit.as_bytes())
    {
        return Err(Unverified);
    }
    let admin = &stored.creation.admin.as_ref().ok_or(Unverified)?.path;
    check_git_activity(&stored.creation, admin, &reference)?;
    index_check?;
    let git = status.map_err(|_| GitUnavailable)?;
    let mut ignored = Vec::new();
    let mut clean = true;
    for entry in nul_records(&git.stdout).ok_or(GitUnavailable)? {
        if let Some(path) = entry.strip_prefix(b"!! ") {
            ignored.push(path.to_vec());
        } else {
            clean = false;
        }
    }
    preview.clean = Some(clean);
    ignored.sort_unstable();
    preview.ignored_paths = ignored.iter().map(|path| display_path(path)).collect();
    if !clean && storage_depth != Some(StorageDepth::BuildFiles) {
        return Err(LocalChanges);
    }

    if resolve_commit(root, &reference).map_err(|_| GitUnavailable)? != commit {
        return Err(Unverified);
    }
    Ok(GitReview {
        reference,
        commit,
        ignored,
    })
}

fn stayed_after_review(item: StorageItem, blocker: Option<WorktreeRemovalBlocker>) -> StorageFreed {
    match blocker {
        Some(blocker) => StorageFreed::Stayed { item, blocker },
        None => StorageFreed::ReviewAgain { item },
    }
}

fn changed_storage_review(review: &StorageEntryReview) -> StorageFreed {
    if review.fingerprint.is_some() {
        StorageFreed::ReviewAgain { item: review.item }
    } else {
        stayed_after_review(review.item, review.blocker)
    }
}

fn worktree_review(
    stored: &StoredWorktree,
    git: &GitReview,
    depth: StorageDepth,
) -> Result<(StorageEntryReview, Vec<PathBuf>), WorktreeRemovalBlocker> {
    let mut review = StorageEntryReview::new(StorageItem::Worktree(stored.worktree.id));
    let scan = git.fingerprint(stored)?;
    for path in &git.ignored {
        let display = display_path(path);
        if scan.directories.contains_key(path) {
            review.removed_paths.push(display);
        } else {
            review.kept_paths.push(display);
        }
    }
    let has_build_files = !review.removed_paths.is_empty();
    review.removal_depth = match depth {
        StorageDepth::Everything if review.kept_paths.is_empty() => Some(StorageDepth::Everything),
        StorageDepth::Everything => {
            review.blocker = Some(WorktreeRemovalBlocker::IgnoredFiles);
            has_build_files.then_some(StorageDepth::BuildFiles)
        }
        StorageDepth::BuildFiles if has_build_files => Some(StorageDepth::BuildFiles),
        StorageDepth::BuildFiles => {
            review.blocker = Some(WorktreeRemovalBlocker::NoBuildFiles);
            None
        }
    };
    if let Some(removal) = review.removal_depth {
        review.bytes = Some(match removal {
            StorageDepth::BuildFiles => scan.build_bytes,
            StorageDepth::Everything => scan.bytes,
        });
        review.fingerprint = Some(format!("{depth:?}:{removal:?}:{}", scan.fingerprint));
    }
    Ok((review, scan.directories.into_values().collect()))
}

struct Scan {
    bytes: u64,
    build_bytes: u64,
    directories: std::collections::BTreeMap<Vec<u8>, PathBuf>,
    fingerprint: String,
}

struct GitReview {
    reference: String,
    commit: String,
    ignored: Vec<Vec<u8>>,
}

impl GitReview {
    fn fingerprint(&self, stored: &StoredWorktree) -> Result<Scan, WorktreeRemovalBlocker> {
        use WorktreeRemovalBlocker::{FilesystemBoundary, GitUnavailable, Unverified};
        let root = &stored.worktree.path;
        if !boundary::is_on_parent_mount(root).map_err(|_| FilesystemBoundary)? {
            return Err(FilesystemBoundary);
        }
        let ignored = self.ignored.iter().map(Vec::as_slice).collect();
        let (files_result, registration) = std::thread::scope(|scope| {
            let registration = scope.spawn(|| git_registration(&stored.creation, root));
            let files_result = filesystem_state(root, &ignored, true);
            let registration = registration
                .join()
                .unwrap_or_else(|_| Err(error("could not verify Git worktree registration")));
            (files_result, registration)
        });
        let files = files_result?;
        let attached = registration
            .map_err(|_| GitUnavailable)?
            .is_some_and(|registration| {
                !registration.locked
                    && registration.branch.as_deref() == Some(self.reference.as_bytes())
                    && registration.commit.as_deref() == Some(self.commit.as_bytes())
            });
        if !attached || !stored.worktree.still_at_original_folder(&stored.creation) {
            return Err(Unverified);
        }
        let mut review = Sha256::new();
        review.update(stored.worktree.id.as_bytes());
        review
            .update(serde_json::to_vec(&stored.creation.folder_identity).map_err(|_| Unverified)?);
        review.update(root.as_os_str().as_encoded_bytes());
        review.update([0]);
        review.update(self.reference.as_bytes());
        review.update([0]);
        review.update(self.commit.as_bytes());
        review.update(files.digest);
        for path in &self.ignored {
            review.update(path);
            review.update([0]);
        }
        Ok(Scan {
            bytes: files.bytes,
            build_bytes: files.build_bytes,
            directories: files.directories,
            fingerprint: format!("{:x}", review.finalize()),
        })
    }
}

pub(super) struct Registration {
    pub(super) path: PathBuf,
    pub(super) branch: Option<Vec<u8>>,
    pub(super) prunable: bool,
    commit: Option<Vec<u8>>,
    pub(super) locked: bool,
    bare: bool,
}

fn git_registration(creation: &Creation, root: &Path) -> Result<Option<Registration>, Error> {
    let root = crate::restore::reported_path(root.to_path_buf());
    let mut found = None;
    for entry in git_registrations(creation)? {
        if entry.path == root {
            if entry.prunable || entry.bare {
                return Err(error("Git did not report an active linked checkout"));
            }
            if found.replace(entry).is_some() {
                return Err(error("Git reported the checkout path more than once"));
            }
        }
    }
    Ok(found)
}

pub(super) fn git_registrations(creation: &Creation) -> Result<Vec<Registration>, Error> {
    let output = repo_git(creation)?
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()?;
    if !output.status.success() || !output.stdout.ends_with(&[0, 0]) {
        return Err(error(
            "Git could not verify the linked checkout registration",
        ));
    }
    let mut registrations = Vec::new();
    let mut records = output.stdout.split(|&byte| byte == 0);
    while let Some(first) = records.next().filter(|entry| !entry.is_empty()) {
        let path = first
            .strip_prefix(b"worktree ")
            .ok_or_else(|| error("Git returned an invalid worktree registration"))?;
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(std::ffi::OsStr::from_bytes(path))
        };
        #[cfg(windows)]
        let path = PathBuf::from(
            std::str::from_utf8(path)
                .map_err(|_| error("Git returned an invalid worktree path"))?,
        );
        let mut entry = Registration {
            path,
            branch: None,
            prunable: false,
            commit: None,
            locked: false,
            bare: false,
        };
        for field in records.by_ref().take_while(|entry| !entry.is_empty()) {
            if let Some(branch) = field.strip_prefix(b"branch ") {
                entry.branch = Some(branch.to_vec());
            } else if let Some(commit) = field.strip_prefix(b"HEAD ") {
                entry.commit = Some(commit.to_vec());
            } else if field == b"locked" || field.starts_with(b"locked ") {
                entry.locked = true;
            } else if field == b"prunable" || field.starts_with(b"prunable ") {
                entry.prunable = true;
            } else if field == b"bare" {
                entry.bare = true;
            }
        }
        registrations.push(entry);
    }
    Ok(registrations)
}

pub(super) fn check_git_activity(
    creation: &Creation,
    admin: &Path,
    reference: &str,
) -> Result<(), WorktreeRemovalBlocker> {
    use WorktreeRemovalBlocker::{GitLocked, GitOperation, GitUnavailable};
    let ref_lock = creation.repository.join(format!("{reference}.lock"));
    for lock in [
        admin.join("locked"),
        admin.join("index.lock"),
        admin.join("HEAD.lock"),
        creation.repository.join("packed-refs.lock"),
        creation.repository.join("config.lock"),
        creation.repository.join("shallow.lock"),
        ref_lock,
    ] {
        if !absent(&lock).map_err(|_| GitUnavailable)? {
            return Err(GitLocked);
        }
    }
    for operation in [
        "MERGE_HEAD",
        "MERGE_AUTOSTASH",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "REBASE_HEAD",
        "BISECT_START",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ] {
        if !absent(&admin.join(operation)).map_err(|_| GitUnavailable)? {
            return Err(GitOperation);
        }
    }
    Ok(())
}

pub(super) fn check_index(root: &Path) -> Result<(), WorktreeRemovalBlocker> {
    use WorktreeRemovalBlocker::{GitUnavailable, HiddenIndexChanges, UnsupportedSubmodule};
    let index = checked_git(
        root,
        &["ls-files", "-v", "--stage", "-z"],
        "could not check the Git index",
    )
    .map_err(|_| GitUnavailable)?;
    for record in nul_records(&index.stdout).ok_or(GitUnavailable)? {
        let (flag, entry) = record.split_first().ok_or(GitUnavailable)?;
        if *flag == b'S' || flag.is_ascii_lowercase() {
            return Err(HiddenIndexChanges);
        }
        if entry.starts_with(b" 160000 ") {
            return Err(UnsupportedSubmodule);
        }
    }
    Ok(())
}

fn nul_records(bytes: &[u8]) -> Option<impl Iterator<Item = &[u8]>> {
    (bytes.is_empty() || bytes.ends_with(&[0])).then(|| {
        bytes
            .strip_suffix(&[0])
            .unwrap_or(bytes)
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
    })
}

fn display_path(path: &[u8]) -> String {
    let Ok(path) = std::str::from_utf8(path) else {
        return path.escape_ascii().to_string();
    };
    let mut display = String::with_capacity(path.len());
    for character in path.chars() {
        if character.is_control() || character == '\\' {
            display.extend(character.escape_default());
        } else {
            display.push(character);
        }
    }
    display
}

pub(super) fn check_checkout_boundaries(root: &Path) -> Result<u64, WorktreeRemovalBlocker> {
    checkout_boundaries(root, false)
}

fn checkout_boundaries(root: &Path, remove_junctions: bool) -> Result<u64, WorktreeRemovalBlocker> {
    use WorktreeRemovalBlocker::FilesystemBoundary;
    #[cfg(not(windows))]
    let _ = remove_junctions;
    if !boundary::is_on_parent_mount(root).map_err(|_| FilesystemBoundary)? {
        return Err(FilesystemBoundary);
    }
    let mut size = 0_u64;
    let mut complete = true;
    let mut nested_git = false;
    let mut bare = BareRepositories::default();
    #[cfg(windows)]
    let mut junctions = Vec::new();
    boundary::walk(
        root,
        |path| !path.ancestors().skip(1).any(is_git_entry),
        |_| false,
        |path, entry| {
            if is_git_entry(path) {
                if path == Path::new(".git") {
                    complete &= matches!(entry, Entry::File { .. });
                } else {
                    nested_git = true;
                }
                return;
            }
            bare.see(path, &entry);
            match entry {
                Entry::Directory => {}
                Entry::File {
                    bytes,
                    modified: Some(_),
                    ..
                } => {
                    if let Some(total) = size.checked_add(bytes) {
                        size = total;
                    } else {
                        complete = false;
                    }
                }
                Entry::Link(_) => {}
                #[cfg(windows)]
                Entry::Junction(_) if remove_junctions => junctions.push(path.to_owned()),
                _ => complete = false,
            }
        },
    )
    .map_err(|_| FilesystemBoundary)?;
    if !complete {
        return Err(FilesystemBoundary);
    }
    if nested_git || bare.found() {
        return Err(WorktreeRemovalBlocker::UnsupportedSubmodule);
    }
    #[cfg(windows)]
    if !junctions.is_empty()
        && !worktree_storage::junctions_are_ignored(root, &junctions)
            .map_err(|_| FilesystemBoundary)?
    {
        return Err(FilesystemBoundary);
    }
    Ok(size)
}

struct FilesystemState {
    bytes: u64,
    build_bytes: u64,
    directories: std::collections::BTreeMap<Vec<u8>, PathBuf>,
    digest: [u8; 32],
}

fn filesystem_state(
    root: &Path,
    ignored: &HashSet<&[u8]>,
    fingerprint: bool,
) -> Result<FilesystemState, WorktreeRemovalBlocker> {
    use WorktreeRemovalBlocker::FilesystemBoundary;
    let mut size = 0_u64;
    let mut build_bytes = 0_u64;
    let mut directories = std::collections::BTreeMap::new();
    let mut entries = Vec::new();
    let mut complete = true;
    let mut nested_git = false;
    let mut bare = BareRepositories::default();
    boundary::walk(
        root,
        |path| !path.ancestors().skip(1).any(is_git_entry),
        |path| {
            fingerprint && !ignored.is_empty() && !is_git_entry(path) && ignored_file(path, ignored)
        },
        |path, entry| {
            if is_git_entry(path) {
                if path == Path::new(".git") {
                    complete &= matches!(entry, Entry::File { .. });
                } else {
                    nested_git = true;
                }
                return;
            }
            bare.see(path, &entry);
            let mut digest = Sha256::new();
            match entry {
                Entry::Directory => {
                    digest.update(b"directory");
                    if let Some(git_path) = worktree_storage::git_path(path) {
                        let mut candidate = git_path.into_owned();
                        candidate.push(b'/');
                        if ignored.contains(candidate.as_slice()) {
                            directories.insert(candidate, path.to_owned());
                        }
                    }
                }
                Entry::File {
                    bytes,
                    modified: Some((seconds, nanos)),
                    contents,
                } => {
                    digest.update(b"file");
                    digest.update(bytes.to_le_bytes());
                    digest.update(seconds.to_le_bytes());
                    digest.update(nanos.to_le_bytes());
                    if let Some(contents) = contents {
                        digest.update(contents);
                    }
                    if worktree_storage::git_path(path).is_some_and(|path| {
                        path.iter()
                            .enumerate()
                            .any(|(index, &byte)| byte == b'/' && ignored.contains(&path[..=index]))
                    }) {
                        build_bytes = build_bytes.saturating_add(bytes);
                    }
                    if let Some(total) = size.checked_add(bytes) {
                        size = total;
                    } else {
                        complete = false;
                    }
                }
                Entry::Link(target) => {
                    digest.update(b"symlink");
                    digest.update(target.as_os_str().as_encoded_bytes());
                }
                #[cfg(windows)]
                Entry::Junction(target) => {
                    digest.update(b"junction");
                    digest.update(target.as_os_str().as_encoded_bytes());
                }
                _ => complete = false,
            }
            if fingerprint {
                entries.push((path.to_owned(), digest.finalize()));
            }
        },
    )
    .map_err(|_| FilesystemBoundary)?;
    if !complete {
        return Err(FilesystemBoundary);
    }
    if nested_git || bare.found() {
        return Err(WorktreeRemovalBlocker::UnsupportedSubmodule);
    }
    entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    let mut digest = Sha256::new();
    for (path, entry) in entries {
        digest.update(path.as_os_str().as_encoded_bytes());
        digest.update([0]);
        digest.update(entry);
    }
    Ok(FilesystemState {
        bytes: size,
        build_bytes,
        directories,
        digest: digest.finalize().into(),
    })
}

fn ignored_file(path: &Path, ignored: &HashSet<&[u8]>) -> bool {
    let Some(path) = worktree_storage::git_path(path) else {
        return true;
    };
    let path = path.as_ref();
    ignored.contains(path)
        || path
            .iter()
            .enumerate()
            .any(|(index, &byte)| byte == b'/' && ignored.contains(&path[..=index]))
}

fn is_git_entry(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
}
