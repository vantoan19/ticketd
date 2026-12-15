# Writes, persistence, and projections

`ticketd-core` owns one local SQLite Workspace database per installation (stored in the operating system's application-data directory, outside project checkouts). Domain validation, write transactions, replay receipts, migrations, backups, and bounded read projections all live behind the `Workspace` interface.

## Warm sessions, WAL, and change-token refresh

- **One warm session per process ([ADR 0016](../adr/0016-one-warm-workspace-session-per-process-wal-inside-it.md)):** The desktop application (including the Chat host and Automation runner) keeps one `WorkspaceSession` open per file and process rather than reopening SQLite per command; the CLI opens it once per invocation. Inside the session, SQLite runs in WAL mode with `synchronous = FULL`, so concurrent readers and writers do not wait on each other.
- **Cross-process release coordination:** A restore or migration in another process signals warm sessions to release through a release marker beside the Workspace file. Any file swap checkpoints WAL back to a single file and removes leftover WAL/SHM files first.
- **Single change-token refresh ([ADR 0013](../adr/0013-desktop-reads-from-one-change-token.md)):** The desktop polls `ticketd-core`'s change token every two seconds to detect CLI or external writes. Any token change marks visible reads stale; hidden views catch up once when shown, and the desktop's own write updates optimistic state and triggers one refresh rather than two.

## Write scope, ticket changes, and read scope

- **Workspace write scope (`write_scope.rs`):** The scope owns transaction entry, request receipts, and event folding. Ordinary replayable writes take the write lock before dispatch and commit the result with its receipt. Ticket operations enforce editability in their nested savepoints and fold a new ticket's events into one `ticket.created` with its final values. Live Chat commands have a short or zero SQLite lock wait, and journal saves retry a busy transaction before applying any observations. Auxiliary databases keep their own transactions.
- **Single ticket-change path (`ticket_change.rs`):** `change_ticket`, combined `TicketChange`, batches, tag/parent/dependency/Plan mutations, and `CreateTicketWithContent` share one invariant path (editability, external content ownership, archived Plan rules, Duplicate transitions, history, and Inbox). Mode-specific differences are explicit: a standalone change leaving `Duplicate` clears the duplicate link, whereas a batch or combined single-ticket change refuses it.
- **Read scope (`read_scope.rs`) and `&self` discipline:** Mutating `Workspace` methods take `&mut self`; `read_scope` enforces `PRAGMA query_only` for reads outside an active write transaction. Multi-statement reads run inside one deferred transaction so they observe one consistent snapshot and take a single shared lock without waiting behind uncommitted writers. Due reminders reach the Inbox via their own explicit write (`deliver_due_reminders`), taking a write lock only when reminders are actually due. Two bounded lazy crash-recovery paths — for interrupted local attachment uploads and interrupted managed worktree operations — keep `&self` outside `read_scope` and must stay outside `Workspace::read` so `PRAGMA query_only` does not reject their completion commits.

## Replayability and conflict guards

- **Replayable requests ([ADR 0002](../adr/0002-atomic-writes-and-retries.md)):** Mutations accept a `request_id`. The core checks prior receipts, validates against live state, commits data and receipt atomically, and replays the original result if the same `request_id` is retried after a lost response. Batches commit all-or-nothing.
- **Optional expected-value guards ([ADR 0003](../adr/0003-defer-record-versioning.md), [ADR 0015](../adr/0015-optional-expected-values-guard-editor-saves.md)):** Full record versioning is intentionally absent. Editors may pass the `title`, `body`, or Document `updated_at` they last loaded so the core rejects stale overwrites; callers that omit them (such as the CLI) keep last-successful-write wins per supplied field. Dependencies and tags use explicit additions and removals rather than whole-list replacement.
- **Checked batch moves:** Plan wrap-up moves require each ticket's expected Plan assignment inside the write transaction and roll back the entire batch on mismatch; Undo restores only tickets still at the move's destination and reports skipped items.

## Migrations, backups, and restore points

- **Workspace migrations ([ADR 0051](../adr/0051-name-workspace-migrations.md)):** Historic formats follow the frozen numbered ladder. Current Workspaces record the names of the migrations they have applied. A record's module declares its future steps, dependencies, export policy and change-token behavior. The upgrade keeps a pre-migration backup and commits schema changes and applied names together. `workspace_storage.rs` assembles the record declarations, SQLite functions, and frozen migrations. The format engine receives that registry and applies its steps.
- **Project instructions storage ([ADR 0047](../adr/0047-scope-instructions-to-projects.md)):** Each Project stores a guide choice (inherit, a Document, or none, plus the trashed guide awaiting Restore), and topic Documents carry an optional Project scope and mode. A topic's role and scope identify its single Document even in Trash; existing Projects inherit the default and existing topics stay Workspace-scoped. Backups keep these fields and local Chat guide snapshots; the sync file format carries the shared choices and Documents, and Workspace JSON and portable instruction exports also include the Chat guide snapshots.
- **Backups and validation ([ADR 0008](../adr/0008-attachment-backup-container.md), [ADR 0038](../adr/0038-validate-required-views-in-backups.md)):** Standalone `ticketd backup PATH` archives and pre-restore safety copies are portable single-file containers bundling SQLite and retained local Attachments. Desktop daily/manual restore points (last 7 kept) and labeled pre-migration safety copies live beside the Workspace file and depend on the shared local Attachments folder on that computer, so copying only their SQLite file does not carry Attachment bytes. Backup verification validates required SQLite views as well as tables and integrity checks.

## Plan records and zero mixing

Plans own their updates (`plan_updates`), Implementation evidence (`plan_evidence`), five automatic Plan events (`plan_events`), direct files (`plan_attachments`), and device-local unread markers (`plan_update_reads`) ([ADR 0043](../adr/0043-plans-keep-their-own-updates-evidence-and-files.md)).

- **Shared owner rules, separate tables:** `plan_records.rs` owns the Plan API and event emission; `activities.rs` and `evidence.rs` parameterize over a crate-private `RecordOwner` (`Ticket` or `Plan`) so domain validation lives in one place.
- **Zero mixing:** Plan-owned record reads (`plan_updates`, `plan_evidence`, `plan_events`, `plan_attachments`) never merge with or fall back to ticket tables (`activities`, `evidence`, `ticket_attachments`, `ticket_history`), and ticket reads never query Plan-owned tables. Dedicated member-ticket projections (such as `plan_activity` and Plan summaries) query member tickets explicitly without mixing them into Plan-owned records. Plan records emit no `record_origins`, mention edges, Inbox entries, Chat credit, or Automation events.
- **Archived Plans and unread state:** Archived Plans still accept Plan updates, evidence, and direct files, while purpose, supporting Document, and spec edits remain refused. `plan_update_reads.seen_through` is device-local and never moves the change token or Inbox counters.

## Scoped tag groups

Tags share one Workspace vocabulary (`name`, color, icon, description), while each tag group targets a subset of collections (Tickets, Documents, Attachments; default Tickets) ([ADR 0034](../adr/0034-grouped-ticket-tag-choices-use-sync-fields.md), [ADR 0045](../adr/0045-sync-scoped-tag-choices-and-managed-attachment-tags.md)).

- Tickets, Documents, and Attachments store independent name-based assignments; Attachment assignments key on Attachment identity independent of home or storage.
- Membership moves and scope expansions run a preview → apply → Undo flow that inspects overlapping assignments (including Trash and quarantine), rechecks the preview basis under the write lock before committing chosen values, and records Undo outcomes. Removing a collection from a group's scope leaves existing assignments intact.

## Bounded context and graph projections

Relational tables are authoritative for tickets, Documents, Activities, Plans, and explicit relationships ([ADR 0007](../adr/0007-context-storage-and-graph-queries.md)).

- **Projection commands:** `list_plans` and `show_plan` support pagination and `include_members`; desktop `find_tickets_with_updates` supports the validated `metadata` projection (no body/Activities/relationships) without changing full-ticket responses. Plan Flow reads run through `plan_flow`, which calls `find_ticket_metadata` with prerequisites enabled (at most 50 prerequisites per ticket, marking an explicit omission flag on a 51st).
- **Bounded graph windows:** Desktop graph hydration caps each window at 8 Plans, 240 island identities, 50 workspace candidates, 250 nodes, and 600 edges (core defaults remain 100 nodes / 300 edges; client joins cap at 3,000 connections per island and final join). Flow and Next up stop at 500 members or an omitted prerequisite page instead of misclassifying partial sets. Every omission is explicit rather than silently truncated.
