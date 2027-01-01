# Workspace sync

Workspace sync keeps one person's desktops in step through storage they own — either a folder in **Google Drive** ([ADR 0011](../adr/0011-markdown-file-sync-through-google-drive.md)) or a versioned prefix in an **S3-compatible bucket** signed in through the AWS CLI ([ADR 0018](../adr/0018-s3-sync-storage-signed-in-through-the-aws-cli.md)). See the [sync file format](../contracts/sync-file-format.md) for the on-storage Markdown schema.

## Layers

```text
Desktop (scheduler & conflict UI)  /  CLI (local writes captured automatically)
              |
       Shared Rust core
              |
  Local SQLite + Attachment snapshots
              |
  Markdown converter + three-way sync engine (`sync/`)
              |
  Remote storage trait (`sync/remote.rs`)
        /            \
  Google Drive      S3 adapter
 (`drive/remote.rs`) (`s3/remote.rs`)
```

Each desktop keeps its own local SQLite Workspace and Attachment files; the live database is never uploaded. Sync runs only inside the desktop process while open. CLI writes are marked inside their SQLite transaction and upload on the desktop's next sync pass.

## Module ownership

| Module (`crates/ticketd-core/src/`) | Responsibility                                                                                                                                                                                                                                                                             |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `device.rs`                         | Device code allocation and Ticket reference issuance (`T-<CODE><N>`). Incoming synced tickets preserve their original reference; restores, sync joins with colliding codes, and detected hand-copied Workspace files take fresh codes.                                                     |
| `sync/capture.rs`                   | Marks dirty owning records inside the writing transaction so desktop and CLI edits capture identically without caller coordination.                                                                                                                                                        |
| `sync_files.rs`                     | Pure record <-> Markdown file conversion, schema validation, and Workspace apply; storage-agnostic.                                                                                                                                                                                        |
| `sync/merge.rs`                     | Pure three-way field merge against the last-synced copy, set merging, grouped-tag field merging ([ADR 0034](../adr/0034-grouped-ticket-tag-choices-use-sync-fields.md), [ADR 0045](../adr/0045-sync-scoped-tag-choices-and-managed-attachment-tags.md)), and deterministic cycle-breaking. |
| `sync/engine.rs`                    | Orchestrates pull/merge/push, GUID-keyed section merges (Activities, Evidence, Plan records), external-tracker whole-refresh precedence, and conflict recording (`Needs review`).                                                                                                          |
| `sync/remote.rs`                    | Storage-neutral file contract (folders, listing, download, conditional write, revisions) plus test-only `fake_remote.rs`.                                                                                                                                                                  |
| `drive/remote.rs`                   | Google Drive adapter under `drive.file`, using the shared Drive client (auth renewal, pagination, bounded retries, recovery states).                                                                                                                                                       |
| `s3/remote.rs`                      | S3 adapter using AWS CLI credentials kept in memory only (no stored AWS secret), enforcing bucket Versioning, conditional writes (`If-None-Match`/`If-Match`), and SHA-256 checksums.                                                                                                      |
| `versions.rs`                       | Trigger-backed 30-day local version history on ticket and Document replacements (local edits and incoming sync alike).                                                                                                                                                                     |
| `events.rs`                         | Trigger-backed 90-day device-local Workspace event log (`workspace_sync` actor events never trigger Automations).                                                                                                                                                                          |

## Invariants and traps

- **Single entry point (`Workspace::sync_now`):** Engine and tests use no other trigger. The first run per process initializes session state (interrupted downloads, files held back from a newer format version). Overlapping runs on the same Workspace return `run_in_progress` immediately without calling remote storage.
- **GUID identity, never filenames:** Records identify by GUID in files, keys, and cross-file references; display filenames are readable labels only.
- **Absence is never deletion:** A file missing from a remote listing never deletes a local record (the next pass re-writes it or finds it already present). Synced deletions are explicit Trash states.
- **Capture suppression on apply:** Applying incoming files disables change capture strictly inside that uncommitted savepoint so crashes or concurrent processes cannot observe it; local version history still records replaced values.
- **No-op suppression:** Capture marks a record ID, not a diff; upload regenerates the file from current state and skips upload if identical to the last-synced copy.
- **Storage concurrency difference:** S3 enforces strict atomic conditional writes (`If-None-Match`/`If-Match`, 412 precondition failures). Google Drive lacks conditional update, so the Drive adapter verifies head revision immediately before upload and relies on Drive revisions + content-identical retry idempotency. After a lost answer Drive describes the file as it is by then, so the adapter compares the stored checksum with what it sent. If they differ, another desktop has written since: the write counts as refused, and the next run merges.
- **Drive requests set the pace:** Each takes most of a second. A run lists only the records it compares (`RemoteStorage::list_records`; every file, if that query alone fails or finds no record, and once more before an Artifact payload counts as missing), reserves file IDs in batches, creates a small file in one request, and downloads a listed version without asking for its size. Tests in `drive_remote.rs` count these requests. Keep the lookup before a creation and the revision check after an update: they find what another desktop wrote. An update keeps its upload session, because one repeated without it could hide that write.
- **Several records move at once (`sync/engine/transfers.rs`):** Four threads transfer the files of a batch of at most 16 records, and only the thread of the run uses SQLite. Uploads keep their stages (`UploadStage`): the tag layout, the tag appearance, most records together, the Workflow guide setting, and last each Artifact after the Files it names, because a File that cannot be stored ends the run. Quitting waits only ten seconds for a run, so each upload is recorded as it ends. At most five then stay unrecorded, the four under way and the one being recorded, and the next run merges them like changes from another desktop. Downloaded files are merged in the order of their kinds and IDs once their batch is there. After the first failure no further transfer starts, while those under way still end and are recorded. A rate limit that Drive reports to one thread holds back the others too.
- **Every confirmed update of a record on Drive is checked for a change it replaced:** The listing shows this desktop's version by then, so nothing else would point to that change. If the check fails, the engine keeps a receipt (`DisplacedRecord`), and the next run repeats the check before it touches that record again. While the storage fails for that one file, its record waits, with a notice. If it is the tag layout, changed records with tags wait too. Before a nonconditional Automation update, sync records the attempted bytes' digest and adds a unique marker to the Markdown header. If the answer never arrives, the next run checks the current revision for those exact bytes and inspects its predecessor before advancing the merge base. A different head is read against the old merge base.
- **An unchanged file is not checked again:** Every file with versions passes through `History::apply` inside the write transaction on every run, so it returns before reading the disk when the stored version and locator already match. A slow step there makes every other save wait.
- **Never synced:** Attention inbox read state, Project checkout paths, credentials, source connection settings, window layout, drafts, upload queues, local 30-day version history, Chats, and Automation runs stay device-local.
- **Attachment download progress:** Download start and completion change the Workspace token. Intermediate byte counts leave it stable. On the shared desktop poll, availability checks for visible Files already downloading pick up those counts without refreshing other Workspace reads.
- **Format forward-compatibility:** Files written by a newer ticketd file format are skipped (never overwritten by an older client) and their pending local writes hold until an upgraded client runs.
- **Manual conflict resolution (`sync_commands.rs`):** Hand-editing during `Needs review` is limited to Markdown body text; conflicting Automations are chosen whole from one desktop.
