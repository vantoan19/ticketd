# Skip upload recovery while a backup holds the upload lock

## Context

[ADR 0008](0008-attachment-backup-container.md) holds `.uploads.lock` across
upload recovery, SQLite snapshot creation, and file packaging, and previously
listed retained files while holding the SQLite writer lock. On a Workspace with
thousands of files, a daily restore point holds `.uploads.lock` for minutes,
stalling ordinary saves and Files reads and risking `database is locked`
failures.

## Decision

Narrow [ADR 0008](0008-attachment-backup-container.md)'s upload-lock
coordination in two ways:

1. Ordinary saves and file reads attempt non-blocking upload recovery
   (`try_lock`) and skip it while another process or backup holds
   `.uploads.lock`, leaving any interrupted upload to recover on the next save
   or read after the lock clears.
2. Backups list retained files before entering the SQLite writer barrier and
   reconcile only Undo-restored files inside the barrier.

File-mutating operations (attach, replace, remove, and cleanup) still wait on
`.uploads.lock`.

## Consequences

- Ordinary ticket and Document saves, agent updates, and Files reads do not
  stall on or fail because of daily restore points.
- Interrupted uploads are still registered once the backup finishes.
- Undo-restored files remain included and restorable in backup containers.
