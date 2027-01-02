use std::{fs::File, io, path::Path};

use chrono::{DateTime, Duration, Utc};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{StorageDepth, StorageFreed, StorageItem};
use crate::{Error, Workspace, managed_worktrees::error};

const GRACE: Duration = Duration::days(7);
const INTERVAL: Duration = Duration::hours(1);
const MIN_FREE_BYTES: u64 = 5_000_000_000;

pub(crate) type WorktreeSpaceProbe = Box<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CleanupEligibility {
    finished_since: i64,
    owner_revision: i64,
    keep_revision: i64,
}

pub(crate) fn format_free_space(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        let hundredths = bytes / 10_000_000;
        if hundredths.is_multiple_of(100) {
            format!("{} GB", hundredths / 100)
        } else {
            format!("{}.{:02} GB", hundredths / 100, hundredths % 100)
        }
    } else if bytes >= 1_000_000 {
        format!("{} MB", bytes / 1_000_000)
    } else {
        format!("{bytes} bytes")
    }
}

pub(super) fn cleanup_date(finished_since: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp_millis(finished_since)?.checked_add_signed(GRACE)
}

impl Workspace {
    /// Substitute the available bytes at the worktree destination for a
    /// disposable Workspace. The normal path measures its actual volume.
    #[doc(hidden)]
    pub fn with_worktree_space_probe(
        mut self,
        probe: impl Fn(&Path) -> io::Result<u64> + Send + Sync + 'static,
    ) -> Self {
        self.worktree_space_probe = Some(Box::new(probe));
        self
    }

    /// Actual desktop navigation, including reopening a ticket after removal.
    /// Merely reading a Ticket via CLI, refresh, or list never calls this.
    pub fn record_ticket_opened(
        &mut self,
        reference: &str,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        self.connection.execute(
            "INSERT INTO disk_storage_ticket_times(id, opened_at)
               SELECT id, ?2 FROM tickets WHERE reference = ?1 AND status IN ('Done', 'Canceled', 'Duplicate')
               ON CONFLICT(id) DO UPDATE SET
                 opened_at = MAX(COALESCE(opened_at, excluded.opened_at), excluded.opened_at),
                 revision = revision + 1",
            params![reference, now.timestamp_millis()],
        )?;
        Ok(())
    }

    /// Called by the Plan report acceptance transition on this computer.
    pub fn record_plan_report_accepted(
        &mut self,
        plan_id: &str,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        self.connection.execute(
            "INSERT INTO disk_storage_plan_times(id, accepted_at)
               SELECT id, ?2 FROM plans WHERE id = ?1
               ON CONFLICT(id) DO UPDATE SET accepted_at = excluded.accepted_at, revision = revision + 1
               WHERE accepted_at IS NULL",
            params![plan_id, now.timestamp_millis()],
        )?;
        Ok(())
    }

    /// An undone acceptance: the Plan's worktree stays.
    pub(crate) fn forget_plan_report_accepted(&mut self, plan_id: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE disk_storage_plan_times SET accepted_at = NULL, revision = revision + 1
              WHERE id = ?1 AND accepted_at IS NOT NULL",
            [plan_id],
        )?;
        Ok(())
    }

    pub fn keep_worktree(&mut self, id: Uuid, keep: bool) -> Result<(), Error> {
        self.connection.execute(
            "INSERT INTO disk_storage_worktree_preferences(id, keep)
               SELECT id, ?2 FROM disk_storage_worktree_policy WHERE id = ?1
               ON CONFLICT(id) DO UPDATE SET keep = excluded.keep, revision = revision + 1
               WHERE keep != excluded.keep",
            params![id.to_string(), keep],
        )?;
        Ok(())
    }

    pub(crate) fn record_worktree_chosen_for_chat(&mut self, id: Uuid) -> Result<(), Error> {
        self.connection.execute(
            "INSERT INTO disk_storage_worktree_preferences(id, chosen_for_chat) VALUES (?1, 1)
               ON CONFLICT(id) DO UPDATE SET chosen_for_chat = 1",
            [id.to_string()],
        )?;
        Ok(())
    }

    /// Runs from the desktop maintenance pass. SQLite reserves the hourly slot
    /// before inspecting any folder, and there is no transaction over disk I/O.
    /// Returns false when this hour's pass belongs to an earlier call or another
    /// process, so that a caller can tell a completed pass from a skipped one.
    pub fn tidy_storage(&mut self, now: DateTime<Utc>) -> Result<bool, Error> {
        let cutoff = now
            .timestamp_millis()
            .saturating_sub(INTERVAL.num_milliseconds());
        let recent: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM disk_storage_cleanup_pass WHERE started_at > ?1)",
            [cutoff],
            |row| row.get(0),
        )?;
        if recent {
            return Ok(false);
        }
        let lock = self.storage_cleanup_lock()?;
        if let Err(cause) = fs2::FileExt::try_lock_exclusive(&lock) {
            if cause.kind() == io::ErrorKind::WouldBlock
                || cause.raw_os_error() == fs2::lock_contended_error().raw_os_error()
            {
                return Ok(false);
            }
            return Err(cause.into());
        }
        if self.connection.execute(
            "INSERT INTO disk_storage_cleanup_pass(singleton, started_at)
               VALUES (1, ?1) ON CONFLICT(singleton) DO UPDATE SET started_at = excluded.started_at
               WHERE started_at <= ?2",
            params![now.timestamp_millis(), cutoff],
        )? == 0
        {
            return Ok(false);
        }

        for id in self.finished_worktree_candidates(Some(now))? {
            self.tidy_finished_worktree(id, Some(now))?;
        }
        for row in self.storage()?.rows {
            if let StorageItem::ChatFolder(id) = row.item
                && let Err(cause) = self.tidy_empty_chat_folder(id)
            {
                tracing::warn!(
                    error_kind = cause.kind().code(),
                    "scratch folder cleanup did not complete"
                );
            }
        }
        Ok(true)
    }

    pub(crate) fn check_worktree_space(&self, root: &Path) -> Result<(), Error> {
        let measure = || -> Result<u64, Error> {
            let result = match self.worktree_space_probe.as_ref() {
                Some(probe) => probe(root),
                None => fs2::available_space(root),
            };
            result.map_err(|cause| {
                error(format!("could not check free space for worktrees: {cause}"))
            })
        };
        let mut free = measure()?;
        if free >= MIN_FREE_BYTES {
            return Ok(());
        }

        let lock = self.storage_cleanup_lock()?;
        fs2::FileExt::lock_exclusive(&lock)?;
        free = measure()?;
        if free >= MIN_FREE_BYTES {
            return Ok(());
        }
        // Creation has already resolved its canonical root. Only verified
        // children of this Workspace's root can pass the review and claim.
        for id in self.finished_worktree_candidates(None)? {
            if self.tidy_finished_worktree(id, None)? {
                free = measure()?;
                if free >= MIN_FREE_BYTES {
                    return Ok(());
                }
            }
        }
        // Free space may change independently of this pass.
        free = measure()?;
        if free < MIN_FREE_BYTES {
            return Err(Error::WorktreeDiskNearlyFull { free });
        }
        Ok(())
    }

    fn storage_cleanup_lock(&self) -> Result<File, Error> {
        let mut path = self.file_path()?.into_os_string();
        path.push(".storage-cleanup.lock");
        Ok(File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?)
    }

    fn finished_worktree_candidates(&self, now: Option<DateTime<Utc>>) -> Result<Vec<Uuid>, Error> {
        let mut candidates = self.connection.prepare_cached(
            "SELECT id FROM disk_storage_worktree_policy
             WHERE keep = 0 AND finished_since IS NOT NULL AND (?1 IS NULL OR finished_since <= ?1)
             ORDER BY finished_since, id",
        )?;
        let cutoff = now.map(|now| {
            now.timestamp_millis()
                .saturating_sub(GRACE.num_milliseconds())
        });
        candidates
            .query_map([cutoff], |row| row.get::<_, String>(0))?
            .map(|id| Uuid::parse_str(&id?).map_err(|_| error("invalid worktree ID")))
            .collect()
    }

    pub(crate) fn cleanup_eligibility(
        &self,
        id: Uuid,
    ) -> Result<Option<CleanupEligibility>, Error> {
        Ok(self.connection.query_row(
            "SELECT finished_since, owner_revision, keep_revision FROM disk_storage_worktree_policy
             WHERE id = ?1 AND keep = 0 AND finished_since IS NOT NULL",
            [id.to_string()],
            |row| Ok(CleanupEligibility {
                finished_since: row.get(0)?,
                owner_revision: row.get(1)?,
                keep_revision: row.get(2)?,
            }),
        ).optional()?)
    }

    fn tidy_finished_worktree(&self, id: Uuid, now: Option<DateTime<Utc>>) -> Result<bool, Error> {
        let Some(eligibility) = self.cleanup_eligibility(id)? else {
            return Ok(false);
        };
        if let Some(now) = now
            && !cleanup_date(eligibility.finished_since).is_some_and(|due| due <= now)
        {
            return Ok(false);
        }
        let item = StorageItem::Worktree(id);
        let mut review = self.review_storage(&[item], StorageDepth::Everything)?;
        let Some(entry) = review.entries.pop() else {
            return Ok(false);
        };
        let Some(fingerprint) = entry.fingerprint else {
            return Ok(false);
        };
        match self.apply_worktree_storage(id, review.depth, &fingerprint, Some(&eligibility)) {
            Ok(StorageFreed::Freed { .. }) => Ok(true),
            Ok(_) => Ok(false),
            Err(cause) => {
                tracing::warn!(
                    error_kind = cause.kind().code(),
                    "finished worktree cleanup did not complete"
                );
                Ok(false)
            }
        }
    }
}
