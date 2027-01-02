//! Device-local ownership of recoverable checkouts.

use std::path::Path;

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ManagedWorktree, NewManagedWorktree, RECORDS, StoredWorktree, error};
use crate::{Error, Workspace, git::Hooks};

/// The record this worktree was made for. Other Chats can also use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum WorktreeOwner {
    Chat(String),
    Ticket(String),
    Plan(String),
    Delegate(String),
}

impl WorktreeOwner {
    pub(super) fn decode(kind: &str, id: Option<String>) -> Result<Option<Self>, Error> {
        Ok(match (kind, id) {
            ("chat", None) => None,
            ("chat", Some(id)) => Some(Self::Chat(id)),
            ("ticket", Some(id)) => Some(Self::Ticket(id)),
            ("plan", Some(id)) => Some(Self::Plan(id)),
            ("delegate", Some(id)) => Some(Self::Delegate(id)),
            _ => return Err(error("the saved worktree owner is invalid")),
        })
    }

    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Chat(_) => "chat",
            Self::Ticket(_) => "ticket",
            Self::Plan(_) => "plan",
            Self::Delegate(_) => "delegate",
        }
    }

    pub(super) fn id(&self) -> &str {
        match self {
            Self::Chat(id) | Self::Ticket(id) | Self::Plan(id) | Self::Delegate(id) => id,
        }
    }

    fn ticket_id(&self) -> Option<&str> {
        match self {
            Self::Ticket(id) => Some(id),
            Self::Chat(_) | Self::Plan(_) | Self::Delegate(_) => None,
        }
    }

    pub(super) fn one_worktree(&self) -> bool {
        match self {
            Self::Ticket(_) | Self::Plan(_) => true,
            Self::Chat(_) | Self::Delegate(_) => false,
        }
    }
}

impl StoredWorktree {
    /// A Ticket or Plan has no one to choose another folder, so once ticketd has
    /// finished removing its checkout, its branch is taken as it is now.
    pub(super) fn can_start_again(&self) -> bool {
        self.owner.as_ref().is_some_and(WorktreeOwner::one_worktree)
            && self.creation.removed_branch.is_some()
            && self.creation.removing_branch.is_none()
    }

    pub(super) fn hooks(&self) -> Hooks {
        match self.owner.as_ref() {
            Some(
                WorktreeOwner::Ticket(_) | WorktreeOwner::Plan(_) | WorktreeOwner::Delegate(_),
            ) => Hooks::Off,
            Some(WorktreeOwner::Chat(_)) | None => Hooks::On,
        }
    }
}

pub(super) fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE managed_worktrees ADD COLUMN owner_kind TEXT NOT NULL DEFAULT 'chat';
         ALTER TABLE managed_worktrees ADD COLUMN owner_id TEXT;
         ALTER TABLE managed_worktrees ADD COLUMN owner_root TEXT;
         UPDATE managed_worktrees SET owner_id = (
           SELECT cw.chat_id FROM chat_worktrees cw JOIN chats c ON c.id = cw.chat_id
           WHERE cw.worktree_id = managed_worktrees.id
           ORDER BY c.created_at, cw.chat_id LIMIT 1
         );
         CREATE UNIQUE INDEX managed_worktrees_single_owner
         ON managed_worktrees (owner_kind, owner_id, owner_root)
         WHERE owner_kind IN ('ticket', 'plan');",
    )?;
    Ok(())
}

impl Workspace {
    /// Return the durable owner, if a worktree has been assigned to one.
    pub fn managed_worktree_owner(&self, id: Uuid) -> Result<Option<WorktreeOwner>, Error> {
        Ok(self.stored_worktree(id)?.and_then(|stored| stored.owner))
    }

    fn worktree_for_single_owner(
        &self,
        owner: &WorktreeOwner,
    ) -> Result<Option<StoredWorktree>, Error> {
        if !owner.one_worktree() {
            return Err(error("only a Ticket or Plan has one worktree"));
        }
        let Some(root) = self.canonical_worktree_root()? else {
            return Ok(None);
        };
        self.connection
            .query_row(
                &format!("{RECORDS} WHERE owner_kind IN ('ticket', 'plan') AND owner_kind = ?1 AND owner_id = ?2 AND owner_root = ?3"),
                params![owner.kind(), owner.id(), super::path_text(&root)?],
                StoredWorktree::read,
            )
            .optional()?
            .map(StoredWorktree::decode)
            .transpose()
    }

    /// The ID a Ticket or Plan's checkout has in this Workspace, starting from its
    /// usual one. A record made for another Workspace folder is history, so this
    /// Workspace takes an ID of its own and leaves that record alone (ADR 0088).
    pub(crate) fn local_worktree_id(&self, mut id: Uuid) -> Result<Uuid, Error> {
        let root = self.worktree_root()?;
        while self
            .stored_worktree(id)?
            .is_some_and(|stored| stored.worktree.path.parent() != Some(root.as_path()))
        {
            id = Uuid::new_v5(&id, root.as_os_str().as_encoded_bytes());
        }
        Ok(id)
    }

    /// The local path of a Ticket or Plan's existing checkout, without starting it.
    pub fn owned_worktree_path(
        &self,
        owner: &WorktreeOwner,
    ) -> Result<Option<std::path::PathBuf>, Error> {
        Ok(self
            .worktree_for_single_owner(owner)?
            .filter(|stored| stored.ready)
            .map(|stored| stored.worktree.path))
    }

    /// Resume an existing Ticket or Plan checkout when a caller needs its folder.
    pub fn restore_owned_worktree(
        &self,
        owner: &WorktreeOwner,
    ) -> Result<Option<ManagedWorktree>, Error> {
        self.worktree_for_single_owner(owner)?
            .filter(|stored| stored.ready)
            .map(|stored| self.restore_managed_worktree(stored.worktree.id))
            .transpose()
    }

    /// Reserve once, then prepare the saved checkout for this owner. If two
    /// windows ask at the same time, they both get the Ticket or Plan's checkout.
    pub fn prepare_owned_worktree(
        &mut self,
        owner: &WorktreeOwner,
        id: Uuid,
        source: &Path,
        options: &NewManagedWorktree,
    ) -> Result<ManagedWorktree, Error> {
        if owner.id().trim().is_empty() {
            return Err(error("choose a worktree owner"));
        }
        let root = self.worktree_root()?;
        let _lock = Self::lock_worktree_creation(&root)?;
        let (stored, space_checked) = if owner.one_worktree()
            && let Some(stored) = self.worktree_for_single_owner(owner)?
        {
            (stored, false)
        } else if let Some(stored) = self.stored_worktree(id)? {
            if stored.owner.as_ref() != Some(owner) {
                return Err(Error::RequestConflict(id.to_string()));
            }
            stored.match_request(source, owner.ticket_id(), options)?;
            (stored, false)
        } else {
            (
                self.reserve_worktree(&root, id, source, owner.ticket_id(), options, Some(owner))?,
                true,
            )
        };
        if self
            .registered_worktree_source(source)?
            .is_none_or(|(project, _)| project.id != stored.worktree.project_id)
        {
            return Err(error("the saved worktree belongs to another Project"));
        }
        self.ensure_worktree_checkout(&root, stored, space_checked)
    }

    pub(super) fn validate_new_worktree_owner(
        &self,
        owner: Option<&WorktreeOwner>,
        ticket_id: Option<&str>,
    ) -> Result<(), Error> {
        match owner {
            Some(WorktreeOwner::Ticket(id)) if Some(id.as_str()) != ticket_id => Err(error(
                "choose a non-trashed Ticket in the registered Project",
            )),
            Some(WorktreeOwner::Plan(id)) => {
                self.show_plan_overview(id)?;
                Ok(())
            }
            Some(
                WorktreeOwner::Chat(_) | WorktreeOwner::Ticket(_) | WorktreeOwner::Delegate(_),
            )
            | None => Ok(()),
        }
    }
}
