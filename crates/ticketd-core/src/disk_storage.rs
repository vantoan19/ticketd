//! Device-local folders that ticketd created and can safely reclaim.

mod cleanup;
mod inventory;
mod migration;
mod scratch;

pub(crate) use cleanup::{CleanupEligibility, WorktreeSpaceProbe, format_free_space};
pub(crate) use inventory::Inspection;
pub use inventory::{StorageRow, StorageSnapshot};
pub(crate) use scratch::scratch_id;

use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Workspace, WorktreeRemovalBlocker};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "disk-storage-inventory",
            requires: &["managed-worktrees-owners"],
            apply: migration::migrate,
            tables: &[Table::omitted(
                "disk_storage_measurements",
                "last measured sizes and reclaimable space on this computer",
                Unchanged,
            )],
        },
        Migration {
            id: "disk-storage-cleanup",
            requires: &["disk-storage-inventory"],
            apply: migration::migrate_cleanup,
            tables: &[
                Table::omitted(
                    "disk_storage_ticket_times",
                    "local Ticket finish and open times",
                    Unchanged,
                ),
                Table::omitted(
                    "disk_storage_plan_times",
                    "local Plan completion times",
                    Unchanged,
                ),
                Table::omitted(
                    "disk_storage_worktree_preferences",
                    "worktrees kept on this computer",
                    Unchanged,
                ),
                Table::omitted(
                    "disk_storage_cleanup_pass",
                    "local cleanup throttle",
                    Unchanged,
                ),
            ],
        },
    ],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum StorageItem {
    Worktree(Uuid),
    ChatFolder(Uuid),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageDepth {
    BuildFiles,
    Everything,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Deserialize, Serialize)]
pub struct StorageReview {
    pub depth: StorageDepth,
    pub entries: Vec<StorageEntryReview>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Deserialize, Serialize)]
pub struct StorageEntryReview {
    pub item: StorageItem,
    pub removal_depth: Option<StorageDepth>,
    pub bytes: Option<u64>,
    pub removed_paths: Vec<String>,
    pub kept_paths: Vec<String>,
    /// Why the full folder stays, including when its build directories can go.
    pub blocker: Option<WorktreeRemovalBlocker>,
    pub fingerprint: Option<String>,
}

impl StorageEntryReview {
    pub(crate) fn new(item: StorageItem) -> Self {
        Self {
            item,
            removal_depth: None,
            bytes: None,
            removed_paths: Vec::new(),
            kept_paths: Vec::new(),
            blocker: None,
            fingerprint: None,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StorageFreed {
    Freed {
        item: StorageItem,
        bytes: u64,
    },
    Stayed {
        item: StorageItem,
        blocker: WorktreeRemovalBlocker,
    },
    ReviewAgain {
        item: StorageItem,
    },
    Failed {
        item: StorageItem,
    },
}

impl Workspace {
    pub fn storage_folder(&self, item: StorageItem) -> Result<Option<std::path::PathBuf>, Error> {
        match item {
            StorageItem::Worktree(id) => Ok(self
                .managed_worktree(id)?
                .filter(|worktree| worktree.availability == crate::WorktreeAvailability::Available)
                .map(|worktree| worktree.path)),
            StorageItem::ChatFolder(id) => self.chat_storage_path(id),
        }
    }

    pub fn review_storage(
        &self,
        items: &[StorageItem],
        depth: StorageDepth,
    ) -> Result<StorageReview, Error> {
        let mut seen = std::collections::HashSet::new();
        let entries = items
            .iter()
            .copied()
            .filter(|item| seen.insert(*item))
            .map(|item| match item {
                StorageItem::Worktree(id) => self.review_worktree_storage(id, depth),
                StorageItem::ChatFolder(id) => self.review_chat_storage(id, depth),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(StorageReview { depth, entries })
    }

    pub fn free_storage(&mut self, review: &StorageReview) -> Result<Vec<StorageFreed>, Error> {
        let mut seen = std::collections::HashSet::new();
        Ok(review
            .entries
            .iter()
            .filter(|entry| seen.insert(entry.item))
            .map(|entry| {
                let item = entry.item;
                let Some(fingerprint) = &entry.fingerprint else {
                    return StorageFreed::Stayed {
                        item,
                        blocker: entry.blocker.unwrap_or(WorktreeRemovalBlocker::Unverified),
                    };
                };
                let result = match item {
                    StorageItem::Worktree(id) => {
                        self.free_worktree_storage(id, review.depth, fingerprint)
                    }
                    StorageItem::ChatFolder(id) => {
                        self.free_chat_storage(id, review.depth, fingerprint)
                    }
                };
                result.unwrap_or_else(|error| {
                    tracing::warn!(
                        error_kind = error.kind().code(),
                        "storage removal did not complete"
                    );
                    StorageFreed::Failed { item }
                })
            })
            .collect())
    }
}
