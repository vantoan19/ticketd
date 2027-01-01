use rusqlite::Transaction;

use crate::Error;

pub(super) fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE disk_storage_measurements (
            kind TEXT NOT NULL,
            id TEXT NOT NULL,
            bytes INTEGER,
            measured_at TEXT,
            last_file_edit TEXT,
            reclaimable_bytes INTEGER NOT NULL,
            blocker TEXT,
            PRIMARY KEY (kind, id)
        );
        CREATE INDEX managed_worktrees_storage_inventory ON managed_worktrees (id)
          WHERE ready != 0 AND json_extract(creation, '$.removed_branch') IS NULL;
        CREATE INDEX chats_storage_managed_folder ON chats (execution_folder, id)
          WHERE folder_managed != 0;",
    )?;
    Ok(())
}
