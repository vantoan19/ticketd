# Workspace export format

## Portable Markdown with files

`ticketd export-markdown --ticket T-KQ1 --output FOLDER` exports a ticket's title,
description and direct attachments. A ticket with a Project status, an assigned
Agent or field values starts with a YAML header that names them, without IDs, in
this order: `project_status`, `assigned_agent`, `fields`. **Copy Markdown** starts
with the same header. Other tickets have none. Use `--document ID` for a saved Document, or
`--markdown-file PATH` for selected/current Markdown (`-` reads stdin). Use
`--instructions` for [saved instructions and frozen Chat guides](#portable-instructions).
Exactly one source is required. The standalone CLI needs no desktop process.

`FOLDER` must already exist. Each invocation creates a fresh `ticketd-export-*`
subfolder containing `content.md`, `files/` and `manifest.json`; it never
overwrites earlier exports. A failed write removes its temporary bundle. Copy
the whole subfolder when sharing, so relative file links remain usable.

The JSON result and manifest have `format_version: 1`, `status` (`complete` or
`partial`), `directory`, `markdown_path`, `manifest_path`, and `attachments`.
The CLI result gives the created directory; the portable manifest uses `.` so
its paths continue to resolve after the bundle moves. A saved Document includes
its assigned tag names in `document_tags`. A Project topic exported as a single
Document also includes `project_id`, `instruction_topic` and `instruction_mode`
in both the result and the manifest. Raw Markdown, selections and tickets omit
these Document fields.
Each attachment entry records its `uri`, nullable `attachment_id`, `display_name`,
nullable `kind` (`local_snapshot`, `external_reference`, or `uploaded_copy`), nullable
`original_filename`, assigned `tags` when known and nonempty, and exactly one result: relative `path`,
`external_url`, or an actionable `omission`. Missing/foreign references preserve
their readable Markdown links and cause `partial`; consumers must inspect status
even when the command succeeds. Tags for a known file are included even when
its bytes are unavailable or represented by a provider link. Files with the same name get identity-prefixed,
portable filenames (letters and digits of any script are kept; characters that are
unsafe in a path, spaces and other punctuation become `_`, and a name over 120 bytes
is cut from the end, keeping its extension); repeated byte targets share copied bytes. Code examples are
left literal. No private storage locator or credential is exported.

An ordinary `ticketd://attachment/<Workspace>/<Attachment>` link exports the
current content. A link ending in `<Attachment>~<KeptVersion>` exports the
kept payload and still identifies the same Attachment in the manifest. An
automatic revision has no shareable link until it is kept.

External Drive references use their last-known validated provider viewer URL,
without download, conversion, or an offline-availability promise. A complete
export means every requested reference has a file or external link; it does not
mean every external link is accessible to the recipient. Missing local bytes
are omissions, never replaced with a different attachment's content. Files in
linked Documents stay with those Documents and are not collected recursively.
Generated autolink labels use the attachment's readable display name; authored
labels stay literal. Google Docs, Sheets and Slides remain viewer links and are
never converted into local files. Exported image syntax for a Drive reference
becomes a link to its viewer rather than an image request to an HTML page;
canonical Markdown stays unchanged. Authorization parameters in provider links
are rejected before storage and again when preparing a portable link.

Backup inspection separately reports `remote_bytes_included: false` and
`remote_access_verified: false` alongside local retained-file counts. A valid
backup guarantees its retained local bytes, while remote references retain
identity and last-known metadata only. Restore does not contact Google or
restore account credentials. If a restored file is unavailable, connect the
appropriate account and select it again in the Google Drive tab; do not replace
it silently or infer deletion from failed access. Drive upload provenance and
original-byte verification are separate from current-source references.
An uploaded copy is identified from durable upload provenance, even though its
storage kind is also external. Until downloaded bytes can be verified against
that provenance, export reports an omission and `partial`, preserving the
reference instead of treating the copy as a complete current-source link export.

Desktop ticket headers and Document readers offer **Export Markdown with files**.
The Document reader uses its current Markdown body, including drafts, and reads
the assigned tags from the saved Document.
The shared editor exports selected rich/source content, or its current full
Markdown when nothing is selected, without saving or changing its draft.
Source selections carry only the reference definitions they use, including when
those definitions sit outside the selected range; unrelated content is excluded.
Ordinary copy-as-Markdown keeps internal workspace links. The blocked-publication
dialog's **Export with files** shares the same workflow and never publishes.
The result dialog reports omissions and offers **Show Markdown** and **Show
manifest** in the system file manager.
Drive attachment previews offer **Export link**, using this same workflow for a
named provider link without a download or native-file conversion.

### Portable instructions

`ticketd export-markdown --instructions --output FOLDER` writes the saved
Workspace and Project guidance to `content.md`. It includes the Workspace's
guide choice, every Project's choice including archived Projects, all Agent guide
and topic Documents including those in Trash, and frozen Chat guide
snapshots including decisions to send no guide. Chat entries contain the Chat
ID and its frozen choice. Chats awaiting their first submission are omitted
along with transcripts and ordinary Documents.

The structured records are in the manifest's `instructions` object.

| Field       | Contents                                                                                                                                                                         |
| ----------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `workspace` | `active_guide_id` and `trashed_guide_id`.                                                                                                                                        |
| `projects`  | Each Project's `id`, `name`, `archived`, `workflow_guide_mode`, `workflow_guide_id` and `trashed_workflow_guide_id`.                                                             |
| `documents` | Each instruction Document's `id`, `title`, `summary`, `body`, `role`, `project_id`, `instruction_mode` and `trashed`. The manifest preserves the exact saved Markdown in `body`. |
| `chats`     | Each submitted Chat's `id` and decoded `workflow_guide` value, with the [snapshot shapes below](#workspace-json-snapshot).                                                       |

The command's JSON result gives the bundle directory and export status.

## Workspace JSON snapshot

Boards and notes are left out until Whiteboards export exists. A backup includes them.

`ticketd export` writes a UTF-8 JSON document to stdout. `ticketd export --file PATH`
writes a new file; the desktop's Settings › Backups & export page opens a native save dialog. File
exports refuse to overwrite an existing path and are published only after the
complete snapshot has been written. Errors are reported to stderr by the CLI or
in the desktop. When redirecting stdout yourself, a failed command may leave a
partial file; use `--file` for safe publication.

Chat attachment snapshots are local to the device. A complete Workspace backup preserves
the exact files alongside their queued and sent Chat messages.

Managed file history is included in `attachment_revisions`. Entries carry the stable Attachment ID, revision and immutable payload IDs, filename, size, first and latest save times, author, kept label, and replacement and expiry times. The Attachment row identifies the current payload. A complete Workspace backup carries the locally held history bytes. The `attachment_merges` records preserve each source identity, target kept revision, frozen source payload and the original upload date and tags. Reversed merges retain their kept links and record the reversal. Expired entries remain in histories after their local payload has been reclaimed.

Saved Artifacts are in `artifacts`, `artifact_versions` and `artifact_members`; `artifacts.archived` marks the ones set aside, `artifact_versions.note` holds each version's change note, and `artifact_favorites` lists the person's favorites. Each member names the File and the revision, immutable payload ID, filename, size and SHA-256 that its version opens. `origin` columns hold the JSON origin of the Artifact or version.

The root object has integer `format_version` 3 and arrays named `projects`,
`project_statuses`, `ticket_fields`, `ticket_field_options`, `project_fields`, `ticket_field_values`, `project_checkouts`, `plans`, `plan_review_facts`, `plan_documents`, `ticket_documents`, `tickets`, `documents`, `workspace_instructions`, `document_opens`, `document_pins`, `document_tags`, `entities`, `context_mentions`, `numeric_mentions`, `activity_mentions`, `activities`, `evidence`, `ticket_history`, `record_origins`,
`ticket_follows`, `inbox_entries`, `tags`, `ticket_tags`, `dependencies`,
`duplicate_tickets`, `ticket_parents`, `external_identities`, `external_ownership`, `source_sync`, `external_duplicate_targets`, `source_conversation`, `source_status`, `publication_attempts`, `discussions`, `discussion_entries`, `discussion_outcomes`, and the attachment, reminder, relationship, Chat and Automation arrays described below. Each array contains objects
with the corresponding record fields.

A Project’s `status_source` is `workspace`, `private`, or `built_in` when chosen explicitly. It is null when the Project still follows its existing private definitions or, when it has none, the Workspace.

`project_statuses` holds the status definitions. Its owner column `project_id` is null for Everyday or names a Project or a named Workflow. Its fields are `id`, `project_id`, `name`,
`kind`, `color`, `position`, `is_default` and `trashed` (1 for a deleted status,
kept so that history can name it). A ticket's `project_status_id` names one of
them, of the kind in its `status`; null shows the default status of that kind.
A `ticket_history` status row's `from_status_id` and `to_status_id` are the
statuses it moved between, or null for built-in ones. A move within a kind has
equal `from_value` and `to_value`. A status row in `record_origins` carries the
same two IDs.

`ticket_types.projects` maps Project GUIDs to Workflow GUIDs or `own`. `projects.typed_tickets` is `types` for a private or built-in choice that applies to untyped tickets or types explicitly following it. `workflows.project_id` and `copy_of` identify a Project’s copy and its original Workflow. All three tables retain their existing export format.

`plan_review_facts` holds how each Plan is reviewed: `id`, `plan_id`, `kind` (`choice`, `report`, `accepted` or `undone`), `body` (the fact as JSON) and `created_at`. A report names its Plan update, each ticket with its visit, and the linked versions it saw. `workflow_steps.always_asks` is 1 for a review that asks also in a Plan reviewed once. `workflows` contains named Workflow definitions, including their optional Project and copy source. Everyday has a record only after a change to the definition itself. `workflow_steps` records explicitly configured starts by status ID. `workflow_outcomes` stores outcome definitions and the outcome-only rule keyed by status ID. Decision origins keep their outcome and words reference, and local visit resumption records remain in Workspace backups.

The `ticket_types` array has each Workspace definition, including its immutable `key`
and `id`, current name, appearance, starting description, default Agent and
instructions. `workflow_id` names the type's Workflow, or is null for Everyday. Deleted definitions remain as tombstones. A ticket's
`chosen_type` is the selected ID or null. Its `type_id` is the live definition ID
or null while the definition is absent or deleted. A `type` history row holds the
IDs before and after in `from_value` and `to_value`, with an empty string for none.
Undo receipts are local to the Workspace database and omitted from JSON export.

A ticket's `assigned_agent_id` is the ID of its saved Agent, or null. The Agent
may have been removed, or be on another desktop. An `assigned_agent`
`ticket_history` row holds the IDs before and after in `from_value` and
`to_value`, empty for nobody.

`ticket_fields` holds `id`, `name`, `type` and `promotion_fence`.
`ticket_field_options` holds `id`, `field_id`, `name`, `color`, `position`,
`trashed` and `promotion_fence`. The fence protects promoted definitions
and options from older sync clients. A choice value names its options by ID.

`project_fields` holds each placement’s `id`, `project_id`, `field_id`,
`position`, `on_cards`, `types` (a JSON list of ticket type IDs and legacy
Type tag names, empty for all), `trashed`, `workspace`, `inherited`, `position_override`,
`cards_override` and `types_override`. A Workspace placement has a null
`project_id` and sets `workspace`. A Project inherits each setting whose
override is null. A trashed inherited placement keeps the saved values.

`ticket_field_values` holds `ticket_id`,
`field_id` and `value`, the JSON of the value with its form, such as
`{"number":"12.5"}`. A `ticket_history` row of kind `field:<field id>` records
one change of a value, empty for none.

**Export Markdown with files** and **Copy Markdown** put the current type's name
under `type` in the YAML header when a ticket has a type. Field values appear by
field name under `fields`, a choice by its option names, after `assigned_agent`
when there is one. An excluded
field uses its ID so the value remains available for export.

IDs are strings; `ticket_id`, `project_id`,
`plan_id`, `child_id`, `parent_id`, `blocker_id`, and `dependent_id` refer to
IDs in the relevant array. `ticket_tags.tag_name` refers to `tags.name`.

Version 3 replaces `source_sync.external_state` and `source_sync.closure_reason`
with `state_category` and `state_name`. It drops `source_sync.discovery_matches`
and the `source_configurations` array because they describe local source connections.
Version 2 renamed notes to `activities` and efforts to `plans` and added Documents
and their related arrays.
`plan_documents` associates Plan IDs with Document IDs; `ticket_documents` associates ticket IDs with the Document IDs a person attached to the ticket's context (as opposed to Documents its description mentions); `plans.spec_document_id` selects an associated primary spec.
`document_tags` and `attachment_tags` pair the Document or Attachment ID with
a `tag_name` from `tags`. The `ticket_tag_groups.scope` bitmask uses 1 for
Tickets, 2 for Documents, and 4 for Files. Group membership lives in
`ticket_tag_definitions`. `document_pins` and `document_opens` refer to
Document IDs. The full-text index is derived from
Document titles and Markdown bodies and is not exported. Ticket `reference` is its stable Ticket reference (`T-KQ43`); `number` is only the local creation order.
Optional values are null; `trashed` and `archived` are integers 0 or 1. History
values are recorded strings, with their meaning determined by `kind`. Each
Project's `archived` value records whether it is archived. Its nullable `remote`
contains its Project remote as `host/owner/name`.
Checkout paths describe the source machine and may need adjustment on another machine.
Each Project also has `workflow_guide_mode` (`inherit`, `guide` or `none`),
`workflow_guide_id` for a selected guide, and `trashed_workflow_guide_id` for a
previous choice awaiting Restore. The IDs refer to `documents.id`. Project
topic Documents carry `project_id` and `instruction_mode` (`append` or
`replace`). Both fields are null on other Documents. Complete Workspace
backups also preserve these choices, Documents and Chat guide snapshots.
`discussions` holds the comment threads attached to records: `source_kind`
(`document`) and `source_id`, the quoted passage (`quote`, `original_quote`,
`prefix`, `suffix`, `position` and `revision`, all null for a thread on the whole
record), `resolved_at`, `created_at` and `updated_at`. `discussion_entries` holds
their comments: `discussion_id`, `parent_id`, `kind` (`comment`), `body`,
optional `editing_agent`, `created_at` and `updated_at`.
Evidence preserves full values and optional editing-agent attribution. The
`evidence` and `plan_evidence` rows store earlier states in `versions`, a JSON
array encoded as a string. Follows and inbox entries use the stable
`local-person` preference scope, which is not an account or editing-agent identity.
`duplicate_tickets` records `source_id`, `canonical_id`, nullable `restore_status`, and nullable `restore_project_status_id` (the Project status the duplicate left); the first two refer to ticket IDs. `dependencies` pairs `blocker_id` with `dependent_id` and records when the dependency was added in `created_at`. `documents` holds each Document's `id`, `title`, `body`, `created_at`, `updated_at`, `trashed`, `originating_activity_id` (the Activity it was created from, or null) and `kept` (0 or 1; 1 keeps an Activity-originated Document visible in lists), `summary` (the optional one-line summary written by its author) and `role` (null for an ordinary Document, `workflow_guide` for a guide, or one of `tickets`, `updates`, `documents`, `files`, `evidence`, `plans` for topic instructions). Source connection settings, credential references, local discovery affinity and connection schedules are excluded. `external_identities` is provenance: the `provider`, stable `external_id`, `locator`, `display`, `url`, discovery `partition` (nullable for older observations), hosted `repository` (when known), cached `provider_name` and `provider_icon_svg` (when available), `origin` (`imported` or `published`) and `linked_at` of the external issue a ticket is or was. `external_ownership` holds, per `ticket_id`, the current `authority` (`external` or `local`) of those tickets and when it last changed (`changed_at`). `source_sync` holds, per `ticket_id`, the last observed external state (`state_category`, `state_name`), the source's own `external_updated_at` of that observation and `conversation_updated_at` (the issue update time its comments were last read at), `last_refreshed_at`, the last attempt (`last_attempt_at`) with its `last_error_code` and `last_error_message` when it failed, `failing_since` (when the current streak of failed attempts began), and who opened the issue at the source and when (`external_author`, `external_created_at`; null until a refresh has read them). The latest failed read of an issue's comments is tracked apart from these but is not part of the export. `source_conversation` holds the retrieved comments and timeline events of an issue, one row per entry: `ticket_id`, `kind` (`comment` or `event`), the source's stable `entry_id`, `position` (chronological order), `actor`, `event`, `state_category` for lifecycle events, and `subject`, `body`, `url`, and the source's `created_at` and `edited_at` (null when never edited). Authors are the source's identities, never editing agents. `external_duplicate_targets` records the canonical issue of an externally closed duplicate: `ticket_id`, then `provider`, `external_id`, `locator` and `display` (all four are null for an unknown target). The target's viewer URL and its last-known flag are not exported. `source_status` preserves historical provider-level runs recorded before source connections: `last_attempt_at`, `last_refreshed_at`, the current `error_code` and `error_message`, `failing_since`, `retry_after` (when a rate-limited source asked to be contacted again), and `last_checked_tickets` (how many tickets the last run checked, or null). The last run's partial-read message is not exported. `publication_attempts` records every try at publishing a local ticket: the exact `title`, `body` and `destination` sent, the known GitHub site in `destination_host` (including any confirmed nondefault port), `destination_site_unconfirmed` (1 when the hostname is only a hint for legacy recovery, or 0 otherwise), a `status` (`in_flight`, `unresolved`, `failed`, or `succeeded`), `started_at`, `lease_expires_at`, `updated_at`, `failure_code` and `failure_message`, and the created issue's `external_id`, `locator`, `display`, `url` and discovery `partition` when known. Each attempt also has its `id`, `ticket_id` and `provider`. `in_flight` and `unresolved` attempts block creating another issue for the ticket. All arrays represent the same SQLite read snapshot, including trash.

For a plugin publication, `publication_attempts.destination_partition` records
the original installation and place, in the same form as a discovery partition.
It is null for other publications and older attempts. The original sign-in proof
for manual attachment after reconnecting is device-local and is excluded from
exports and portable backups.

`discussion_outcomes` holds what a discussion's conclusion became: `id` (the
action ID of the request that made it, so importing it again adds nothing),
`discussion_id`, `kind` (`ticket`, `document` or `implementation`), `target_id` (for
an implementation, the folder), `revision` and `partial` (what a confirmed change
showed, and whether it was recorded as incomplete), `quote` (the passage at that
time), `editing_agent` and `created_at`. A row is written once and not changed.

The `record_origins` array contains the creation facts known for Activities,
status changes, evidence, file registrations, Documents and explicit ticket
links. Each row has a stable `id`, a `kind`, a `record_id` and a nullable
`ticket_id`. It keeps `created_at` and the known `actor`, short
`device_label` and `checkout_label`, `channel` and `source_label`. Status
facts also keep `from_status` and `to_status`. A `ticket_history` row's nullable
`origin_id` identifies the corresponding fact. `sync_snapshot` is 1 on a current
status change applied by Workspace sync and 0 on other rows. An original status
change from another device is exported in `record_origins` and can be read even
when no corresponding local history row exists. Reattaching an item creates a
new link fact for the same ticket and item. Earlier workspaces keep the facts
they already recorded and can have empty origin fields. Origin rows contain
short labels, with local Chat and checkout locations kept in their own records.
Activities recorded by work commands carry their `work_action` in the origin.
Status changes into or out of Done can carry their effective `today_day` and
the ticket's order of transitions on that day in `today_order`. When the clock
moved back across the Today boundary, `today_wall_day` records the earlier date
read from the originating device's clock.
`today_predecessor` can name the previous observed transition into or out of Done.

Attachment arrays record file metadata, never file bytes. `attachments` holds each file's `id`, `display_name`, `original_filename`, `size_bytes`, `kind` (`local_snapshot`, `external_reference`, or `uploaded_copy`), storage `locator` (a private workspace-relative location; ticketd never reads it from an export), `quarantined` (0 or 1), `added_at`, and `purge_state`. `ticket_attachments` pairs `ticket_id` with `attachment_id`. `drive_references` holds the Google Drive identity of a Drive-backed attachment: `attachment_id`, `connection_id`, `file_id`, and its last-known `metadata` as a JSON string; no credential is exported. `attachment_upload_settings` holds the single workspace upload size `limit_bytes` row. `attachment_upload_destination` holds the single current default destination as a JSON string in `destination` (local storage or a Drive folder). `attachment_upload_destinations` records the destination frozen for each upload operation, keyed by the caller's `request_id`, so a retry returns its original choice. `drive_upload_operations` records each Drive upload by `request_id`, `attachment_id` and a JSON `operation` describing its progress. These request IDs belong to upload operations in progress or recovery; they are not replay outcomes of ordinary writes, which stay excluded.

`ticket_reminders` records each reminder as `person` (the `local-person` scope), `ticket_id`, `due_at`, and `delivered` (0 or 1). `contextual_relationships` records `kind` (`related` or `discovered`), `source_id` and `target_id`, both ticket IDs; for `discovered` the source is the work during which the target was found.

`workspace_instructions` holds one row with a fixed `id`, the optional
`active_guide_id` and the optional `trashed_guide_id`. The latter is the
previously chosen guide offered for restore. Both IDs refer to `documents.id`.

Chat arrays are keyed by `chat_id`, which refers to `chats.id`, and ordered within a chat by `position`. `chats` holds each Chat's `id`, `title`, `harness`, `execution_folder`, `folder_managed`, `archived`, `trashed`, `queue_paused`, `muted`, `effective_settings` (a JSON string), `created_at`, `automation_run_id` (the run the Chat belongs to, or null), and `restart_notice` (a JSON array of the native IDs of the sub-agents that lost contact and that the next message has not told the harness about yet, or null), and `background_restart_notice` (the same for background tasks that lost contact, or null). Chat pins and what a person has read are device preferences omitted from the export, as is the bookkeeping that credits a ticket write to the Chat, and to the sub-agent, that made it (`chat_record_writes`, `chat_step_windows`) or the device-local write-link observation log materialized into Chat and sub-agent links (`chat_link_observations`). `chat_links` attaches a Chat to the records it concerns, by `kind` and `target_id`. `chat_sub_agent_links` attaches a sub-agent to the tickets it concerns (`chat_id`, `sub_agent_id`, `ticket_id`). `chat_link_suppressions` (`chat_id`, `kind`, `target_id`) and `chat_sub_agent_link_suppressions` (`chat_id`, `sub_agent_id`, `ticket_id`) record targets explicitly unlinked from a Chat or sub-agent so automatic linking does not re-attach them until explicitly re-linked. `chat_sessions` lists the native agent sessions a Chat used (`native_session_id`, `origin`, `started_at`, and `harness`, whose session it is). `chat_turns` records each turn's `state`, `detail`, any `problem` and `problem_resets_at`, `ending` (how the turn ended, as a key such as `completed`, `failed`, `stopped_by_person`, `stopped_by_ticketd:quit` or `contact_lost`; null on turns recorded before it existed), `native_turn_id`, `origin_by` (`harness` or `ticketd` for a turn the person did not start, null when their message did) with `origin_sub_agent` (the native ID of the sub-agent whose finish it follows, when known), `started_at` and `ended_at`, `branch_point_id` (where a branch from this turn cuts the native history, when the harness says more than `native_turn_id`, or null), `harness` (the one that ran it), `native_session_id` (the session it ran in; null on turns recorded before it was kept), and `model` (the name of the model that answered it; null when it was never told, such as on earlier turns and turns cut off). A Chat can change who does its work, so read a turn's `harness`, not the Chat's. Device-local handoff records, including saved instructions waiting for dispatch, attached file bytes and brief choices, are excluded from portable JSON. `chat_messages` holds the transcript: `role`, `text`, `complete`, the `turn_id` it belongs to, `sub_agent_id` (the sub-agent whose words an assistant message is, or null for the Chat's main agent; see below), `created_at`, `editing` (1 while the original is held for a queue edit), `queue_position` (the reordered dispatch position, or null to use `position`), `requires_link_context` (1 when the saved input needs linked-record context before dispatch), and `note` (a JSON string, or null: what ticketd added to the person's message for the harness, with `kind` `lost_sub_agents`, the `sub_agents` it names by native ID, any `background_tasks` it names by native ID, and the exact `text`; `kind` is `lost_background_tasks` when only tasks are named). `chat_tools` records tool calls (Steps): `turn_id` (the turn it ran in, or null when no turn owns it), `sub_agent_id` (the sub-agent that ran it, or null for the Chat's main agent), `name`, `input`, `state`, `output`, and `output_truncated`. `chat_interactions` records questions and permission requests: `turn_id` and `sub_agent_id` (null as for tool calls), `kind`, `tool_id` (the tool call it concerns, or null), `native_request_id`, `prompt`, `reason`, `state`, `response`, and `asked_at` and `resolved_at`. `chat_notices` holds ticketd's own notices in the transcript (`text`, `from_harness`, `created_at`, and `sub_agents_stopped`, the number of sub-agents the person stopped while no turn ran, for the note that says so). `chat_submission_attempts` records each try at delivering a message (`message_id`, `intent`, `delivery`, `turn_id`, `detail`, `decision`, `recorded_at`). `turn_id` and `message_id` refer to `chat_turns.id` and `chat_messages.id`. `sub_agent_id` is the harness's own ID for a sub-agent, unique within its Chat; every record from before format 105 has null, the main agent. `chat_sub_agents` has one record for each sub-agent the harness started: `native_id` (the harness's ID, unique within the Chat), `parent_native_id` (the sub-agent that started it, or null when the main agent did), `tool_id` (the tool call that started it, or null), `background` (1 when it runs in the background), `payload` (a JSON string of what the harness said about it: `description`, `subagent_type`, `prompt`, `model`, and, when reported, `usage.total_tokens`) and `created_at`. `chat_sub_agent_runs` has a row for each time it ran, in the Chat's history order by `position`: `sub_agent_id` (refers to `chat_sub_agents.id`), `run` (1, then 2 after a resume), `native_run_id`, the `turn_id` that was active when it began (or null), `tool_id` (for a run after the first, the tool call that resumed it, or null), `state` (`running`, `completed`, `failed`, `stopped` or `lost`), `stopped_by` (`person`, `ticketd` or `main_agent`, for `stopped`) with `stop_reason` (ticketd's reason key), `detail` (what the harness said went wrong, for `failed`), and `started_at` and `ended_at`. `chat_background_tasks` has one record for each background task (a shell command, monitor, MCP task, workflow or long-running process the harness runs beside a turn): `native_id` (the harness's ID, unique within the Chat), `run_id` (its latest run), `kind` (`command`, `monitor`, `mcp_task`, `workflow`, `daemon` or `other`), `owner_sub_agent_id` (the native ID of the sub-agent that owns it, or null for the Chat's main agent), `tool_id` (the tool call that started it, or null), `turn_id`, `state` (`running`, `completed`, `failed`, `stopped` or `lost`), `stopped_by` (`person`, `ticketd`, `main_agent` or `harness`, for `stopped`) with `stop_reason`, `title`, `command`, `summary`, `output_file` (the log path the harness reported, or null), `exit_code` (the exit code it reported, or null), `output_preview` (the last 256 KiB of its output), `detail`, `payload` (a JSON string of bookkeeping: the earlier runs and how many output bytes there were in all), `position`, and `started_at`, `ended_at` and `updated_at`.

Portable JSON omits the device-local Codex account ID, label and recovery verifier bound to a Chat.
A Workspace backup preserves the binding, including the verifier when available.
Codex credentials and native session files remain outside the backup.
For Chats using a managed worktree, portable JSON uses null for `execution_folder`
and keeps the Chat history. A Workspace backup retains this device's
worktree records and their Chat attribution.

Each Chat's `workflow_guide` is a JSON string holding its first submission's
guide snapshot (`document_id`, `title`, `markdown` and `markdown_hash`, a SHA-256
hex digest). A Project override adds `project_id` and `project_name`. A Project's
explicit **No guide** is an object with `kind: "project_none"`, `project_id` and
`project_name`. The JSON string `"null"` represents a frozen Workspace choice of
no guide, including when inherited. An actual null represents a Chat awaiting
its first submission.

Automation arrays hold what Workspace sync also carries, plus the runs. `automations` holds each Automation's `id`, `name`, `definition` (a JSON string: trigger, conditions and steps), `trashed` (0 or 1; trashing is how an Automation is deleted) and `created_at`. `automation_agents` holds each agent's `id`, `name`, `harness`, `model`, `instructions`, the tool settings `read_files`, `edit_files`, `run_commands`, `allowed_commands` (a JSON string), `use_web` and `any_command`, `turn_limit`, `time_limit_minutes`, `trashed`, `created_at`, and `connector_requests` (a JSON array string containing connector IDs and `connector/tool` pairs). Local connector approvals and tool revisions stay on the device. `automation_runs` holds each run: `id`, `automation_id`, the triggering `event_id` and `event` (a JSON string, `null` for a run a schedule or Run now started), `ticket_id`, the `definition` the run executes (a JSON string, as it was when the run started), `status`, `reason`, `attention_cleared`, `created_at`, `started_at` and `ended_at`. `automation_runs` has exactly one owner ID in `automation_id`, `step_id`, or `plan_id`. A step or Plan run can keep an `owner_name` and record its start and result in `by_hand`, `began_visit`, `visit`, `not_before`, `asked`, `outcome`, and `looked_at`. `automation_run_steps` records the steps a run reached, keyed by `run_id` and `position`: `step_id`, `status`, `reason`, the `chat_id` of an agent step and `started_at` and `ended_at`. Whether an Automation is on, its place in the event log and the number of runs that execute at once belong to the device and are not exported, and neither is the Workspace event log itself.

`entities` supplies typed identities for Tickets, Documents, and Plans. `context_mentions` records source and target entity IDs and a passage derived from canonical Markdown; these indexes can be rebuilt from that Markdown. `numeric_mentions` preserves references to ticket numbers before those tickets exist; `activity_mentions` indexes authored Activity briefs.

Follow and inbox records use `local-person` as a stable personal preference scope, independent of editing-agent attribution. Activity inbox entries retain the Activity ID and original brief in `from_value` and `to_value`, and `editing_agent` is descriptive attribution.

The `today_todos` array holds each to-do's `id` and `payload` (a JSON string with its target, title snapshot, note, date or Later, order, attribution, delegation, revision and deletion state). The `today_ticks` array pairs `todo_id` and the tick's `day` with a `payload` containing the completion state and the to-do's snapshot. The `inbox_review_decisions` array identifies a review cycle by `id` and records `dismissed` (0 or 1), `changed_at` and a nullable `deferred_until` date. A Workspace backup restores these records together with the list's daily history.

This portable data export is for inspection and transfer, not a live write
interface. Generic import is not supported. It is not a full backup: database
metadata and successful request replay outcomes are excluded. Use the backup
facility when available to preserve the entire workspace and retry guarantees.
