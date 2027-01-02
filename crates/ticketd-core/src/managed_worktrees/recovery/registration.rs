//! Check and repair only the Git registration belonging to this recovery.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use super::{RestoreIntent, is_absent, occupied, publish_directory, require_absent};
use crate::{
    Error,
    git::{Hooks, command},
    managed_worktrees::{
        AdminIdentity, Creation, FileIdentity, ManagedWorktreeRemovalClaim, MarkedGit,
        StoredWorktree, admin_target, checkout_admin, current_ref, error, linked_admin, output,
        path_text, pending, removal, resolve_commit,
    },
};

fn checkout_admin_is_absent(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path.join(".git")) {
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(cause) => Err(cause.into()),
        Ok(metadata) if metadata.is_file() => Ok(false),
        Ok(_) => Err(occupied(path)),
    }
}

fn original_target_matches(admin: &AdminIdentity, path: &Path) -> Result<bool, Error> {
    let target = crate::projects::canonicalize_for_matching(&admin_target(&admin.path)?);
    Ok(crate::projects::paths_match(&target, &path.join(".git")))
}

// A lost gitfile is repairable when the original folder and its recorded
// registration still point to each other. Preserve the index and all files.
pub(super) fn restore_missing_gitfile(stored: &StoredWorktree) -> Result<bool, Error> {
    let checkout = &stored.worktree;
    let creation = &stored.creation;
    let path = &checkout.path;
    let gitfile = path.join(".git");
    let Some(admin) = &creation.admin else {
        return Ok(false);
    };
    let original_folder = || {
        creation.folder_identity.matches(path) && path.canonicalize().as_ref().ok() == Some(path)
    };
    let original_admin = || {
        admin.identity.matches(&admin.path)
            && admin.path.canonicalize().as_ref().ok() == Some(&admin.path)
    };
    if !original_folder()
        || !is_absent(&gitfile)?
        || !original_admin()
        || !original_target_matches(admin, path)?
    {
        return Ok(false);
    }

    let common = fs::read_to_string(admin.path.join("commondir"))?;
    if admin
        .path
        .join(common.trim_end_matches(['\r', '\n']))
        .canonicalize()?
        != creation.repository
    {
        return Ok(false);
    }
    let (branch, _) = recovery_branch(stored)?;
    if branch != checkout.branch {
        return Ok(false);
    }
    pending::check_git_activity(checkout, creation, admin)?;

    let root = path.parent().ok_or_else(pending::incomplete)?;
    let mut link = tempfile::Builder::new()
        .prefix(".git-restore-")
        .tempfile_in(root)?;
    let git_dir = crate::restore::reported_path(admin.path.clone());
    writeln!(link, "gitdir: {}", path_text(&git_dir)?)?;
    link.as_file().sync_all()?;
    if !original_folder() || !original_admin() || !original_target_matches(admin, path)? {
        return Err(pending::incomplete());
    }
    link.persist_noclobber(&gitfile)
        .map_err(|cause| cause.error)?;
    if linked_admin(path, &creation.repository)? != *admin {
        return Err(pending::incomplete());
    }
    Ok(true)
}

fn branch_to_restore(stored: &StoredWorktree) -> Result<String, Error> {
    let creation = &stored.creation;
    if let Some(branch) = creation
        .removed_branch
        .as_ref()
        .or(creation.removing_branch.as_ref())
    {
        return Ok(branch.clone());
    }
    if let Some(admin) = &creation.admin
        && admin.identity.matches(&admin.path)
        && original_target_matches(admin, &stored.worktree.path)?
    {
        let head = repository_git(stored, stored.hooks())?
            .arg("--git-dir")
            .arg(crate::restore::reported_path(admin.path.clone()))
            .args(["symbolic-ref", "--quiet", "HEAD"])
            .output()?;
        if !head.status.success() {
            return Err(error(
                "the missing worktree was detached from its branch. Choose a folder to continue",
            ));
        }
        return output(&head)?
            .strip_prefix("refs/heads/")
            .map(str::to_owned)
            .ok_or_else(pending::incomplete);
    }
    Ok(stored.worktree.branch.clone())
}

fn repository_git(stored: &StoredWorktree, hooks: Hooks) -> io::Result<Command> {
    command(&stored.creation.repository, hooks).map(|mut git| {
        git.arg("--git-dir").arg(crate::restore::reported_path(
            stored.creation.repository.clone(),
        ));
        git
    })
}

fn branch_tip(stored: &StoredWorktree, branch: &str) -> Result<String, Error> {
    let reference = format!("refs/heads/{branch}");
    let result = repository_git(stored, stored.hooks())?
        .args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ])
        .output()?;
    if !result.status.success() {
        return Err(error(format!(
            "the worktree’s branch {branch} is gone or its commit is unavailable"
        )));
    }
    Ok(output(&result)?.to_owned())
}

pub(super) fn branch_is_gone(stored: &StoredWorktree, branch: &str) -> Result<bool, Error> {
    let found = repository_git(stored, stored.hooks())?
        .args(["show-ref", "--verify", "--quiet"])
        .arg(format!("refs/heads/{branch}"))
        .output()?;
    Ok(found.status.code() == Some(1))
}

/// Make the branch a new start asked for. The all-zero old value refuses to touch
/// a branch that exists, and `verify_tip` then says whether it is the expected one.
pub(super) fn create_branch(stored: &StoredWorktree, intent: &RestoreIntent) -> Result<(), Error> {
    repository_git(stored, stored.hooks())?
        .args(["update-ref", "--create-reflog"])
        .arg(format!("refs/heads/{}", intent.branch))
        .arg(&intent.commit)
        .arg("0".repeat(intent.commit.len()))
        .output()?;
    Ok(())
}

/// Whether a saved intent that published nothing now names an old branch tip.
pub(super) fn is_outdated(stored: &StoredWorktree, intent: &RestoreIntent) -> Result<bool, Error> {
    if branch_is_gone(stored, &intent.branch)? {
        return Ok(!intent.start);
    }
    Ok(branch_tip(stored, &intent.branch)? != intent.commit)
}

pub(super) fn verify_tip(stored: &StoredWorktree, intent: &RestoreIntent) -> Result<(), Error> {
    if branch_tip(stored, &intent.branch)? != intent.commit {
        return Err(branch_changed(&intent.branch));
    }
    Ok(())
}

fn branch_changed(branch: &str) -> Error {
    error(format!(
        "branch {branch} now points to a different commit. Choose a folder to continue"
    ))
}

pub(super) fn recovery_admin(
    stored: &StoredWorktree,
    intent: &RestoreIntent,
    reference: &str,
) -> Result<AdminIdentity, Error> {
    let folder = &stored.worktree.path;
    if !intent.identity.matches(folder) {
        return Err(occupied(folder));
    }
    let admin = linked_admin(folder, &stored.creation.repository)?;
    if intent.admin.as_ref().is_some_and(|saved| saved != &admin)
        || current_ref(folder, "HEAD")?.as_deref() != Some(reference)
        || resolve_commit(folder, "HEAD")? != intent.commit
    {
        return Err(pending::incomplete());
    }
    Ok(admin)
}

pub(super) fn prepare_registration(
    stored: &StoredWorktree,
    intent: &RestoreIntent,
    reference: &str,
    claim: &ManagedWorktreeRemovalClaim,
) -> Result<AdminIdentity, Error> {
    let checkout = &stored.worktree.path;
    let reason = intent.lock_reason();
    if let Some(owned) = registered_by_recovery(&stored.creation, &reason)? {
        if let Ok(admin) = recovery_admin(stored, intent, reference)
            && admin.path == owned
        {
            return Ok(admin);
        }
        // Git writes the lock reason before either link or HEAD. An interruption
        // can leave our registration too incomplete for Git to address by path.
        retire_incomplete_registration(checkout, &owned, &stored.creation)?;
    }
    if fs::read_dir(checkout)?.next().is_some() {
        return Err(occupied(checkout));
    }
    check_registered_locations(&stored.creation, checkout, reference, false)?;
    let destination = crate::restore::reported_path(checkout.clone());
    run_mutation(
        repository_git(stored, stored.hooks())?.args([
            "worktree",
            "add",
            "--no-checkout",
            "--no-guess-remote",
            "--lock",
            "--reason",
            &reason,
            "--",
            path_text(&destination)?,
            &intent.branch,
        ]),
        claim,
        "could not recreate the checkout",
    )?;
    let admin = recovery_admin(stored, intent, reference)?;
    if !has_our_git_lock(&admin.path, &reason)? {
        return Err(pending::incomplete());
    }
    Ok(admin)
}

fn registered_by_recovery(creation: &Creation, reason: &str) -> Result<Option<PathBuf>, Error> {
    let root = creation.repository.join("worktrees");
    let entries = match fs::read_dir(&root) {
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(None),
        entries => entries?,
    };
    FileIdentity::read(&root)?;
    let mut found = None;
    for entry in entries {
        let path = entry?.path();
        if FileIdentity::read(&path).is_ok()
            && has_our_git_lock(&path, reason)?
            && found.replace(path).is_some()
        {
            return Err(pending::incomplete());
        }
    }
    Ok(found)
}

fn has_our_git_lock(admin: &Path, reason: &str) -> Result<bool, Error> {
    let lock = admin.join("locked");
    match fs::symlink_metadata(&lock) {
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(cause) => Err(cause.into()),
        Ok(info) if info.is_file() && info.len() <= reason.len() as u64 + 2 => {
            Ok(fs::read_to_string(lock)?.trim_end_matches(['\r', '\n']) == reason)
        }
        Ok(_) => Ok(false),
    }
}

fn retire_incomplete_registration(
    checkout: &Path,
    admin: &Path,
    creation: &Creation,
) -> Result<(), Error> {
    if !is_absent(checkout)? {
        for entry in fs::read_dir(checkout)? {
            if entry?.file_name() != ".git" {
                return Err(occupied(checkout));
            }
        }
    }
    if !checkout_admin_is_absent(checkout)? {
        if checkout_admin(checkout).is_some_and(|target| target != admin) {
            return Err(occupied(checkout));
        }
        // Preserve even a torn Git link outside the active checkout. Moving
        // this file first also makes a crash between the moves replayable.
        let debris = tempfile::Builder::new()
            .prefix(".restore-link-")
            .tempdir_in(checkout.parent().ok_or_else(pending::incomplete)?)?;
        let debris = debris.keep();
        publish_directory(&checkout.join(".git"), &debris.join("gitfile"))?;
    }
    let debris = tempfile::Builder::new()
        .prefix("ticketd-recovery-")
        .tempdir_in(&creation.repository)?;
    let debris = debris.keep();
    publish_directory(admin, &debris.join("worktree"))
}

pub(in crate::managed_worktrees) fn clear_original_registration(
    stored: &StoredWorktree,
    claim: &ManagedWorktreeRemovalClaim,
    reference: &str,
) -> Result<(), Error> {
    let path = &stored.worktree.path;
    if !check_registered_locations(&stored.creation, path, reference, true)? {
        return Ok(());
    }
    let creation = &stored.creation;
    let Some(admin) = &creation.admin else {
        return Err(occupied(path));
    };
    if !admin.identity.matches(&admin.path) || !original_target_matches(admin, path)? {
        return Err(occupied(path));
    }
    removal::check_git_activity(creation, &admin.path, reference).map_err(|_| {
        error(format!(
            "Git has locked the original worktree at {} or has unfinished work there",
            path.display()
        ))
    })?;
    let index_clean = command(&creation.repository, Hooks::Off)?
        .arg("--git-dir")
        .arg(crate::restore::reported_path(admin.path.clone()))
        .args(["diff", "--cached", "--quiet", reference, "--"])
        .status()?
        .success();
    if !index_clean {
        return Err(error(format!(
            "Git has staged changes in the missing worktree at {}. Preserve its index before trying again",
            path.display()
        )));
    }
    require_absent(path)?;
    run_mutation(
        repository_git(stored, stored.hooks())?
            .args(["worktree", "remove", "--"])
            .arg(crate::restore::reported_path(path.clone())),
        claim,
        "could not clear the missing worktree’s Git registration",
    )
}

/// Report the other path without pruning repository-wide registrations.
fn check_registered_locations(
    creation: &Creation,
    path: &Path,
    reference: &str,
    allow_original: bool,
) -> Result<bool, Error> {
    let path = crate::restore::reported_path(path.to_owned());
    let mut original = false;
    for registration in removal::git_registrations(creation)? {
        if crate::projects::paths_match(&registration.path, &path) {
            if registration.locked {
                return Err(error(format!(
                    "Git has locked the worktree at {}. Unlock it when it is safe, then retry",
                    path.display()
                )));
            }
            if !allow_original || !registration.prunable || original {
                return Err(occupied(&path));
            }
            original = true;
        } else if registration.branch.as_deref() == Some(reference.as_bytes()) {
            return Err(error(format!(
                "the worktree’s branch {} is already checked out at {}",
                reference.strip_prefix("refs/heads/").unwrap_or(reference),
                registration.path.display()
            )));
        }
    }
    Ok(original)
}

fn run_mutation(
    git: &mut Command,
    claim: &ManagedWorktreeRemovalClaim,
    action: &str,
) -> Result<(), Error> {
    let result = claim.run_git(git)?;
    if !result.status.success() {
        return Err(error(format!(
            "{action}: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        )));
    }
    Ok(())
}

pub(in crate::managed_worktrees) fn recovery_branch(
    stored: &StoredWorktree,
) -> Result<(String, String), Error> {
    let branch = branch_to_restore(stored)?;
    if matches!(stored.hooks(), Hooks::Off) && branch != stored.worktree.branch {
        return Err(error(format!(
            "the worktree was switched to {branch}. Restore its recorded branch {} before continuing",
            stored.worktree.branch
        )));
    }
    let commit = branch_tip(stored, &branch)?;
    if !stored.can_start_again()
        && stored
            .creation
            .removal_commit
            .as_ref()
            .is_some_and(|saved| saved != &commit)
    {
        return Err(branch_changed(&branch));
    }
    Ok((branch, commit))
}

pub(super) fn retire_unpublished_registration(
    stored: &StoredWorktree,
    intent: &RestoreIntent,
) -> Result<(), Error> {
    if let Some(owned) = registered_by_recovery(&stored.creation, &intent.lock_reason())? {
        retire_incomplete_registration(&stored.worktree.path, &owned, &stored.creation)?;
    }
    Ok(())
}

pub(super) fn unlock_recovery_registration(
    stored: &StoredWorktree,
    intent: &RestoreIntent,
    admin: &AdminIdentity,
    claim: &ManagedWorktreeRemovalClaim,
) -> Result<(), Error> {
    if !has_our_git_lock(&admin.path, &intent.lock_reason())? {
        return Ok(());
    }
    run_mutation(
        repository_git(stored, stored.hooks())?
            .args(["worktree", "unlock", "--"])
            .arg(crate::restore::reported_path(stored.worktree.path.clone())),
        claim,
        "could not finish the worktree’s Git registration",
    )
}
