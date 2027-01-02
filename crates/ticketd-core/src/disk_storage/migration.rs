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

pub(super) fn migrate_cleanup(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE disk_storage_ticket_times (
            id TEXT PRIMARY KEY REFERENCES tickets(id) ON DELETE CASCADE,
            finished_at INTEGER,
            opened_at INTEGER,
            revision INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE disk_storage_plan_times (
            id TEXT PRIMARY KEY REFERENCES plans(id) ON DELETE CASCADE,
            archived_at INTEGER,
            accepted_at INTEGER,
            revision INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE disk_storage_worktree_preferences (
            id TEXT PRIMARY KEY REFERENCES managed_worktrees(id) ON DELETE CASCADE,
            keep INTEGER NOT NULL DEFAULT 0,
            chosen_for_chat INTEGER NOT NULL DEFAULT 0,
            revision INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE disk_storage_cleanup_pass (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            started_at INTEGER NOT NULL
        );

        -- Start a fresh grace period for previously finished records whose
        -- device-local transition times were never collected.
        INSERT INTO disk_storage_ticket_times(id, finished_at)
          SELECT id, CAST(unixepoch('subsec') * 1000 AS INTEGER) FROM tickets
          WHERE status IN ('Done', 'Canceled', 'Duplicate');
        INSERT INTO disk_storage_plan_times(id, archived_at)
          SELECT id, CAST(unixepoch('subsec') * 1000 AS INTEGER) FROM plans WHERE archived != 0;

        CREATE TRIGGER disk_storage_ticket_created
        AFTER INSERT ON tickets WHEN NEW.status IN ('Done', 'Canceled', 'Duplicate')
        BEGIN
          INSERT INTO disk_storage_ticket_times(id, finished_at)
            VALUES (NEW.id, CAST(unixepoch('subsec') * 1000 AS INTEGER));
        END;

        CREATE TRIGGER disk_storage_ticket_transition
        AFTER UPDATE OF status ON tickets WHEN OLD.status != NEW.status
        BEGIN
          INSERT INTO disk_storage_ticket_times(id, finished_at)
            VALUES (NEW.id, CASE WHEN NEW.status IN ('Done', 'Canceled', 'Duplicate')
              THEN CAST(unixepoch('subsec') * 1000 AS INTEGER) END)
            ON CONFLICT(id) DO UPDATE SET
              finished_at = excluded.finished_at, revision = revision + 1;
        END;

        CREATE TRIGGER disk_storage_plan_created
        AFTER INSERT ON plans WHEN NEW.archived != 0
        BEGIN
          INSERT INTO disk_storage_plan_times(id, archived_at)
            VALUES (NEW.id, CAST(unixepoch('subsec') * 1000 AS INTEGER));
        END;

        CREATE TRIGGER disk_storage_plan_archive
        AFTER UPDATE OF archived ON plans WHEN OLD.archived != NEW.archived
        BEGIN
          INSERT INTO disk_storage_plan_times(id, archived_at)
            VALUES (NEW.id, CASE WHEN NEW.archived != 0
              THEN CAST(unixepoch('subsec') * 1000 AS INTEGER) END)
            ON CONFLICT(id) DO UPDATE SET
              archived_at = excluded.archived_at, revision = revision + 1;
        END;

        CREATE VIEW disk_storage_worktree_policy AS
          SELECT w.id, w.path, COALESCE(prefs.keep, 0) AS keep,
            COALESCE(prefs.revision, 0) AS keep_revision,
            COALESCE(ticket.revision, plan.revision, 0) AS owner_revision,
            CASE
              WHEN prefs.chosen_for_chat != 0 THEN NULL
              WHEN ticket.finished_at IS NOT NULL
                THEN MAX(ticket.finished_at, COALESCE(ticket.opened_at, ticket.finished_at))
              WHEN plan.archived_at IS NOT NULL AND plan.accepted_at IS NOT NULL
                THEN MIN(plan.archived_at, plan.accepted_at)
              ELSE COALESCE(plan.archived_at, plan.accepted_at)
            END AS finished_since
          FROM managed_worktrees w
          LEFT JOIN disk_storage_worktree_preferences prefs ON prefs.id = w.id
          LEFT JOIN disk_storage_ticket_times ticket ON w.owner_kind = 'ticket'
            AND ticket.id = w.owner_id AND EXISTS(SELECT 1 FROM tickets WHERE id = w.owner_id)
          LEFT JOIN disk_storage_plan_times plan ON w.owner_kind = 'plan'
            AND plan.id = w.owner_id AND EXISTS(SELECT 1 FROM plans WHERE id = w.owner_id)
          WHERE w.ready != 0 AND json_extract(w.creation, '$.removed_branch') IS NULL;",
    )?;
    Ok(())
}
