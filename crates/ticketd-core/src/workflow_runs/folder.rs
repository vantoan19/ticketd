//! The folder an Agent at a step works in, made and filled before the start and saved
//! after it. All of this runs Git, so never under the Workspace's write lock.

use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::git::{Hooks, command};
use crate::managed_worktrees::WorktreeOwner;
use crate::{
    ChangeTarget, Error, EvidenceInput, EvidenceKind, LinkedCommit, NewManagedWorktree,
    PreparedWorktree, SavedWorktree, StepAccess, Ticket, Workspace, WorktreeAvailability,
    WorktreePrepareBlocker,
};

use super::step::Reason;

/// What one start works in.
pub(super) struct Prepared {
    pub(super) folder: String,
    /// The ticket's own worktree, which ticketd saves. `None` is a folder that is not
    /// ticketd's to commit: the Project's, or the empty one of a ticket without a Project.
    pub(super) worktree: Option<Uuid>,
    pub(super) branch: Option<String>,
    pub(super) head: Option<String>,
    /// How the folder read before the start, for an Agent that may not change files.
    pub(super) baseline: Option<String>,
    /// A Project folder without Git: what changes in it cannot be compared.
    pub(super) unchecked: bool,
}

pub(super) enum Preparation {
    Ready(Prepared),
    /// Why the Agent can't start, as a reason the ticket offers help for, and the words.
    Blocked(Option<Reason>, String),
    /// Something else is using the ticket's folder: these Chats, or a terminal.
    Held(Vec<String>),
}

fn folder_id(ticket: &str) -> Uuid {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("ticket-folder:{ticket}").as_bytes(),
    )
}

/// The trimmed output of a successful read-only Git command in `folder`.
fn git(folder: &Path, arguments: &[&str]) -> Option<String> {
    let output = command(folder, Hooks::Off)
        .ok()?
        .args(arguments)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn is_checkout(folder: &Path) -> bool {
    git(folder, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Some("true")
}

fn full_object_id(sha: &str) -> bool {
    matches!(sha.len(), 40 | 64) && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The Project's folder on this computer. `Err` says why there is none to work in.
pub(super) fn project_folder(
    workspace: &Workspace,
    ticket: &Ticket,
) -> Result<Result<Option<PathBuf>, String>, Error> {
    let Some(id) = &ticket.project_id else {
        return Ok(Ok(None));
    };
    let project = workspace
        .list_projects()?
        .into_iter()
        .find(|project| project.id == *id && !project.archived);
    Ok(match project {
        Some(project) if Path::new(&project.path).is_dir() => Ok(Some(PathBuf::from(project.path))),
        Some(project) => Err(format!(
            "The folder of {} is missing on this computer. Register it in the Project.",
            project.name
        )),
        None => Err("The Project of this ticket is archived or gone.".to_owned()),
    })
}

impl Workspace {
    /// The commits linked on the ticket and on those it waited for, oldest ticket first.
    pub(super) fn linked_commits(&self, ticket: &Ticket) -> Result<Vec<LinkedCommit>, Error> {
        let mut linked = Vec::new();
        let waited = ticket
            .prerequisites
            .iter()
            .filter(|item| !item.trashed && !item.unresolved)
            .map(|item| item.reference.as_str());
        // A fix starts where the problem was found: the work of a ticket that waits for this one.
        let waiting = self
            .connection
            .prepare_cached(
                "SELECT t.reference FROM dependencies d
                   JOIN tickets t ON t.id = d.dependent_id AND t.trashed = 0
                   JOIN workflow_steps w ON w.status_id = t.project_status_id
                  WHERE d.blocker_id = ?1 AND json_extract(w.who, '$.kind') = 'nobody'
                  ORDER BY t.number",
            )?
            .query_map([&ticket.id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for reference in waiting
            .iter()
            .map(String::as_str)
            .chain(waited)
            .chain(std::iter::once(ticket.reference.as_str()))
        {
            let mut evidence = self.evidence(reference, 500, 0)?;
            evidence.reverse();
            linked.extend(
                evidence
                    .into_iter()
                    .filter(|item| {
                        item.kind == EvidenceKind::Commit && full_object_id(item.value.trim())
                    })
                    .map(|item| LinkedCommit {
                        sha: item.value.trim().to_owned(),
                        ticket: reference.to_owned(),
                        computer: item.origin.and_then(|origin| origin.device_label),
                    }),
            );
        }
        Ok(linked)
    }

    /// An empty folder beside the Workspace for a ticket without a Project.
    fn empty_step_folder(&self, ticket: &Ticket) -> Result<String, Error> {
        let database = self
            .connection
            .path()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| {
                Error::AutomationRun("the Workspace has no folder on this computer".into())
            })?;
        let folder = PathBuf::from(format!("{database}.steps")).join(&ticket.id);
        std::fs::create_dir_all(&folder)?;
        Ok(folder.to_string_lossy().into_owned())
    }

    /// Finds or makes the folder for a start, and brings in the linked work.
    pub(super) fn prepare_step_folder(
        &mut self,
        ticket: &Ticket,
        access: StepAccess,
    ) -> Result<Preparation, Error> {
        let plain = |folder: String, head: Option<String>| {
            Preparation::Ready(Prepared {
                folder,
                worktree: None,
                branch: None,
                head,
                baseline: None,
                unchecked: false,
            })
        };
        let without_git = |folder: String| {
            Preparation::Ready(Prepared {
                folder,
                worktree: None,
                branch: None,
                head: None,
                baseline: None,
                unchecked: access == StepAccess::Check,
            })
        };
        let project = match project_folder(self, ticket)? {
            Ok(Some(project)) => project,
            Ok(None) => return Ok(plain(self.empty_step_folder(ticket)?, None)),
            Err(words) => {
                return Ok(Preparation::Blocked(Some(Reason::FolderMissing), words));
            }
        };
        let shared = project.to_string_lossy().into_owned();
        if !is_checkout(&project) {
            return Ok(without_git(shared));
        }
        let id = folder_id(&ticket.id);
        let existing = self
            .managed_worktrees()?
            .into_iter()
            .find(|worktree| worktree.id == id);
        if let Some(worktree) = &existing
            && worktree.availability == WorktreeAvailability::Available
            && self.lock_managed_worktree_removal(worktree.id).is_err()
        {
            return Ok(Preparation::Held(super::start::holders(
                &self.connection,
                &worktree.path,
            )?));
        }
        if existing.is_some() {
            self.save_taken_over_work(&ticket.id)?;
        }
        let linked = self.linked_commits(ticket)?;
        // Reading needs no folder of its own while there is no work to look at.
        if access == StepAccess::Read && existing.is_none() && linked.is_empty() {
            let head = git(&project, &["rev-parse", "--verify", "HEAD"]);
            return Ok(plain(shared, head));
        }
        let Some(choices) = self.worktree_branch_choices(&project)? else {
            return Ok(Preparation::Blocked(
                Some(Reason::FolderMissing),
                "This folder is not a registered checkout of the Project.".to_owned(),
            ));
        };
        let branch = match &existing {
            Some(worktree) => worktree.branch.clone(),
            None => {
                let name = format!("ticketd/{}", ticket.reference.to_lowercase());
                let mut branch = name.clone();
                let mut number = 2;
                while choices.local_branches.contains(&branch) {
                    branch = format!("{name}-{number}");
                    number += 1;
                }
                branch
            }
        };
        let options = NewManagedWorktree {
            base_ref: choices.default_ref,
            branch,
        };
        let owner = WorktreeOwner::Ticket(ticket.id.clone());
        let worktree = match self.prepare_worktree(&owner, id, &project, &options, &linked)? {
            PreparedWorktree::Ready(worktree) => worktree,
            PreparedWorktree::NotYet(blocker) => {
                return Ok(match blocker {
                    WorktreePrepareBlocker::CommitMissing {
                        ticket: from,
                        computer,
                    } => {
                        let words = format!(
                            "The work of {from} is on {}. Push its branch, or start the Agent there.",
                            computer.as_deref().unwrap_or("another computer")
                        );
                        Preparation::Blocked(
                            Some(Reason::WorkMissing {
                                ticket: from.clone(),
                                computer,
                            }),
                            words,
                        )
                    }
                    WorktreePrepareBlocker::Clash { tickets } => {
                        let words = format!(
                            "{} change the same lines. Bring them together, then start again.",
                            tickets.join(" and ")
                        );
                        Preparation::Blocked(Some(Reason::WorkClashes { tickets }), words)
                    }
                    WorktreePrepareBlocker::NoGit => without_git(shared),
                    WorktreePrepareBlocker::DiskNearlyFull { .. } => Preparation::Blocked(
                        None,
                        "The disk is nearly full. Free some space, then start again.".to_owned(),
                    ),
                });
            }
        };
        let folder = worktree.path.to_string_lossy().into_owned();
        let head = git(&worktree.path, &["rev-parse", "--verify", "HEAD"]);
        let baseline = match access {
            StepAccess::Edit => None,
            StepAccess::Read | StepAccess::Check => Some(serde_json::to_string(
                &self.capture_change_baseline(&ChangeTarget::Folder {
                    path: worktree.path.clone(),
                })?,
            )?),
        };
        Ok(Preparation::Ready(Prepared {
            folder,
            worktree: Some(worktree.id),
            branch: Some(worktree.branch),
            head,
            baseline,
            unchecked: false,
        }))
    }

    /// Commits what an editing Agent left in the ticket's folder, and returns what to
    /// link on the ticket: the commit and the branch, when the branch moved.
    pub(super) fn save_step_folder(
        &mut self,
        worktree: Uuid,
        started_at: Option<&str>,
        reference: &str,
        agent: &str,
    ) -> Result<Vec<EvidenceInput>, Error> {
        let Some(found) = self
            .managed_worktrees()?
            .into_iter()
            .find(|found| found.id == worktree)
        else {
            return Ok(Vec::new());
        };
        let sha = match self.save_worktree(worktree, &format!("{reference}: work of {agent}"))? {
            SavedWorktree::Committed { sha } => sha,
            SavedWorktree::NothingToCommit => {
                match git(&found.path, &["rev-parse", "--verify", "HEAD"]) {
                    Some(head) if Some(head.as_str()) != started_at => head,
                    _ => return Ok(Vec::new()),
                }
            }
        };
        let evidence = |kind, name: &str, value: &str| EvidenceInput {
            kind,
            name: name.to_owned(),
            value: value.to_owned(),
            editing_agent: Some(agent.to_owned()),
        };
        Ok(vec![
            evidence(EvidenceKind::Commit, &format!("Work of {agent}"), &sha),
            evidence(EvidenceKind::Branch, &found.branch, &found.branch),
        ])
    }
}
