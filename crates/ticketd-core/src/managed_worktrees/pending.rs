//! Finish checkout of a verified pending registration without overwriting local data.

use std::{
    fs,
    io::{self, BufWriter, Seek, Write},
    process::{Command, Output, Stdio},
};

use super::{
    AdminIdentity, Creation, ManagedWorktree, WorktreeRemovalBlocker, error, pending_admin, removal,
};
use crate::{
    Error,
    git::{Hooks, command},
};

pub(super) fn incomplete() -> Error {
    error(
        "the checkout at the reserved folder is incomplete or has changed. Check its Git status and preserve any local files before retrying",
    )
}

pub(super) fn check_git_activity(
    worktree: &ManagedWorktree,
    creation: &Creation,
    admin: &AdminIdentity,
) -> Result<(), Error> {
    let reference = format!("refs/heads/{}", worktree.branch);
    removal::check_git_activity(creation, &admin.path, &reference).map_err(|blocker| {
        if blocker != WorktreeRemovalBlocker::GitLocked {
            return incomplete();
        }
        let lock = admin.path.join("locked");
        let metadata = fs::symlink_metadata(&lock);
        if metadata
            .as_ref()
            .is_ok_and(|entry| entry.is_file() && entry.len() <= 14)
            && fs::read_to_string(lock)
                .is_ok_and(|reason| reason.trim_end_matches(['\r', '\n']) == "initializing")
        {
            // Git stores only a reason, with no owner to check. An explicit
            // worktree lock can use the same reason as an interrupted add.
            return error(format!(
                "Git’s initialization lock is still present at {}. Confirm the checkout command has stopped and the lock was not set deliberately. Preserve any local files, then run git worktree unlock with this folder path before retrying",
                worktree.path.display()
            ));
        }
        if metadata.is_ok() {
            return error(format!(
                "the Git worktree is locked at {}. Ask whoever locked it to unlock it when it is safe, then retry",
                worktree.path.display()
            ));
        }
        error(format!(
            "Git metadata is locked at {}. Let Git finish, or check the lock with the repository owner, then retry",
            worktree.path.display()
        ))
    })
}

pub(super) fn populate(
    worktree: &ManagedWorktree,
    creation: &Creation,
    admin: &AdminIdentity,
    hooks: Hooks,
) -> Result<(), Error> {
    populate_verified(worktree, creation, admin, &creation.commit, hooks, || {
        pending_admin(worktree, creation)
    })
}

pub(super) fn populate_verified(
    worktree: &ManagedWorktree,
    creation: &Creation,
    admin: &AdminIdentity,
    commit: &str,
    hooks: Hooks,
    verify_admin: impl FnOnce() -> Result<AdminIdentity, Error>,
) -> Result<(), Error> {
    let root = &worktree.path;
    check_git_activity(worktree, creation, admin)?;
    removal::check_checkout_boundaries(root).map_err(|_| incomplete())?;

    let index = admin.path.join("index");
    let index_exists = match fs::symlink_metadata(&index) {
        Ok(metadata) if metadata.is_file() => true,
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => false,
        _ => return Err(incomplete()),
    };
    if index_exists {
        removal::check_index(root).map_err(|_| incomplete())?;
        run(command(root, hooks)?.args(["diff", "--cached", "--quiet", "HEAD", "--"]))?;
    }

    // An interrupted checkout can have files on disk before Git installs its
    // index. A separate index gives Git the committed state for comparison.
    let temporary = tempfile::tempdir_in(&admin.path)?;
    let expected_index = temporary.path().join("index");
    let expected_git = || -> io::Result<Command> {
        let mut git = command(root, hooks)?;
        git.env(
            "GIT_INDEX_FILE",
            crate::restore::reported_path(expected_index.clone()),
        )
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.ignoreStat=false",
            "-c",
            "core.sparseCheckout=false",
        ]);
        Ok(git)
    };
    run(expected_git()?.args(["read-tree", commit]))?;
    let status = run(expected_git()?.args([
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignored=matching",
    ]))?;
    let missing = missing_paths(&status.stdout)?;
    if verify_admin()? != *admin {
        return Err(incomplete());
    }
    check_git_activity(worktree, creation, admin)?;

    if let Some(input) = missing {
        // checkout-index without --force refuses to overwrite a path that
        // appeared after the comparison. A later attempt can fill what remains.
        run(expected_git()?
            .args(["checkout-index", "--stdin", "-z"])
            .stdin(Stdio::from(input)))?;
    }
    if !index_exists {
        // A concurrently installed index belongs to Git. Never replace it.
        fs::hard_link(&expected_index, index)?;
    }
    Ok(())
}

fn run(git: &mut Command) -> Result<Output, Error> {
    let output = git.output()?;
    if output.status.success() {
        Ok(output)
    } else {
        let details = String::from_utf8_lossy(&output.stderr);
        if details.trim().is_empty() {
            Err(incomplete())
        } else {
            Err(error(format!("{}: {}", incomplete(), details.trim())))
        }
    }
}

fn missing_paths(status: &[u8]) -> Result<Option<fs::File>, Error> {
    if status.is_empty() {
        return Ok(None);
    }
    let status = status.strip_suffix(&[0]).ok_or_else(incomplete)?;
    let mut input = tempfile::tempfile()?;
    {
        let mut paths = BufWriter::new(&mut input);
        for entry in status.split(|&byte| byte == 0) {
            let path = entry.strip_prefix(b" D ").ok_or_else(incomplete)?;
            paths.write_all(path)?;
            paths.write_all(&[0])?;
        }
        paths.flush()?;
    }
    input.rewind()?;
    Ok(Some(input))
}
