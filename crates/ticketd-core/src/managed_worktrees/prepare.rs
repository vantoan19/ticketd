//! Fill and save the verified checkout of a Ticket, Plan, or delegated Agent.

use std::{
    io,
    path::Path,
    process::{Command, Output},
};

use rusqlite::OptionalExtension;
use uuid::Uuid;

use super::{
    ManagedWorktree, MarkedGit, NewManagedWorktree, StoredWorktree, WorktreeOwner, error, output,
    removal,
};
use crate::{Error, Workspace, git::Hooks};

/// A commit linked as evidence on a Ticket. The order of the supplied slice
/// determines the order in which the commits are brought into the worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedCommit {
    /// Full Git commit ID.
    pub sha: String,
    pub ticket: String,
    pub computer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedWorktree {
    Ready(ManagedWorktree),
    NotYet(WorktreePrepareBlocker),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreePrepareBlocker {
    CommitMissing {
        ticket: String,
        computer: Option<String>,
    },
    Clash {
        tickets: Vec<String>,
    },
    NoGit,
    DiskNearlyFull {
        free: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedWorktree {
    Committed { sha: String },
    NothingToCommit,
}

impl Workspace {
    /// Find or restore the owner's worktree and bring in ordered linked commits.
    /// Use the supplied starting ref when creating the branch for the first time.
    /// Git work runs outside any Workspace write transaction.
    pub fn prepare_worktree(
        &mut self,
        owner: &WorktreeOwner,
        id: Uuid,
        source: &Path,
        options: &NewManagedWorktree,
        linked: &[LinkedCommit],
    ) -> Result<PreparedWorktree, Error> {
        if matches!(owner, WorktreeOwner::Chat(_)) {
            return Err(error(
                "prepare linked work in a Ticket, Plan, or delegated Agent's worktree",
            ));
        }
        for change in linked {
            if !full_object_id(&change.sha) || change.ticket.trim().is_empty() {
                return Err(error(
                    "supply a full linked commit ID and its Ticket reference",
                ));
            }
        }
        let Some((project, source)) = self.registered_worktree_source(source)? else {
            return Err(error("choose an available registered Project checkout"));
        };
        if !has_git_checkout(&source)? {
            return Ok(PreparedWorktree::NotYet(WorktreePrepareBlocker::NoGit));
        }

        let worktree = match self.prepare_owned_worktree(owner, id, &source, options) {
            Err(Error::WorktreeDiskNearlyFull { free }) => {
                return Ok(PreparedWorktree::NotYet(
                    WorktreePrepareBlocker::DiskNearlyFull { free },
                ));
            }
            result => result?,
        };
        let claim = self.claim_managed_worktree_removal(worktree.id)?;
        let stored = self.verified_agent_worktree(worktree.id, &claim)?;
        if stored.owner.as_ref() != Some(owner) || stored.worktree.project_id != project.id {
            return Err(error(
                "the saved worktree belongs to another owner or Project",
            ));
        }
        let git = CheckoutGit::new(&stored, &claim);
        let head = git.head()?;

        let mut available = Vec::with_capacity(linked.len());
        for change in linked {
            let Some(sha) = git.resolve_linked_commit(&change.sha)? else {
                return Ok(PreparedWorktree::NotYet(
                    WorktreePrepareBlocker::CommitMissing {
                        ticket: change.ticket.clone(),
                        computer: change.computer.clone(),
                    },
                ));
            };
            available.push((change.ticket.as_str(), sha));
        }

        // Build the complete result from Git objects. None of these merges uses
        // the checkout index or publishes a ref. A later clash leaves the entire
        // worktree at its original tip, including any work saved on an earlier run.
        let mut next = head.clone();
        for (index, (ticket, sha)) in available.iter().enumerate() {
            if git.is_ancestor(sha, &next)? {
                continue;
            }
            if git.is_ancestor(&next, sha)? {
                next.clone_from(sha);
                continue;
            }
            let Some(tree) = git.merge_tree(&next, sha)? else {
                let mut tickets = Vec::new();
                for (earlier, commit) in &available[..index] {
                    if earlier != ticket
                        && !tickets.iter().any(|label| label == earlier)
                        && git.merge_tree(commit, sha)?.is_none()
                    {
                        tickets.push((*earlier).to_owned());
                    }
                }
                if tickets.is_empty() {
                    tickets.push(self.worktree_clash_label(owner, &stored.worktree.branch)?);
                }
                if !tickets.iter().any(|label| label == ticket) {
                    tickets.push((*ticket).to_owned());
                }
                return Ok(PreparedWorktree::NotYet(WorktreePrepareBlocker::Clash {
                    tickets,
                }));
            };
            next = git.merge_commit(&tree, &next, sha, ticket)?;
        }

        if next != head {
            if !git
                .checked(
                    &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
                    "could not inspect the managed worktree",
                )?
                .stdout
                .is_empty()
            {
                return Err(error(
                    "the managed worktree has unsaved changes. Save them before bringing in linked work",
                ));
            }
            git.require_branch(&stored)?;
            if git.head()? != head {
                return Err(error(
                    "the managed branch changed during preparation. Retry",
                ));
            }
            git.mutate(
                &[
                    "merge",
                    "--ff-only",
                    "--no-autostash",
                    "--no-overwrite-ignore",
                    "--no-edit",
                    "--",
                    &next,
                ],
                "could not bring linked work into the worktree",
            )?;
        }
        Ok(PreparedWorktree::Ready(worktree))
    }

    /// Commit the editing Agent's working changes on its recorded branch.
    /// A clean worktree is a successful no-op, including on a retry after commit.
    /// Shares the folder with the app of the Agent that is giving its result.
    pub fn save_worktree(&self, id: Uuid, message: &str) -> Result<SavedWorktree, Error> {
        let message = message.trim();
        if message.is_empty() {
            return Err(error("enter a message for the saved commit"));
        }
        let path = self
            .stored_worktree(id)?
            .ok_or_else(|| error("the worktree is no longer recorded"))?
            .worktree
            .path;
        let claim = self.acquire_managed_worktree_use(&path)?.ok_or_else(|| {
            error("the managed worktree changed or is unavailable. Prepare it again")
        })?;
        let stored = self.verified_agent_worktree(id, &claim)?;
        let git = CheckoutGit::new(&stored, &claim);
        git.mutate(
            &["add", "--all"],
            "could not stage the managed worktree changes",
        )?;
        let changed = git.run(&["diff", "--cached", "--quiet", "--no-ext-diff"])?;
        match changed.status.code() {
            Some(0) => return Ok(SavedWorktree::NothingToCommit),
            Some(1) => {}
            _ => return Err(git_error("could not inspect changes to save", &changed)),
        }
        git.require_branch(&stored)?;
        git.mutate(
            &["commit", "--no-gpg-sign", "-m", message],
            "could not save the managed worktree changes",
        )?;
        Ok(SavedWorktree::Committed { sha: git.head()? })
    }

    fn verified_agent_worktree(
        &self,
        id: Uuid,
        claim: &dyn MarkedGit,
    ) -> Result<StoredWorktree, Error> {
        let stored = self
            .stored_worktree(id)?
            .ok_or_else(|| error("the worktree is no longer recorded"))?;
        if !matches!(stored.hooks(), Hooks::Off) {
            return Err(error(
                "this worktree is not owned by a Ticket, Plan, or delegated Agent",
            ));
        }
        if !stored.ready
            || stored.creation.restoring.is_some()
            || stored.creation.removing_branch.is_some()
            || !stored.worktree.still_at_original_folder(&stored.creation)
        {
            return Err(error(
                "the managed worktree changed or is unavailable. Prepare it again",
            ));
        }
        CheckoutGit::new(&stored, claim).require_branch(&stored)?;
        Ok(stored)
    }

    fn worktree_clash_label(&self, owner: &WorktreeOwner, branch: &str) -> Result<String, Error> {
        if let WorktreeOwner::Ticket(id) = owner
            && let Some(reference) = self
                .connection
                .query_row("SELECT reference FROM tickets WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .optional()?
        {
            return Ok(reference);
        }
        Ok(branch.to_owned())
    }
}

fn full_object_id(sha: &str) -> bool {
    matches!(sha.len(), 40 | 64) && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn has_git_checkout(source: &Path) -> Result<bool, Error> {
    let probe = crate::git::command(source, Hooks::Off)
        .and_then(|mut git| git.args(["rev-parse", "--is-inside-work-tree"]).output());
    match probe {
        Ok(result) if result.status.success() => Ok(output(&result)? == "true"),
        Ok(result) if result.stderr.starts_with(b"fatal: not a git repository") => Ok(false),
        Ok(result) => Err(git_error("could not verify the Project checkout", &result)),
        Err(cause) if cause.kind() == io::ErrorKind::NotFound && source.is_dir() => Ok(false),
        Err(cause) => Err(cause.into()),
    }
}

fn git_error(action: &str, result: &Output) -> Error {
    let details = if result.stderr.is_empty() {
        &result.stdout
    } else {
        &result.stderr
    };
    error(format!(
        "{action}: {}",
        String::from_utf8_lossy(details).trim()
    ))
}

fn checked_output(result: Output, action: &str) -> Result<Output, Error> {
    if !result.status.success() {
        return Err(git_error(action, &result));
    }
    Ok(result)
}

struct CheckoutGit<'a> {
    path: &'a Path,
    hooks: Hooks,
    claim: &'a dyn MarkedGit,
}

impl<'a> CheckoutGit<'a> {
    fn new(stored: &'a StoredWorktree, claim: &'a dyn MarkedGit) -> Self {
        Self {
            path: &stored.worktree.path,
            hooks: stored.hooks(),
            claim,
        }
    }

    fn command(&self) -> io::Result<Command> {
        crate::git::command(self.path, self.hooks).map(|mut git| {
            git.env("GIT_NO_LAZY_FETCH", "1").args([
                "-c",
                "maintenance.auto=false",
                "-c",
                "gc.auto=0",
                "-c",
                "submodule.recurse=false",
            ]);
            git
        })
    }

    fn run(&self, args: &[&str]) -> Result<Output, Error> {
        Ok(self.command()?.args(args).output()?)
    }

    fn checked(&self, args: &[&str], action: &str) -> Result<Output, Error> {
        checked_output(self.run(args)?, action)
    }

    fn mutate(&self, args: &[&str], action: &str) -> Result<Output, Error> {
        let result = self.claim.run_git(self.command()?.args(args))?;
        checked_output(result, action)
    }

    fn head(&self) -> Result<String, Error> {
        let result = self.checked(
            &["rev-parse", "--verify", "HEAD"],
            "could not read the managed branch tip",
        )?;
        Ok(output(&result)?.to_owned())
    }

    fn require_branch(&self, stored: &StoredWorktree) -> Result<(), Error> {
        let expected = format!("refs/heads/{}", stored.worktree.branch);
        let branch = self.run(&["symbolic-ref", "--quiet", "HEAD"])?;
        if !branch.status.success() || output(&branch)? != expected {
            return Err(error(
                "switch the worktree back to its recorded branch before continuing",
            ));
        }
        if let Some(admin) = &stored.creation.admin {
            removal::check_git_activity(&stored.creation, &admin.path, &expected)
                .map_err(|_| error("finish the Git operation or release the Git lock in the managed worktree, then retry"))?;
        }
        Ok(())
    }

    fn local_commit(&self, sha: &str) -> Result<Option<String>, Error> {
        let expr = format!("{sha}^{{commit}}");
        let result = self.run(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &expr,
        ])?;
        match result.status.code() {
            Some(0) => {
                let resolved = output(&result)?;
                Ok(resolved
                    .eq_ignore_ascii_case(sha)
                    .then(|| resolved.to_owned()))
            }
            Some(1) => Ok(None),
            _ => Err(git_error("could not resolve the linked commit", &result)),
        }
    }

    fn resolve_linked_commit(&self, sha: &str) -> Result<Option<String>, Error> {
        if let Some(sha) = self.local_commit(sha)? {
            return Ok(Some(sha));
        }
        let remotes = self.checked(&["remote"], "could not read the Project's Git remotes")?;
        let names: Vec<_> = output(&remotes)?.lines().collect();
        let remote = if names.contains(&"origin") {
            "origin"
        } else if names.contains(&"upstream") {
            "upstream"
        } else if let [name] = names.as_slice() {
            name
        } else {
            return Ok(None);
        };
        // Fetch only this object and its history. With no destination ref,
        // empty ref mapping and no FETCH_HEAD, the personal checkout sees no
        // side effects on its refs or index.
        self.claim.run_git(self.command()?.args([
            "fetch",
            "--no-tags",
            "--no-prune",
            "--no-prune-tags",
            "--no-recurse-submodules",
            "--no-auto-maintenance",
            "--no-write-commit-graph",
            "--no-write-fetch-head",
            "--refmap=",
            "--",
            remote,
            sha,
        ]))?;
        self.local_commit(sha)
    }

    fn is_ancestor(&self, earlier: &str, later: &str) -> Result<bool, Error> {
        let result = self.run(&["merge-base", "--is-ancestor", earlier, later])?;
        match result.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(git_error(
                "could not compare the linked commit to the managed branch",
                &result,
            )),
        }
    }

    fn merge_tree(&self, head: &str, incoming: &str) -> Result<Option<String>, Error> {
        let result = self.run(&[
            "merge-tree",
            "--write-tree",
            "--no-messages",
            head,
            incoming,
        ])?;
        match result.status.code() {
            Some(0) => Ok(Some(output(&result)?.to_owned())),
            Some(1) => Ok(None),
            _ => Err(git_error(
                "could not plan the merge of linked work",
                &result,
            )),
        }
    }

    fn merge_commit(
        &self,
        tree: &str,
        head: &str,
        incoming: &str,
        ticket: &str,
    ) -> Result<String, Error> {
        let result = self.checked(
            &[
                "commit-tree",
                tree,
                "-p",
                head,
                "-p",
                incoming,
                "--no-gpg-sign",
                "-m",
                &format!("Bring in work linked on {ticket}"),
            ],
            "could not prepare the merge commit",
        )?;
        Ok(output(&result)?.to_owned())
    }
}
