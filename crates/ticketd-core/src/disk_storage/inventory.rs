use std::path::PathBuf;

use chrono::{DateTime, Utc};
use rusqlite::{Row, params};
use serde::Serialize;
use uuid::Uuid;

use super::{StorageItem, cleanup::cleanup_date};
use crate::{Error, Workspace, WorktreeRemovalBlocker, managed_worktrees::error};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct StorageSnapshot {
    pub rows: Vec<StorageRow>,
    pub bytes: u64,
    pub reclaimable_bytes: u64,
    pub unmeasured: usize,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct StorageRow {
    pub item: StorageItem,
    pub owner: String,
    pub branch: Option<String>,
    pub path: PathBuf,
    pub bytes: Option<u64>,
    pub measured_at: Option<DateTime<Utc>>,
    pub last_file_edit: Option<DateTime<Utc>>,
    pub reclaimable_bytes: u64,
    pub blocker: Option<WorktreeRemovalBlocker>,
    pub keep: bool,
    pub cleanup_at: Option<DateTime<Utc>>,
}

pub(crate) struct Inspection {
    pub(crate) bytes: Option<u64>,
    pub(crate) last_file_edit: Option<DateTime<Utc>>,
    pub(crate) reclaimable_bytes: u64,
    pub(crate) blocker: Option<WorktreeRemovalBlocker>,
}

impl Inspection {
    pub(crate) fn blocked(bytes: Option<u64>, blocker: WorktreeRemovalBlocker) -> Self {
        Self {
            bytes,
            last_file_edit: None,
            reclaimable_bytes: 0,
            blocker: Some(blocker),
        }
    }
}

struct Record {
    id: String,
    owner: String,
    branch: Option<String>,
    path: PathBuf,
    bytes: Option<u64>,
    measured_at: Option<String>,
    last_file_edit: Option<String>,
    reclaimable_bytes: u64,
    blocker: Option<String>,
    keep: bool,
    finished_since: Option<i64>,
}

impl Record {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            owner: row.get(1)?,
            branch: row.get(2)?,
            path: row.get::<_, String>(3)?.into(),
            bytes: row.get(4)?,
            measured_at: row.get(5)?,
            last_file_edit: row.get(6)?,
            reclaimable_bytes: row.get::<_, Option<u64>>(7)?.unwrap_or_default(),
            blocker: row.get(8)?,
            keep: row.get(9)?,
            finished_since: row.get(10)?,
        })
    }

    fn into_row(self, item: StorageItem) -> Result<StorageRow, Error> {
        let measured_at = self
            .measured_at
            .map(|timestamp| {
                timestamp
                    .parse()
                    .map_err(|_| error("invalid Storage measurement time"))
            })
            .transpose()?;
        let blocker = self
            .blocker
            .map(|value| serde_json::from_str(&value))
            .transpose()?;
        Ok(StorageRow {
            item,
            owner: self.owner,
            branch: self.branch,
            path: self.path,
            bytes: self.bytes,
            measured_at,
            last_file_edit: self
                .last_file_edit
                .map(|timestamp| {
                    timestamp
                        .parse()
                        .map_err(|_| error("invalid Storage edit time"))
                })
                .transpose()?,
            reclaimable_bytes: self.reclaimable_bytes,
            blocker,
            keep: self.keep,
            cleanup_at: self
                .finished_since
                .filter(|_| !self.keep)
                .and_then(cleanup_date),
        })
    }
}

impl Workspace {
    /// Renders the first view from saved state with no Git, disk walk, or usage-lock lookup.
    pub fn storage(&self) -> Result<StorageSnapshot, Error> {
        self.read(|workspace| {
            let connection = &workspace.connection;
            let mut worktrees = connection.prepare_cached(
                "SELECT w.id,
                    CASE w.owner_kind
                      WHEN 'ticket' THEN COALESCE(t.reference || ' · ' || t.title, 'Ticket')
                      WHEN 'plan' THEN COALESCE(p.name, 'Plan')
                      WHEN 'delegate' THEN 'Delegated Agent'
                      ELSE COALESCE(c.title, 'Untitled Chat')
                    END,
                    w.branch, w.path, m.bytes, m.measured_at, m.last_file_edit, m.reclaimable_bytes, m.blocker,
                    policy.keep, policy.finished_since
                 FROM managed_worktrees w
                 JOIN disk_storage_worktree_policy policy ON policy.id = w.id
                 LEFT JOIN tickets t ON w.owner_kind = 'ticket' AND t.id = w.owner_id
                 LEFT JOIN plans p ON w.owner_kind = 'plan' AND p.id = w.owner_id
                 LEFT JOIN chats c ON w.owner_kind = 'chat' AND c.id = w.owner_id
                 LEFT JOIN disk_storage_measurements m ON m.kind = 'worktree' AND m.id = w.id
                 WHERE w.ready != 0 AND json_extract(w.creation, '$.removed_branch') IS NULL
                 ORDER BY w.id",
            )?;
            let mut rows = worktrees
                .query_map([], Record::read)?
                .map(|record| {
                    let record = record?;
                    let id = Uuid::parse_str(&record.id).map_err(|_| error("invalid worktree ID"))?;
                    record.into_row(StorageItem::Worktree(id))
                })
                .collect::<Result<Vec<_>, Error>>()?;
            let root = self.managed_chat_folders()?;
            // Opening an existing SQLite file can add the Windows verbatim
            // prefix. Include both spellings saved by earlier Chat creation.
            let root_text = root.to_str().ok_or_else(|| error("invalid Chat folder path"))?;
            let prefixes = crate::projects::stored_path_variants(root_text)
                .into_iter()
                .map(|root| format!("{root}{}", std::path::MAIN_SEPARATOR))
                .collect::<Vec<_>>();
            let mut scratch = connection.prepare_cached(
                "WITH prefixes(root) AS (SELECT ?1 UNION ALL SELECT ?2 WHERE ?2 IS NOT NULL),
                local_chats AS (
                  SELECT c.execution_folder AS path, c.title, c.created_at, c.id AS chat_id,
                    substr(c.execution_folder, length(prefixes.root) + 1) AS id
                  FROM chats c JOIN prefixes
                    ON length(c.execution_folder) = length(prefixes.root) + 36
                    AND substr(c.execution_folder, 1, length(prefixes.root)) = prefixes.root
                  WHERE c.folder_managed != 0
                ),
                folders AS (
                  SELECT id, path, title, row_number() OVER (
                    PARTITION BY id ORDER BY created_at, chat_id
                  ) AS position
                  FROM local_chats
                )
                SELECT f.id, COALESCE(f.title, 'Untitled Chat'), NULL, f.path,
                    m.bytes, m.measured_at, m.last_file_edit, m.reclaimable_bytes, m.blocker, 0, NULL
                FROM folders f
                LEFT JOIN disk_storage_measurements m ON m.kind = 'chat_folder' AND m.id = f.id
                WHERE f.position = 1 AND COALESCE(m.blocker, '') != json_quote('removed')
                ORDER BY f.id",
            )?;
            for record in scratch.query_map(params![&prefixes[0], prefixes.get(1)], Record::read)? {
                let record = record?;
                if let Ok(id) = Uuid::parse_str(&record.id)
                    && record.id == id.to_string()
                {
                    rows.push(record.into_row(StorageItem::ChatFolder(id))?);
                }
            }
            let mut snapshot = StorageSnapshot {
                rows,
                bytes: 0,
                reclaimable_bytes: 0,
                unmeasured: 0,
            };
            for row in &snapshot.rows {
                if !matches!(row.blocker, Some(WorktreeRemovalBlocker::Missing
                    | WorktreeRemovalBlocker::Moved | WorktreeRemovalBlocker::Unverified
                    | WorktreeRemovalBlocker::Removed))
                {
                    snapshot.bytes = snapshot.bytes.saturating_add(row.bytes.unwrap_or_default());
                    snapshot.reclaimable_bytes = snapshot.reclaimable_bytes
                        .saturating_add(row.reclaimable_bytes);
                    snapshot.unmeasured += usize::from(row.measured_at.is_none() && row.blocker.is_none());
                }
            }
            Ok(snapshot)
        })
    }

    /// Refresh a bounded number of folders. Filesystem work happens in autocommit,
    /// with one short write per completed inspection.
    pub fn measure_storage(&mut self, items: &[StorageItem]) -> Result<(), Error> {
        if items.len() > 8 {
            return Err(error("measure at most eight Storage folders at a time"));
        }
        for &item in items {
            let inspection = match item {
                StorageItem::Worktree(id) => self.inspect_worktree_storage(id)?,
                StorageItem::ChatFolder(id) => self.inspect_chat_storage(id)?,
            };
            if let Some(inspection) = inspection {
                self.save_storage_inspection(item, inspection)?;
            }
        }
        Ok(())
    }

    pub(crate) fn save_storage_inspection(
        &self,
        item: StorageItem,
        inspection: Inspection,
    ) -> Result<(), Error> {
        let (kind, id) = match item {
            StorageItem::Worktree(id) => ("worktree", id),
            StorageItem::ChatFolder(id) => ("chat_folder", id),
        };
        let measured = inspection.bytes.map(|_| Utc::now().to_rfc3339());
        self.connection.execute(
            "INSERT INTO disk_storage_measurements (kind, id, bytes, measured_at, last_file_edit, reclaimable_bytes, blocker)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (kind, id) DO UPDATE SET
                bytes = COALESCE(excluded.bytes, disk_storage_measurements.bytes),
                measured_at = COALESCE(excluded.measured_at, disk_storage_measurements.measured_at),
                last_file_edit = COALESCE(excluded.last_file_edit, disk_storage_measurements.last_file_edit),
                reclaimable_bytes = excluded.reclaimable_bytes,
                blocker = excluded.blocker
             WHERE COALESCE(disk_storage_measurements.blocker, '') != json_quote('removed')",
            params![
                kind, id.to_string(), inspection.bytes.and_then(|bytes| i64::try_from(bytes).ok()),
                measured, inspection.last_file_edit.map(|date| date.to_rfc3339()),
                i64::try_from(inspection.reclaimable_bytes).unwrap_or(i64::MAX),
                inspection.blocker.map(|blocker| serde_json::to_string(&blocker)).transpose()?,
            ],
        )?;
        Ok(())
    }
}
