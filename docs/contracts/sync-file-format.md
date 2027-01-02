# Sync file format

Workspace sync writes every ticket, Document, Plan, project, Project status, Workflow, Ticket Type, ticket field, field option, Project field, board, note, Automation, Automation agent and saved Agent memory as one Markdown file. A Workspace with tag groups or customized tags also writes its group layout and individual tag appearance files. A managed Attachment with tags has a separate assignment record. The Workspace's agent guide choice and recorded creation origins have their own files. Today to-dos, ticks, and decisions about review cycles each have separate files. This page is the convention for those files. The converter is `crates/ticketd-core/src/sync_files.rs`; it reads and writes files as text and knows nothing about where they are stored.

## Files

| Record                  | Folder                    | File name                                             |
| ----------------------- | ------------------------- | ----------------------------------------------------- |
| Ticket                  | `tickets/`                | The Ticket reference and title: `T-KQ43 Fix login.md` |
| Document                | `documents/`              | The title, or `Untitled.md`                           |
| Agent guide choice      | `workspace_instructions/` | `Workflow guide.md`                                   |
| Plan                    | `plans/`                  | The name                                              |
| Project                 | `projects/`               | The name                                              |
| Project status          | `project_statuses/`       | The name                                              |
| Workflow                | `workflows/`              | The name                                              |
| Ticket Type             | `ticket_types/`           | The name                                              |
| Ticket field            | `ticket_fields/`          | The name                                              |
| Field option            | `ticket_field_options/`   | The name                                              |
| Project field           | `project_fields/`         | The field's name                                      |
| Automation              | `automations/`            | The name, or `Untitled.md`                            |
| Automation agent        | `automation_agents/`      | The name, or `Untitled.md`                            |
| Agent memory            | `agent_memories/`         | `Agent memory <GUID>.md`                              |
| Ticket tag layout       | `ticket_tag_layouts/`     | `Ticket tag groups.md`                                |
| Ticket tag appearance   | `ticket_tag_appearances/` | The stored tag name                                   |
| Managed Attachment tags | `attachment_tags/`        | The Attachment GUID with a `.md` extension            |
| Record origin           | `record_origins/`         | The record kind and origin GUID                       |
| Board                   | `boards/`                 | The name                                              |
| Note                    | `notes/`                  | The first line, or `Untitled.md`                      |
| Artifact                | `artifacts/`              | The title                                             |
| Discussion              | `discussions/`            | `Discussion` and its GUID                             |
| To-do                   | `today_todos/`            | `To-do` and its GUID                                  |
| Tick                    | `today_ticks/`            | `To-do tick` and its GUID                             |
| Review decision         | `inbox_review_decisions/` | `Review decision` and the GUID of the status change   |
| Plan review fact        | `plan_reviews/`           | `Plan review` and its GUID                            |

The file name is a readable label. Characters a file system or a Drive listing would not show as typed (`/ \ : * ? " < > |` and control characters) are dropped, each run of them and of spaces becomes one space, and a name longer than 80 characters is cut at a word and ends with `…`. It changes when the title does, may repeat, and is never used to find a record. A record's identity is its GUID, which never changes: it is the `id` field of the header, and ticketd also sets it as a property on the Drive file, which is how a file is found. A file that has no such property, such as one created by hand in the folder, is not a record.

A file is a YAML header between two `---` lines, then the record's Markdown text:

<!-- prettier-ignore -->
```markdown
---
# synced from: Studio desktop
kind: ticket
format: 1
id: "3f2c9a1e-5b7d-4c1a-9e2f-0a1b2c3d4e5f"
ref: "T-KQ43"
title: "Fix login"
status: "In progress"
parent: "8d1f6c2e-0b9a-4f3d-8c7e-6a5b4c3d2e1f" # T-KQ7
blocked_by:
  - "c4a7e9b2-3d1f-4a6b-9c8d-7e6f5a4b3c2d" # T-MW12
blocked_since:
  - "c4a7e9b2-3d1f-4a6b-9c8d-7e6f5a4b3c2d 2026-11-10T16:05:00.000Z"
tags:
  - "backend"
  - "urgent"
trashed: false
following: true
---
Users are logged out after 5 minutes.
<!-- ticketd:activity -->
---
id: "0e9d8c7b-6a5f-4e3d-9c2b-1a0f9e8d7c6b"
reported_at: "2026-11-11T09:30:00.000Z"
updated_at: "2026-11-11T09:30:00.000Z"
agent: "codex"
---
Reproduced with an expired session cookie.
```

## What ticketd writes

The same record always produces the same bytes, so a file changes only when its record does.

- `kind` comes first, then `format`, then `id`. A ticket with an external source uses format 3. An otherwise unconfigured Project uses format 4. An explicit Project status source uses format 21. A Document with only a summary uses format 5. A Document with a role and the Workspace Agent guide choice use format 6. Grouped Ticket selections use format 7. A tag appearance uses format 9 when its icon is a built-in glyph other than `bug`, `pen_tool`, `sparkles`, `flask_conical` and `wrench`, and format 1 for an image, no icon or one of those five. Explicit group scope in the layout, grouped Document selections, and Tickets whose assignments use a change to Tickets scope use format 8. A Plan that has any Plan update, Implementation evidence, event section or file, and a Document whose Details belong to a Plan update, use format 10; a Plan with none of these stays format 1. A Project topic Document uses format 11 whenever it carries `project`, and a Project uses format 11 whenever it carries `workflow_guide`. A ticketd that does not know the format leaves the file alone. A Document with the `whiteboards` instructions role uses format 19, and a Document with the `today` instructions role uses format 22, so an earlier ticketd leaves it alone instead of replacing it for a role it does not know. An Agent memory file uses format 14. A Discussion file uses format 16, or 18 when it is on an Artifact or has an Artifact as an outcome. An Artifact file uses format 17. A Ticket with `project_status`, `duplicate_restore_project_status`, `assigned_agent` or `fields` uses format 20, except that references to Workspace statuses use format 21. The same protection applies while a referenced definition is missing and to tickets in Projects with an explicit Workspace or built-in choice. Workspace status definitions and Workspace field placements also use format 21. A Ticket returns to its earlier format once none of these conditions apply. An Automation that names a Project status or reacts to an assigned Agent uses format 20. A status origin carrying `today_day` uses format 23. An Automation agent with connector requests uses format 24. Workflow data uses format 25. Other records use their earlier encoding or format 1.
- Fields appear in the order of the tables below. A field with no value is left out, except that a true-or-false field is always written and a file that carries grouped tags writes `group_values: []` when none are assigned.
- Every text value is a double-quoted YAML string on one line. A whole number is written bare. Lists are written one item per line, sorted.
- Times are RFC 3339 instants.
- A file written to storage also carries `# synced from:` with the writing desktop's name and Ticket references beside ticket GUIDs. A Drive Automation update also carries an ignored `# upload attempt:` comment so sync can identify the uploaded revision after a lost response. A ticket can carry a `# status origin:` comment with the GUID of the recorded transition that set its current status. The comment also lets a desktop spot a new review cycle when a ticket leaves and returns to review between syncs. The ordinary header fields and file identity are independent of these comments.
- The text after the header is the record's Markdown followed by one line break.
- A text line that starts with `<!-- ticketd:` is written with a leading backslash, and one leading backslash is removed when reading, so text can never be mistaken for a section marker.
- Lines end with a line feed. Line breaks inside the Markdown text are kept as they are.

## Today

These files use format 1. Earlier clients skip these folders and keep the files in storage.

- A to-do's JSON body contains its identity, target, last-known title of a linked record, note, date or Later, rank, origin, any delegation, and its update time and revision. It also carries the deletion time when removed. A linked record supplies a deterministic to-do GUID.
- A tick's JSON body contains the to-do GUID, day, whether it is checked, update time, revision, and a snapshot of the to-do. Its file GUID comes from the to-do GUID and day. The snapshot keeps daily history readable after a to-do is moved.
- A review decision records `dismissed`, `changed_at`, and an optional `deferred_until` date. The decision applies to one review cycle, identified by the status change's recorded origin. Older cycles that have only a local history number stay on that computer.

Concurrent edits to the same record take the later update as a unit. An edit survives a concurrent deletion. Ticks merge separately so moving a to-do on one computer and ticking it on another keeps both changes. A linked Chat contributes its last-known title to the to-do. The Chat itself, its questions, Today suggestions and helper settings stay local.

## What ticketd accepts

A file edited by hand may use ordinary YAML: unquoted text, `[a, b]` lists, comments, and `~` or an empty value for "no value". Text that YAML would read as a number, `true`, `false` or `null` must be quoted. Two spellings are accepted on input and written back in ticketd's own form:

- A relationship to a ticket (`parent`, `blocked_by`, `related`, `discovered`, `duplicate_of`) may name it by its Ticket reference instead of its GUID: `blocked_by: [T-3F12]`. The reference is resolved in the Workspace that reads the file. A reference no ticket there holds is kept as written and waits like a record that has not arrived.
- A status may differ in letter case and use `-` or `_` for the space: `status: in-progress`.

`format` may be left out, which means 1.

A file is rejected as a whole, with the reason, when:

- it does not start with a header, or the header is not valid YAML;
- `kind` or `id` is missing, or an id is not a lowercase GUID;
- a required field is missing, a field is unknown, or a value has the wrong form;
- `format` is a number this version does not read;
- a ticket names itself in a relationship;
- it is larger than 8 MiB, in which case it is not downloaded at all, or a header line is indented or nested more than 64 columns deep.

A desktop does not write a file larger than 8 MiB either: the record stays on that desktop with a Needs attention notice naming it, and uploads once it is short enough. The device list and the Attachment list are not read when they are larger than that; the run stops and names the file.

A rejected file changes nothing in the Workspace, and the desktop records a Needs attention notice that names the file and the reason. The next change made to that record in ticketd replaces the file. The notice goes once the file reads again; on the desktop that replaced it, the notice instead stays in the Inbox as already read and no longer counts towards Needs attention. It says the file could not be read, why, and that the earlier file is in Drive's version history, since nothing else records what the replaced file held. A file with a newer `format` or an Automation definition with a newer `schema_version` is protected from replacement. Local changes to a protected record wait and its sync status stays Needs attention. The desktop tries the file again when it changes in the folder or the app restarts. An unknown field or section marker in a supported format is still treated as an invalid edit. A ticketd version that adds a field or a section marker therefore raises `format`; a test in `sync_files.rs` pins the fields and markers of the current number. A new kind of record in a folder of its own does not raise it: a ticketd from before that kind does not look in the folder, so it never reads such a file. Automations and Automation agents joined format 1 this way. A field added to a kind of file that no released ticketd has written does not raise it either, since no ticketd that cannot read the field has ever written that file; `any_command` joined the Automation agent file this way. A new form of value in an existing field (such as the `<GUID> <n>` item of `parent_removed`) is rejected by older versions in the same way and also requires raising `format`; the test does not pin value forms, so nothing fails to remind of it.

When a file uses a legacy GitHub issue ID already held by an issue at a different site, ticketd leaves the file and the Workspace record in place. Local changes to that record wait until the file is corrected or removed.

A file that disappears from the folder is not a deletion. The next sync run of a desktop that had synced it writes it again. The file a desktop then finds is another Drive file than the one it last synced, made later, and is merged against the last-synced copy like any change. Only a file made earlier than the one last synced (an old file restored from Drive's trash), or one whose creation time cannot be compared, is taken to share no history: every field whose value differs goes to Needs review and nothing is replaced silently.

## Workflow format 25

Format 25 applies to a paged Ticket's root as well as its record. The first format-25 reader preserved workflow entries it could read in the last-synced copy. Upgrading adopts saved type choices, type-to-workflow links and step starts without creating an upload. A device that can store named Workflows advertises `named_workflows: true` in the device registry, independently of its maximum readable file format.

| File          | Format-25 entries                                                                                                                                                                                                                         |
| ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Ticket        | `type` for a chosen Ticket Type GUID. A type inferred from a tag adds no entry.                                                                                                                                                           |
| Project       | `typed_tickets: types` limits Project statuses to tickets without a type.                                                                                                                                                                 |
| Status        | `workflow` names the owning Workflow by GUID. `start` is an explicit Boolean. Its absence keeps the inherited start behavior.                                                                                                             |
| Record origin | `outcome` keeps the ID and name together. `agent` is a saved Agent GUID, `revision` is text, `looked_at` records what the Agent reviewed, and `waited_for` lists blocking ticket GUIDs. An Activity origin can carry `work_action: stop`. |
| Automation    | Definition schema 3 requires format 25. A reader checks the schema version before trying to interpret the definition.                                                                                                                     |

A Plan review fact uses `kind: plan_review` and format 25 in `plan_reviews/`. It carries `plan` (the Plan GUID), `created_at` and `fact`, a JSON value whose `kind` is `choice`, `report`, `accepted` or `undone`. A fact is written once and never changed, so there is nothing to merge. A step's `always_asks: true` says that its review asks a person also in a Plan reviewed once.

A Workflow definition uses `kind: workflow` in `workflows/`. It carries a required `name` and optional `about`, `project`, `copy_of`, `position` and `trashed`. The Project and original Workflow use GUIDs. Deleting a Workflow keeps its file with `trashed: true`. Each field merges independently. Everyday needs no Workflow file until its definition changes.

A Ticket Type definition uses `kind: ticket_type` and lives under `ticket_types/`. Its GUID is derived from the immutable lowercase name recorded in `key`. Two desktops that create the same type independently share one identity. `name` carries its current name. `about`, `icon`, `color`, `position`, `description`, `agent` and `instructions` travel with the definition. `workflow` holds the GUID of the named Workflow it follows. An absent `workflow` means Everyday. Deleting it retains the record with `trashed: true`. Tickets that still name a trashed definition display no type.

Sync applies Type definitions before Tickets. A Ticket with a chosen Type waits for its definition if it arrives first. A person editing the Ticket file by hand can use the type's name. Sync checks the name and writes its GUID. Competing assignments to one Ticket go to Needs review. When the chosen type is cleared, the Ticket returns to its earlier format if no other field requires format 25.

Each `in_<Project GUID>` on a Ticket Type is that Project’s Workflow GUID or `own`, and merges independently. A Project file carries `typed_tickets: types` when its private or built-in status choice applies to untyped tickets and types that explicitly choose `own`. The marker uses format 25. Earlier format-25 readers retain these choices alongside the local projection, and the Workspace adopts them without scheduling an upload.

Each `says_<Project GUID>` on a Ticket Type is text that only that Project’s tickets of the type read, in place of `instructions`. A template added to one Project writes it. Each one merges independently and is at most 64 KiB.

A Project copy stores the Project in `project` and the original Workflow in `copy_of`. Both the copy and its steps have stable IDs across devices. A desktop that created the same copy offline compares each incoming definition with the copy’s original contents so independent edits merge.

A step writes its `only_outcomes` rule and one `outcome_<GUID>` entry per result. Each entry carries its name, target (a step GUID, `needs_info` or `duplicate`) and position as one merge value. Outcome definitions independently edited on two desktops merge by GUID. Format-25 readers that do not store these entries retain them beside their last-synced copy. The same rule applies to step fields such as `about`, `says`, `always_asks` and `who`.

The whole `who` field merges together. It is absent for an unconfigured step, or contains `you`, `holder`, `nobody` or a mapping with the saved `agent` GUID, `starts` and `access`. A mapping from a template may also carry `asks_for` until the person grants that access. `says` carries the step's instructions. Older format-25 readers retain these fields in the sync base, and an upgrade adopts them without scheduling an upload.

A configured step's status-origin header travels with the status kind and exact step choice. The origin keeps the result ID and name, any associated update ID and the visit. A same-kind step change or a later arrival at the same step can change that origin. Needs info uses a shared fixed status GUID and has no separate definition file. Its origin records the step that asked.

A sync pass applies Workflow, step and type definitions before dependent tickets. A Workflow-owned step waits for its owner to arrive. A ticket with a chosen type waits for the type, its named Workflow and any explicit step definition. A known but incompatible step remains the ticket's intended choice. The receiving desktop displays that kind in the effective Workflow and uses the original step again when it becomes valid. That display reconciliation creates neither an upload nor an Automation event.

The device registry advertises the highest supported record format as `reads`. An entry without `reads` is from a reader of format 24 or earlier. Publishing the capability does not rewrite ordinary records.

## Relationships

Every relationship is written in exactly one file, as the GUID of the other record.

| Relationship                      | Written in                                         |
| --------------------------------- | -------------------------------------------------- |
| Dependency                        | The blocked ticket: `blocked_by`                   |
| Subticket                         | The child: `parent`                                |
| Duplicate                         | The duplicate: `duplicate_of`                      |
| Related                           | The ticket whose id sorts first: `related`         |
| Discovered                        | The ticket the work was done on: `discovered`      |
| Project and Plan membership       | The ticket: `project`, `plan`                      |
| Linked Documents                  | The ticket or Plan: `documents`; the Plan's `spec` |
| Attachments                       | The ticket or Plan: `attachments`                  |
| Ordinary ticket and Document tags | The tagged record: `tags`                          |
| Grouped tags                      | The tagged record's `group_values`                 |
| Field value                       | The ticket: `fields`                               |
| A Project's field                 | The Project field: `project`, `field`              |
| Supporting Document               | The Activity: `document`                           |
| Originating Activity              | The Document: `origin_activity`                    |
| Originating Plan update           | The Document: `origin_plan_update`                 |
| Agent guide in use                | The Workspace instructions file: `guide`           |
| Project's Agent guide choice      | The Project: `workflow_guide`                      |
| Project topic scope               | The Document: `project`                            |

A file may arrive before a record it names. The relationship is then left out and reported; applying the same file again after the other record arrives completes it. Mentions and links inside Markdown text resolve once their target is present.
`blocked_since` orders dependencies the same way on every device. When changes from different devices together make a dependency loop, every device removes the dependency in the loop that began last; equal times fall back to the GUIDs. A dependency added by hand without a time counts as the earliest. A loop of parents is broken the same way, by the GUIDs alone.

The ticket that lost the relationship lists it in `blocked_by_removed` or `parent_removed`, as the other ticket's GUID followed by the time of the dependency when it has one. A parent link that is made again on purpose and removed again is listed once more, as the GUID followed by the number of that removal (`<GUID> 2`), so it is a removal of its own; a dependency made again has a new time. A desktop records a notice and an Activity entry for each item once, whether it removed the relationship itself or received the file; items are never taken out again. A removal that arrives together with a ticket new to that desktop is recorded as already read.

## Tag groups and assignments

The `ticket_tag_layout` record has the fixed ID `93833a4b-73e3-4fb3-833c-7a3363538cab`. Its body is a JSON object with `groups` in display order (each has an `id`, `name` and `look`), a `membership` object mapping stored tag names to group IDs, and `other_look`. A format-1 layout defaults groups to Tickets. A format-8 layout also has a `scopes` object with an entry for every group ID. Each entry lists the collections where a group allows one choice, using `tickets`, `documents` and `files`. An empty list applies the group to no collection. Once the layout uses format 8, it keeps that format when scope returns to Tickets or all groups are removed. Competing layout edits go to Needs review as one field.

A `ticket_tag_appearance` record has the tag's stable ID in the header and carries `name`, `color`, an optional `description` and an optional `icon`. The ID is UUID v5 using namespace `e8c8aa24-34c4-4e0a-a898-37456ce30366` and the exact stored tag name in UTF-8. The tag name is trimmed and lowercased at creation and kept when moving between groups. The `icon` field is a JSON string containing a built-in glyph or a base64-encoded static PNG thumbnail of at most 96 by 96 pixels and 48 KiB. One file per tag keeps artwork independently bounded. A built-in glyph name is 1 to 64 characters of `[a-z0-9_]`. A name this version does not know is accepted and drawn as a plain tag, so a newer version can add glyphs; a malformed name rejects the record. The record is written in format 9 when its icon is a built-in glyph beyond the five a released ticketd reads (`bug`, `pen_tool`, `sparkles`, `flask_conical`, `wrench`). Builds up to v0.2.0-rc.5 read format 8 yet know only those five, so they would accept the format, reject the glyph as a mistake and replace the file; they do not read format 9 and leave the file alone until updated. Otherwise the record is format 1, so those versions keep syncing ordinary tags. The format follows the current icon and is not sticky: choosing a legacy glyph, an image or no icon writes format 1 again. This version reads formats 1 to 11 and accepts any well-formed glyph name in a format-1 or format-8 file. A cleared icon is represented by absence. Files have no original image path and apply regardless of Attachment download settings.

Tickets, Documents and managed Attachments write each grouped selection as one `<group GUID> <stored tag name>` item in `group_values`. Each applicable group is one field for merge, so a selection and a concurrent clear can conflict. Ordinary tags combine as sets. Ticket formats 1–6 and Document formats 1–7 represent all selections in the flat `tags` list. Once a record uses a format that carries its grouped choices, it keeps that format through a clear or a move to Other tags. Tickets that require explicit collection scope use format 8. Unaffected Tickets keep their earlier encoding.

The reader projects the last-synced, local and incoming selections through the current layout before comparing edits. Moving a tag or changing where its group applies preserves the assignment's identity. If an assignment arrives before its layout, it can use the group ID from the file for merge. A waiting choice can appear in Other tags while the layout arrives. An assigned tag already used by another group waits for the layout. Each Workspace remembers the groups, scopes and memberships it has applied. An incoming choice can also wait if a historical scope or membership is absent from the current layout and both devices have changed that choice. Other fields can sync during that wait.

If a layout would give an item more than one value in an applicable group, the desktop keeps its earlier layout and retries after applying the arriving assignments. The Inbox names the affected Ticket, Document or file if the overlap remains. A legacy flat record with more than one value in a current group keeps its existing selection until the overlap is settled. Pending files survive restarts and interrupted sync.

Sync rewrites affected assignments after a layout edit so a newly connected Workspace can read them. If the layout is too large, or another device publishes a different layout first, assignments that depend on the unpublished layout wait for it. If the winning layout cannot be read, records with a current or previous assignment wait.

### Managed Attachment tags

A format-1 `attachment_tags` record carries only the managed Attachment's GUID, its ordinary `tags` and `group_values`. It has no Markdown body. The assignment record is published after the managed identity is in `attachments.json` and can be read before the bytes are downloaded. A desktop that sees assignments before the identity retries after the manifest arrives. Google Drive references and uploaded copies stored as provider references keep their assignments on the device that holds them.

Older desktops ignore the `attachment_tags/` folder. The managed manifest and bytes keep their existing formats. Backups preserve tag assignments and require a ticketd that reads the backup's Workspace format.

## Fields

### Ticket

| Field                              | Value                                                                         |
| ---------------------------------- | ----------------------------------------------------------------------------- |
| `ref`                              | Required. The Ticket reference; it never changes.                             |
| `title`                            | Required, not blank.                                                          |
| `status`                           | Required: Todo, In progress, In review, Done, Canceled or Duplicate.          |
| `project_status`                   | Format 20 or 21. GUID of the selected status. See below.                      |
| `assigned_agent`                   | Format 20. GUID of the saved Agent the ticket is assigned to.                 |
| `fields`                           | Format 20. Field values by field GUID. See below.                             |
| `project`, `plan`                  | GUID of the project and of the Plan.                                          |
| `parent`                           | GUID of the parent ticket.                                                    |
| `blocked_by`                       | GUIDs of the tickets that block this one.                                     |
| `blocked_since`                    | One `<GUID> <time>` item per blocking ticket: when it began to block.         |
| `blocked_by_removed`               | Dependencies sync removed to break a loop; see Relationships.                 |
| `parent_removed`                   | A parent sync removed to break a loop; see Relationships.                     |
| `related`                          | GUIDs of related tickets whose id sorts after this ticket's.                  |
| `discovered`                       | GUIDs of tickets discovered while working on this one.                        |
| `duplicate_of`                     | GUID of the canonical ticket.                                                 |
| `duplicate_restore`                | The status the ticket returns to when it stops being a duplicate.             |
| `duplicate_restore_project_status` | Format 20 or 21. Status paired with `duplicate_restore`.                      |
| `scoped_tags`                      | Formats 20 and 21. `true` where an earlier format would have been 8 or later. |
| `group_values`                     | Formats 7 and 8. At most one `<group GUID> <stored tag name>` item per group. |
| `tags`                             | Lowercase tag names.                                                          |
| `documents`                        | GUIDs of linked Documents.                                                    |
| `attachments`                      | GUIDs of attached files.                                                      |
| `trashed`                          | Whether the ticket is in Trash.                                               |
| `following`                        | Whether the person follows the ticket.                                        |
| `reminder`                         | When the Ticket reminder is due.                                              |
| `source_*`                         | External-source provenance; see below.                                        |

The text after the header is the description. Activities and Implementation evidence follow as sections, oldest first.

ticketd writes `project_status`, `assigned_agent` and `fields` with GUIDs; [names work by hand](#names-written-by-hand). A desktop keeps an entry whose record it does not have, and writes it back with every later change to the ticket. A file of any format may add them by hand; ticketd writes it back as format 20 or 21 as described above.

```yaml
fields:
  "5b1e0000-0000-4000-8000-000000000001": "2026-12-04"
  "a09b0000-0000-4000-8000-000000000002": 12.5
```

A value under `fields` takes one of these forms. The type is checked only by a desktop that knows the field.

| Field type      | Value                                                             |
| --------------- | ----------------------------------------------------------------- |
| Text, link      | Text in quotes                                                    |
| Number          | A bare number of at most 15 significant digits; `12.50` is `12.5` |
| Date            | Text in quotes such as `"2026-12-04"`                             |
| Checkbox        | `true`; an unticked box has no line                               |
| Single choice   | The option's GUID, in quotes                                      |
| Multiple choice | A list of option GUIDs                                            |

ticketd writes each field's name as a comment after its value, and reading ignores it. For a choice the comment also names the option (`# Channel: Newsletter`), or each option of a list has its own. A desktop stores a value as soon as it arrives, with or without its field. One that knows the field rejects a file whose value has the wrong form; a link is `http`, `https` or `ticketd://`, a date is a real day, a number is at most 10^18 either way, and text is one line. An option GUID is kept even when its option is deleted or has not arrived; a name that the field doesn't offer rejects the file. A field of type `agent` takes no value: the Agent travels as `assigned_agent`. Each field's value merges on its own.

Each field merges on its own. Lists combine both desktops' changes. Any other value changed on two desktops goes to Needs review. `status` and `project_status` are one value: both come from the same desktop, or they go to Needs review together.

A ticket can name a status it cannot show: one that has not arrived, is deleted, or belongs to another Project or kind. Its kind applies, and it shows the status it would take on a move to its Project: the one with the same name and kind, else the kind's default. The desktop keeps the named status and writes it back until the ticket's status changes, so the ticket shows it if it fits again. Nothing is uploaded for this: every desktop reads the same files the same way.

A format-20 file writes `group_values` only when the ticket carries grouped tags, and `scoped_tags: true` when it uses a change to Tickets scope. So a ticket that drops its format-20 entries is written byte for byte as it was before them.

#### Names written by hand

A person can write names where ticketd writes GUIDs, in a ticket's file only. Capital letters do not matter.

```yaml
status: Drafting
assigned_agent: folio
fields:
  Publish date: 2026-12-04
  Channel: Newsletter
  Topics: [paper, studio]
```

- `project_status` and `duplicate_restore_project_status` take a status in the ticket's workflow. Projects without private statuses share Workspace choices. `status` takes such a status or a kind; an exact status name wins.
- `assigned_agent` takes an Agent's name or handle.
- A key under `fields` takes the name of a field of the ticket's Project, or of one the ticket holds a value for. A choice takes option names. Quote a name that YAML would read as a number or `true`.
- The Project is the one the file names. Names are looked up after the run's Projects, statuses, Agents, fields and options are applied.
- Changing one of `status` and `project_status` since the last sync is enough, and the other follows. Where the file has the old `# status origin:` comment, or none, the change counts as made by hand. A new origin means ticketd wrote both lines, so neither is changed.

A value with only one meaning is accepted and written back in ticketd's form:

| Written                              | Read as                 |
| ------------------------------------ | ----------------------- |
| A date without quotes                | The date                |
| A number in quotes                   | The number              |
| `yes`, `no`, `"true"` for a checkbox | Ticked or not ticked    |
| One choice given as a list           | That choice             |
| One text for a multiple choice       | A list with that option |
| `false`, `[]` or nothing             | No value, for any type  |

A number or `true` for a text or link field is refused: put it in quotes.

An unknown name, a name that fits two records, a field given twice, a wrong value, or two changed status lines that disagree refuse the whole file. The ticket stays as it was and the notice names the line and the valid choices. The file is left as written until the ticket next changes in ticketd, as any rejected file is. The next run after the file is corrected takes it. When a file is accepted, the desktop writes it again with GUIDs, once. A refused name that arrives later is not tried again on that desktop until the file changes; a desktop that knows the name writes the GUIDs.

An externally sourced ticket carries `source_provider`, `source_external_id`, `source_locator`, `source_display`, `source_url`, `source_origin` (imported or published), `source_linked_at`, `source_authority` (external or local), `source_authority_changed_at` and `source_state_category` (open, completed, not_planned, duplicate or unknown). The observed state can also carry `source_state_name` (the tracker’s display label), `source_updated_at` and `source_partition` (the provider-defined part, such as a GitHub repository). The identity and observation travel between devices. Connection settings, IDs and removal state stay on each device.

When the ticket has cached provider details, it includes the optional
`source_provider_name` and `source_provider_icon_svg` fields. The desktop displays
the mark as an image and uses the provider name when it has no covering local connection.

Formats 1 and 2 use `source_state` (open or closed) and optional `source_closure_reason`. A reader converts a closed issue whose reason is absent or marked unknown to the unknown category. For GitHub it recovers the display label from the state and derives the repository from the saved URL and locator. Older clients leave files with newer formats untouched.

Public GitHub issue IDs are numeric. Formats 2 and 3 carry GitHub Enterprise issue IDs as `@<host>:<id>` and unverified GitHub issue IDs as `@:<id>`. When reading a legacy numeric ID, ticketd verifies the host from the saved issue URL and locator. Missing or ambiguous host evidence leaves the ID unverified.

Format 3 includes a nondefault Enterprise port in the ID as `@<host>:<port>:<id>`. When a saved issue URL and locator establish the port, ticketd also qualifies earlier hostname-only IDs on read.

When two desktops observe different IDs for an already-linked GitHub issue, the latest issue update timestamp determines which identity the ticket keeps. This covers host verification and repository transfers. Equal timestamps are ordered by the field values. Concurrent links to different issues keep the lower provider and ID pair in text order. The winning issue ID, location, and associated observation travel together.

Confirming the host or following a transfer preserves the receiving desktop's pause
after a connection was removed and the issue conversation already cached there.

### Activity section

Starts with the line `<!-- ticketd:activity -->`, then its own header and the brief as Markdown. A Plan's file holds its Plan updates the same way, and `document` is the update's Details or linked Document.

| Field         | Value                            |
| ------------- | -------------------------------- |
| `id`          | Required. The Activity's GUID.   |
| `reported_at` | Required.                        |
| `updated_at`  | Required.                        |
| `agent`       | The editing agent.               |
| `document`    | GUID of the supporting Document. |

### Implementation evidence section

Starts with the line `<!-- ticketd:evidence -->`, then a header only.

| Field                      | Value                                                             |
| -------------------------- | ----------------------------------------------------------------- |
| `id`                       | Required. The evidence's GUID.                                    |
| `kind`                     | Required: pull_request, commit, branch, worktree or verification. |
| `name`, `value`            | Required, not blank.                                              |
| `created_at`, `updated_at` | Required.                                                         |
| `agent`                    | The editing agent.                                                |

If evidence has earlier versions, the ticket or Plan file uses format 12.
Its evidence section includes a `versions` sequence of JSON strings, one per
earlier state. Each carries a GUID, kind, name, value, update time and optional
editing agent. Earlier saves merge as an append-only set while the evidence
exists. Current fields use the ordinary sync merge and conflict rules. A
previously archived state carried forward by an older writer leaves the newer
current save in place. A deliberately repeated value carries a new save time.
Earlier versions accept the same stored names and values as the current evidence section.

Worktree values in both current and earlier states are written as short labels,
using the folder name for a path. The computer that recorded the Worktree keeps
its full local value. A Plan's file holds its Implementation evidence the same way.

A Ticket or Plan that fits the record file limit without its earlier evidence
can store its full format-12 text in immutable pages when the history brings it
over that limit. Its format-13 root has the record kind in the header and a JSON
array of page digests and versions in the body. A reader verifies the pages,
then applies the assembled record with the usual merge rules. An unavailable
page delays that record until a later sync. Clients that see the format-13
root and cannot read it leave it alone. The root of a Ticket with format-20
entries says format 20 instead: a ticketd that reads pages but not those
entries would otherwise take the root apart and replace it.

Current Ticket and Plan writers add an evidence-history comment to their
file header. If a pending older writer replaces a paged root with an
unmarked inline file, the last synced desktop preserves evidence the writer
may never have seen. A marked client can deliberately remove evidence and
produce a smaller inline file.

### Plan event section

Only a Plan's file has these (format 10). Starts with the line `<!-- ticketd:plan_event -->`, then a header only. Events are made once and never edited, so they merge as a set by GUID.

| Field           | Value                                                                                                                                                                                                                                           |
| --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`            | Required. The event's GUID.                                                                                                                                                                                                                     |
| `kind`          | Required: plan_renamed, plan_purpose_changed, plan_spec_changed, plan_archived_or_reactivated or plan_evidence_changed.                                                                                                                         |
| `from`, `to`    | The old and new value. A rename has both; a spec change at least one (Document GUIDs kept as text); an archive change has `to` of `archived` or `active`; an evidence change has exactly one (the evidence name); a purpose change has neither. |
| `evidence_kind` | Required for plan_evidence_changed: pull_request, commit, branch, worktree or verification.                                                                                                                                                     |
| `occurred_at`   | Required.                                                                                                                                                                                                                                       |
| `agent`         | The editing agent.                                                                                                                                                                                                                              |

Applying a file records no event of its own, and a Plan's updates, evidence, events and files are never published to GitHub or any external source.

### Record origin

Record-origin files share the creation facts of Activities, status changes,
Implementation evidence, Documents, managed Attachments, and explicit ticket links to
Documents or managed Attachments. Each fact has its own stable `id`. A second attach
action for the same ticket and item has another ID. Repeated delivery keeps the same fact.
The item and the fact can arrive in either order.

| Field               | Meaning                                                                                           |
| ------------------- | ------------------------------------------------------------------------------------------------- |
| `record_kind`       | `activity`, `status`, `evidence`, `attachment`, `attachment_link`, `document`, or `document_link` |
| `record_id`         | The item GUID. For `status`, this is the same as the origin GUID.                                 |
| `ticket_id`         | The ticket GUID for a status, Activity, evidence, or explicit ticket link                         |
| `created_at`        | The time the item or link was recorded                                                            |
| `actor`             | Short author or agent label when known                                                            |
| `device_label`      | Short name of the originating desktop when known                                                  |
| `checkout_label`    | Short checkout or worktree folder label when known                                                |
| `channel`           | `command_line`, `desktop`, or `automation` when known                                             |
| `source_label`      | Short item source label when known                                                                |
| `from_status`       | Previous status, required for a status origin                                                     |
| `to_status`         | New status, required for a status origin                                                          |
| `work_action`       | `start`, `progress`, or `finish` for an Activity recorded by a work command                       |
| `from_status_id`    | GUID of the Project status the ticket left                                                        |
| `to_status_id`      | GUID of the Project status it moved to                                                            |
| `today_day`         | Effective Today calendar date on the originating device for a transition into or out of Done      |
| `today_order`       | Optional order within the ticket's effective Today day                                            |
| `today_wall_day`    | The originating device's wall-clock Today date, present only when it is earlier than `today_day`  |
| `today_predecessor` | Optional GUID of the previous observed transition into or out of Done for this ticket             |

A Workflow result's move and Activity origins carry the same saved Agent GUID in `agent`, with the creation name in `actor`. When a status or Activity origin carries this GUID or an outcome, it uses format 25. A status origin otherwise uses format 23 when it carries `today_day`, including when it also names Project statuses. Without `today_day`, a status origin uses format 20 if either Project status ID is present and format 1 otherwise. Older readers leave an origin alone if they do not support its format. A move between two statuses of one kind has equal `from_status` and `to_status`.

Past reads a ticket's numbered transitions in their recorded order on each effective day, even when the clock moved back and the intermediate ticket states never synced. An origin can supersede its predecessor for the same effective day even if the predecessor's file arrives later or has no order. A later local observation can supersede a snapshot with no origin on the same day. Independent transitions with the same number use the origin GUID to settle ties. An unnumbered transition with no known successor is compared by its wall-clock time.

A completion recorded after the clock moved back across the Today boundary can tick a to-do even if the to-do's wall time looks newer. The to-do can carry its effective `added_day` and the `seen_completion` origin of a Done status already visible when it was added. An addition on a later effective day or after seeing that completion stays open. On the same effective day, an addition made independently of the rolled-back completion can be ticked when the two sync. Personal ticks and unticks still take precedence.

These files have no body. Labels have at most 80 characters, with no path separators or
control characters. Older versions skip the separate record kind and ignore the status
origin comment when reading the ordinary ticket file. Current status comes from the
ticket's `status` field. A desktop initially shows a status change observed through that
field and replaces it in the Activity feed when the exact recorded transition arrives.
An older writer's status changes have no origin comment and remain visible.

### Document

| Field                | Value                                                                                                                                    |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `title`              | The explicit title, when the Document has one.                                                                                           |
| `summary`            | The author's one-line summary (format 5); left out when none.                                                                            |
| `created_at`         | Required.                                                                                                                                |
| `group_values`       | One `<group GUID> <stored tag name>` item per selected applicable group (format 8 or 11). Optional in format 11.                         |
| `tags`               | Lowercase tag names. Holds ordinary tags when grouped selections are encoded separately.                                                 |
| `origin_activity`    | GUID of the Activity whose details created the Document.                                                                                 |
| `origin_plan_update` | GUID of the Plan update whose details created the Document (format 10). A Document has at most one origin.                               |
| `trashed`            | Whether the Document is in Trash.                                                                                                        |
| `kept`               | Whether Activity details were kept as a standalone Document.                                                                             |
| `pinned`             | Whether the Document is pinned.                                                                                                          |
| `role`               | One of `workflow_guide`, `tickets`, `updates`, `documents`, `files`, `evidence` or `plans` (format 6). Omitted for an ordinary Document. |
| `project`            | Project GUID (format 11). Allowed on Documents with a topic instructions role.                                                           |
| `instruction_mode`   | `append` or `replace` (format 11). Requires `project`. Omission on a Project topic reads as `append`.                                    |

The text after the header is the Document body. A topic Document with no
`project` belongs to the Workspace. A Project topic waits for its Project to
arrive before taking its scoped role. Concurrent changes to `instruction_mode`
merge as one field and go to Needs review when the choices differ.

If two Documents claim the same topic within the same Workspace or Project
scope, the lower Document GUID keeps the slot, including in Trash. The other
becomes an ordinary Document, with `role`, `project`, and `instruction_mode`
cleared and its GUID and Markdown preserved.

### Workspace instructions

The agent guide choice has `kind: workspace_instructions` and uses the fixed GUID `9d943266-7ac1-491a-ac3f-8244d48f7e14`. The file has no text after the header.

| Field   | Value                                                                                                                                               |
| ------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `guide` | The GUID of the agent guide in use, or `"trashed <GUID>"` for a guide awaiting Restore. When omitted, there is no guide in use or awaiting Restore. |

The field merges as one value and goes to Needs review when desktops make different choices. The file is first written when the choice changes. A choice waits for its live agent guide to arrive. Trashing the guide in use clears the choice on each desktop, whichever file arrives first. The Restore action becomes available when the Document's Trash arrives. A plain Restore leaves no guide chosen.

### Plan

| Field         | Value                                                   |
| ------------- | ------------------------------------------------------- |
| `name`        | Required, not blank.                                    |
| `archived`    | Whether the Plan is archived.                           |
| `spec`        | GUID of the Plan's spec Document.                       |
| `documents`   | GUIDs of the Plan's Documents.                          |
| `attachments` | GUIDs of the files the Plan holds directly (format 10). |

The text after the header is the Plan's purpose. After it come the Plan's Activity (Plan update), evidence and event sections, oldest first.

### Project

| Field            | Value                                                                                                                                                                                                                                         |
| ---------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`           | Required, not blank.                                                                                                                                                                                                                          |
| `archived`       | Whether the Project is archived.                                                                                                                                                                                                              |
| `workflow_guide` | The Project's choice (format 11). Omitted for **Use Workspace default**. An Agent guide Document GUID selects that guide. `"none"` means **No guide**. `"trashed <GUID>"` means **No guide** with a previously chosen guide awaiting Restore. |
| `status_source`  | Format 21. `workspace`, `private`, or `built_in`. If omitted, Projects with live private definitions use them and other Projects follow the Workspace.                                                                                        |

A Project file has no text after its header. Files in formats 1 through 3 omit
`archived` and are read as Active. Archive and reactivation merge as changes to
the `archived` field. Existing ticket links keep the Project GUID and resolve
once both records arrive.

`status_source` merges as one field. Different concurrent choices go to Needs
review. Private status definitions that arrive for a Project explicitly using
another source stay dormant. A ticket may wait for its chosen status when the
Project choice and definitions arrive separately.

`workflow_guide` merges as one field. Different concurrent choices go to Needs
review. A choice by GUID waits for its live Agent guide Document. Trashing
the selected guide sets the Project to **No guide** with its former guide ID
recorded. This also converges if the `"trashed <GUID>"` choice arrives before
the Document's Trash. The choice suppresses the guide immediately and enables
Restore when the matching trashed Document arrives. A plain Restore makes the
guide available to choose again.

### Board

| Field        | Value                                                                                                          |
| ------------ | -------------------------------------------------------------------------------------------------------------- |
| `name`       | Text                                                                                                           |
| `created_at` | Time                                                                                                           |
| `trashed`    | `true` or `false`                                                                                              |
| `withdrawn`  | `true` once Undo has taken back a board that a move made                                                       |
| `groups`     | A set of `<group GUID> <name>`, one or more for each group; readers take the greatest name. Omitted when empty |
| `trashed_at` | Time, while in Trash                                                                                           |

When two desktops move the same board or note to Trash, the later `trashed_at` wins and nothing goes to Needs review. A note on a trashed board keeps its own fields.

A board file has no Markdown body. Every desktop creates its own Scratchpad, so it has a file only once it has groups, under the GUID `6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11`.

### Note

| Field        | Value                                                                        |
| ------------ | ---------------------------------------------------------------------------- |
| `board`      | The GUID of the note's board                                                 |
| `x`, `y`     | Whole canvas pixels; either can be negative                                  |
| `width`      | Whole canvas pixels                                                          |
| `color`      | `red`, `orange`, `yellow`, `green`, `teal` or `purple`; omitted for no color |
| `created_at` | Time                                                                         |
| `withdrawn`  | `true` once Undo has taken the note off its board; Redo sets it back         |
| `tags`       | The note's ungrouped tags. Changes from two desktops merge                   |
| `group`      | The GUID of the note's group; omitted for none                               |
| `connects`   | A set of the GUIDs of the notes its connectors reach; omitted when empty     |
| `tickets`    | GUIDs of the tickets made from the note                                      |
| `documents`  | GUIDs of the Documents made from the note                                    |
| `trashed_at` | Time, while the note is in Trash; this is not `withdrawn`                    |

The body is the note's Markdown. When two desktops change `board`, `x`, `y`, `width` or `color` differently, the greater value wins on both and nothing goes to Needs review. `board`, `y` and `x` are taken together, from one side. Two values of `group` settle the same way; `connects` and `groups` merge as sets. The name of who wrote a note follows its body and is never a review of its own. A new body beats `withdrawn` only when the two desktops’ bodies differ.

### Project status

One file per status. A Project owns a format 1 definition. The Workspace owns a format 21 definition with `workspace: true`. A named Workflow owns a format 25 definition with its GUID in `workflow`. An explicit `start` also requires format 25. The owner fields are mutually exclusive. A legacy definition without an owner stays dormant. An existing owned status keeps its owner across sync.

| Field         | Value                                                     |
| ------------- | --------------------------------------------------------- |
| `project`     | GUID of the owning Project.                               |
| `workspace`   | `true` for a Workspace status. Otherwise absent.          |
| `name`        | Required, not blank, at most 80 characters.               |
| `status_kind` | Required: Todo, In progress, In review, Done or Canceled. |
| `color`       | Required: a tag color.                                    |
| `position`    | A whole number, in quotes. Statuses are listed by it.     |
| `default`     | Whether it is the default status of its kind.             |
| `trashed`     | Whether it is deleted. A status file is never removed.    |

Each field merges on its own. Any value changed on two desktops goes to Needs review. The four statuses a Project's first change creates have fixed IDs, made from the Project's ID and the kind, so two desktops that first change one Project apart merge them from how they started. A desktop that has not finished a sync run since a restore
or a reconnect sends the difference to Needs review instead. `position`, here and
on options and Project fields, never goes to review: the file's is taken. Two
desktops can each add a status of one name; both stay.

### Artifact

An Artifact file is format 17. Its header carries `title`, `summary`, `type`, `origin`, `alternative_of`, `tags`, `links`, `archived` and `favorite`. The last two are written only when set. `links` is a set of JSON strings, one for each explicit link: the owner's kind and GUID, the pinned version GUID (empty follows current) and the link's origin. Links written in text travel with that text.

After the header comes one `artifact_version` section for each version: `number` (a display label), `predecessor`, `starting_version`, `restored_from`, `kept_aside` (a stale save that never asked to be current; a later version whose `restored_from` names it applied its changes), `created_at`, `primary`, `origin`, `members`, the JSON list of each member's name, role, File GUID, payload ID, file name, size and SHA-256, and `note`, the optional line saved with the version. `origin` records the author and device of a save.

An `artifact_choice` section records a person settling versions saved apart: `chosen`, `contenders` (the versions they chose between), `seen` (earlier choices already known), `created_at` and `origin`.

An `artifact_acceptance` section records who accepted one exact version: `version`, `created_at` and `origin`.

An `artifact_grouping` section is one fact about a grouping of older Files that made the Artifact: `fact`, `grouping` (the grouping's GUID), `created_at`, and by `fact`:

- `item`: a confirmation, with `proposal`, `title`, `created` (the JSON of what it made) and `origin`.
- `undo`: a person undid that confirmation, with `origin`.
- `kept`: work done on the Artifact overrode the undo named in `undo`.

An undone Artifact keeps its file. Removal is never written: a desktop removes the Artifact from its library when every `item` has an `undo` that no `kept` names and nothing differs from what a confirmation created, counting links written in other records' text and alternatives. So an older copy cannot bring it back, while work saved, linked, pinned, accepted or released apart from the undo does. An undo names only the confirmations its desktop knew. No File or payload is removed. The Artifact and version GUIDs a grouping makes are derived from the grouped contents, so two desktops confirming the same grouping make one Artifact; its `origin` is the earlier of the two.

An `artifact_release` section records that cleanup gave up a version's contents: `version`, `created_at` and `origin`. The version's section stays, and release sections are only ever added, so a desktop that has not read one cannot undo it. A release takes effect while the version is not current, competing, accepted, pinned or discussed; a pin, discussion or acceptance made apart from the release holds the version again. Releasing removes nothing from `attachments/`.

A version, a choice, an acceptance, a release and a grouping fact never change, so two desktops combine their sections by ID and none is removed. Which version is current is not stored: each desktop derives it from the sections. Versions saved apart from the same base leave it unresolved until a choice names them all.

Every payload a version names is stored in `attachments/` under its payload ID before the file that names it is written, and the File's identity is in `attachments.json`. A file whose payloads cannot be offered from a desktop waits there. A desktop that reads an Artifact before the identities of its Files keeps the whole record waiting and applies it when they arrive. A desktop that downloads Files automatically fetches the payloads it is missing and checks each against its SHA-256. Older desktops do not read `artifacts/`. No Chat, draft or path on a disk is written.

### Ticket field

| Field  | Value                                                                                                      |
| ------ | ---------------------------------------------------------------------------------------------------------- |
| `name` | Required, not blank.                                                                                       |
| `type` | Required: `text`, `number`, `date`, `link`, `checkbox`, `single`, `multiple` or `agent`; it never changes. |

Field definitions use format 1 until promotion from a Project to the Workspace.
After promotion, the definition and its options use format 21 with
`workspace_protected: true`. This prevents an older Project editor from
overwriting a shared definition. If a legacy edit arrives while promotion is
being published, keep the protected definition and send the edit to review.
Placement files carry ownership separately. There is no text after the header.

### Field option

One option of a choice field. Every Project that uses the field shares it.

| Field      | Value                                                                                 |
| ---------- | ------------------------------------------------------------------------------------- |
| `field`    | Required. GUID of the ticket field.                                                   |
| `name`     | Required, not blank.                                                                  |
| `color`    | Required: `neutral`, `red`, `orange`, `yellow`, `green`, `teal` or `purple`.          |
| `position` | A whole number in quotes; lower comes first.                                          |
| `trashed`  | Whether it was deleted. Tickets keep its GUID, so restoring it brings the value back. |

An option can arrive after a ticket that uses it. The value waits. Options use
format 1 unless protected by promotion as described above. There is no text
after the header.

### Project field

One placement per owner and field. A Project placement uses format 1 and a version 5 UUID derived from the Project and field IDs. A Workspace placement uses format 21 and a stable ID derived from the Workspace scope and field ID. A legacy placement with neither owner stays dormant. A placement cannot switch between the Workspace and a Project.

| Field       | Value                                                                  |
| ----------- | ---------------------------------------------------------------------- |
| `project`   | GUID of the owning Project.                                            |
| `workspace` | `true` for Workspace fields. Mutually exclusive with `project`.        |
| `field`     | Required. GUID of the ticket field.                                    |
| `position`  | A whole number in quotes; lower comes first.                           |
| `on_cards`  | Whether cards show the field.                                          |
| `types`     | Names of the tags of the Type group it is limited to; empty means all. |
| `trashed`   | Whether the owner removed the field. Ticket values are unchanged.      |

Project placements with local overrides also use format 21. A missing override
continues to follow the Workspace, even after the Project changes another setting.

| Field               | Value                                                                                                    |
| ------------------- | -------------------------------------------------------------------------------------------------------- |
| `inherited`         | `true` when this Project placement customizes a Workspace field.                                         |
| `position_override` | A quoted integer for the local order. A private field can also have a local rank among Workspace fields. |
| `cards_override`    | `show` or `hide` on this Project's cards.                                                                |
| `types_override`    | A JSON array of type names encoded as text. An explicit empty array allows all types.                    |

Setting `trashed` on an inherited placement excludes the field in this Project.
Sync retains the placement and the ticket values. Restoring the placement restores
its local settings.

### Automation agent

| Field                                                 | Value                                                                                                                                                                                    |
| ----------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`                                                | The agent's name.                                                                                                                                                                        |
| `harness`                                             | Required: claude-code or codex.                                                                                                                                                          |
| `model`                                               | The model; left out for the harness's own default.                                                                                                                                       |
| `turn_limit`, `time_limit_minutes`                    | Required. Whole numbers of at least 1.                                                                                                                                                   |
| `read_files`, `edit_files`, `run_commands`, `use_web` | What the agent may do.                                                                                                                                                                   |
| `any_command`                                         | With `run_commands`, any command may run. Left out or false: only the listed ones.                                                                                                       |
| `allowed_commands`                                    | With `run_commands`, and without `any_command`, the only commands allowed; none listed allows none. Their order is not kept.                                                             |
| `trashed`                                             | Whether the agent was deleted.                                                                                                                                                           |
| `connector_requests`                                  | Format 24. The requested connector IDs and optional `connector/tool` pairs. Each pair also needs its connector ID in the list. Within an ID, `%` and `/` are escaped as `%25` and `%2F`. |

For example, `["linear", "linear/create_comment"]` requests Linear reads and the comment tool. A connector or tool that is unavailable on this computer remains in the record. Concurrent changes merge by ID. Removing a connector also removes all its requested tools. Each computer approves reading and each requested mutation separately. Removing a choice takes effect on a computer as soon as the change arrives, and adding the choice back needs local approval again. The file carries only the IDs. Local approval, tool revisions, accounts and credentials stay on the computer. Older versions preserve the entire format 24 file and hold local edits until they can read it. The reader also accepts a preview Automation agent file with `connector_requests` at format 21 or 22. It writes those requests at format 24.

The text after the header is the agent's instructions. Codex requires `any_command: true` when `run_commands` is on.
When both desktops edit the command policy and disagree about the harness or command switches,
Workspace sync keeps the local policy and offers each desktop's whole policy in review.
With the same harness and switches, allowlist edits merge as a set.

### Discussion

A comment thread on another record (format 16, or 18 when it is on an Artifact or has an Artifact as an outcome). The file has no text of its own; each comment and each outcome is a section. Folders are skipped by a ticketd that does not know them, so such a desktop never reads or replaces these files.

| Field          | Value                                                                                                                                                                                         |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `source_kind`  | Required: `document`, `ticket`, `ticket_update`, `attachment`, `plan` or `artifact`. A new kind of source in a released format needs a new `format`.                                          |
| `source`       | Required: the GUID of the record discussed; for `ticket_update`, `<ticket GUID>/<Activity GUID>`. A discussion that arrives before its source is kept and shows once the source does.         |
| `anchor`       | The passage, as one JSON text: `quote`, `original_quote`, `prefix`, `suffix`, `position` and `revision`. Left out for the whole record. It merges as one field.                               |
| `pinned`       | For a File: the location the discussion is on now, as one JSON object carried as stored. It names the reviewed revision, its bytes, the filename and the place in it. It merges as one field. |
| `original_pin` | The location first pinned, written with `pinned`.                                                                                                                                             |
| `resolved_at`  | When it was resolved. Left out while open. Resolved on two desktops keeps the earlier time.                                                                                                   |
| `created_at`   | Required.                                                                                                                                                                                     |
| `updated_at`   | Required. The later time wins.                                                                                                                                                                |

A place in an HTML report may carry `steps`, what was done on the page before the place was picked, oldest first and at most 30: each has `selector`, and `value` for a field or `checked` for a checkbox or radio; neither marks a control that was used. Left out when there are none. A password, a payment card (`cc-*` autocomplete), a one-time code or a chosen file is never written.

On an `artifact`, `source` is the Artifact's GUID and both locations also carry `artifact`: `version_id` and `member`, the name of the File in that version. A discussion that arrives before its Artifact or version is kept and reads as unavailable until they do. A version a discussion is pinned to, or was first pinned to, is protected from cleanup, resolved or not.

The place in a location is its `locator`, named by `kind`: `whole`, `image_region`, `pdf_region`, `html_passage`, `time`, `design`, `slide` or `cells`. Regions are in parts of 10000. `design` names the `screen` and, when shown, its `state`, the `flow` and `step`, the `title` shown, and an element (`selector`, its `words`, whether it is a `control`) or a region (`x`, `y`, `width`, `height`; no size is a point). A `design` place may also carry `wish`, the `width` and `height` in CSS pixels that the person wishes the part to have. The format number did not change for it: the location is carried as stored, so a ticketd without the field keeps it, and the comment's words say the size too. `slide` carries the `number`, the deck's own slide `id` and the `title`. `cells` carries the `sheet_id` (none for a text table), the `sheet` name and the `range` in A1 form. A ticketd that does not know a `kind` keeps the location as stored and shows its `words`.

A comment or reply starts with the line `<!-- ticketd:comment -->`, then a header and the comment's Markdown: `id`, `parent` (the GUID of the comment in this file that it answers), `kind` (left out for a comment), `created_at`, `updated_at` and `agent`.

The `kind` `question` marks an Agent's design question: the first entry of a Discussion on a Design, with `agent`. Everything a person reads is in its Markdown: the question as one line, then, after an empty line, the ready answers as a list numbered from `1.` with at most three items. The kind is free text and the format number did not change for it: a ticketd that does not know it keeps the entry as it is and shows the question and the list. An answer is one more entry, and resolves the Discussion.

An outcome, what the conclusion became, starts with `<!-- ticketd:outcome -->`, then a header and, when there was one, the passage it was drawn from: `id` (a GUID made from `action`), `action` (what the outcome is recorded under), `kind` (`ticket`, `document`, `implementation` or `artifact`), `target` (the ticket, Document or Artifact GUID, or the name of the folder an implementation was seen in, never its path), `created_at`, `agent`, `revision` and `partial`. For an `artifact` outcome, the result of a revision request, `revision` is the version GUID and is absent when no new version was created; the request and its right to publish stay on the computer that made it. A target that has not arrived is shown as not here yet.

Comments and outcomes added on different desktops are all kept, oldest first, and no file removes one by leaving it out. Two different values under one `id` go to Needs review.

A Discussion file holds only the shared thread. Chats, transcripts, tool activity, queued input, approvals, Agent requests, change requests, sessions and their resets, delivery receipts, context selections and saved memories are never written to it, and applying it starts nothing.

### Automation

| Field     | Value                               |
| --------- | ----------------------------------- |
| `name`    | The Automation's name.              |
| `trashed` | Whether the Automation was deleted. |

The text after the header is one `json` code block holding the trigger, the conditions and the steps. Steps nest (an If has a Yes and a No list, and a step may have a failure list), which a header's flat fields cannot hold, and each step names its agent by GUID:

<!-- prettier-ignore -->
``````text
---
kind: automation
format: 1
id: "5a1d7c3e-9b2f-4e6a-8c0d-1f2e3a4b5c6d"
name: "Triage new bugs"
trashed: false
---
```json
{
  "schema_version": 1,
  "trigger": {
    "kind": "tag_added",
    "tag": "bug"
  },
  "conditions": [],
  "steps": [
    {
      "id": "0c9b8a7d-6e5f-4d3c-8b2a-1f0e9d8c7b6a",
      "kind": "run_agent",
      "agent_id": "7e6d5c4b-3a2f-4b1c-9d0e-8f7a6b5c4d3e",
      "execution_folder": "C:\\code\\web-app",
      "on_failure": null
    }
  ]
}
```
``````

The block is one field. A change to it on one desktop replaces it on the others, and a change on two desktops goes to Needs review as a whole: the review takes one desktop's trigger and steps or the other's, and does not combine them. A block that is not a definition as ticketd writes one (JSON of this shape, every step with an id of its own, tags in lowercase) rejects the file. `schema_version` is the shape of the block; a higher one than this version reads rejects the file too.

A block that names a Project status by ID (`to_project_status` and `from_project_status` of a status trigger, `project_status` of a status check or change) or uses the `agent_assigned` trigger has `schema_version` 2, and its file says `format: 20`. An older ticketd then leaves the file alone. Every other Automation keeps `schema_version` 1 and `format: 1`.

Deleting an Automation or an agent sets `trashed`; the file stays, as sync deletes none. An agent can be deleted on one desktop while another desktop adds a step that runs it. Both changes are kept: the step then has no agent, and the Automation cannot be switched on until the step is given one.

### Agent memory

One file per saved memory, in format 14. The text after the header is what the Agent remembers.

| Field          | Value                                                                                  |
| -------------- | -------------------------------------------------------------------------------------- |
| `agent`        | Required. The Agent's GUID.                                                            |
| `project`      | GUID of the Project the memory applies to.                                             |
| `all_projects` | Whether it applies to all of this Agent's Projects. Never set with `project`.          |
| `source`       | A `ticketd://` link to where it was taught. It may not open elsewhere.                 |
| `created_at`   | Required.                                                                              |
| `forgotten`    | The person forgot it or deleted its Agent. The file then has no text, scope or source. |
| `alternatives` | The competing versions of a memory changed differently on two desktops.                |

A memory with neither `project` nor `all_projects`, or whose Agent or Project is not on the desktop, is kept and never recalled. Forgetting wins over every other change to the same GUID, and an older copy of the file is replaced again. A change to the text or scope on two desktops is not sent to Needs review: both versions are kept in `alternatives`, every desktop holds the memory back from recall, and editing it on any desktop settles it.

## What stays on the device

These are never written to a sync file: Project checkout folders and remotes, Attention inbox entries and their read state, recently opened Documents, credentials, source connection settings, the conversation and refresh state fetched from an external source, publication attempts, automatic history entries, the time a ticket or Document last changed, whether an Automation is on, how far it has read the Workspace event log, Workspace events, Automation runs, and memory suggestions the person has not accepted.

Ordinary tags with no assignments and no appearance record stay on the device. Group membership and customized appearances travel even when no ticket uses the tag.

A Project that arrives from another device has no checkout folder or Project remote until set on this device. An Automation that arrives from another device is off until it is switched on on this device, whatever it is on the device it came from. One that is on here and arrives changed so that a step is unfinished, or deleted, is switched off here.

## Files that are not records

Beside the record folders, a Workspace folder holds:

- `devices.json`: the device registry. Each desktop that joined the folder is listed under its device id with its name, its two-letter device code, the time it last uploaded a change and `run`, a random token it replaces on its first run after each launch of the app (a desktop that finds a token there it did not write is a copy of that Workspace file and joins as a new desktop). `retired` lists the codes a desktop of the folder held and gave up. A desktop joining with a code that is listed either way takes a new one.
- `attachments.json`: an entry per managed Attachment with its display name, file name, size, SHA-256 and storage version, written without indentation. Format 2 adds a history keyed by Attachment ID. Each history names its current entry and carries each revision's identity, timestamps, author, optional kept label and immutable payload receipt. Format 3 records replacement and expiry times. Format 4 also records explicit merges, including the source Attachment ID, original upload date and tag snapshot, frozen source revision, target kept revision, write request ID, and any Undo. The request ID deduplicates retries independently of the immutable kept link. Both immutable payload receipts must be present before a merge is published. The source's ordinary link uses the frozen revision until Undo, independently of later source-head updates from another device. Expired revisions retain their metadata and can omit a receipt if they expired before their first sync. In that case, the Attachment's index entry uses the current revision's metadata and the history identifies its payload. A desktop checks downloaded bytes against their receipt.
- `attachments/`: immutable payloads uploaded before their manifest entries. The original payload uses the Attachment ID, and each replacement uses a new payload ID. The public Attachment link still uses the Attachment ID.

- `Uploads/` (Google Drive only): the files a person attaches while Files keeps new files in Google Drive and Workspace sync is on Google Drive. They are the person's own files, not Workspace files. The folder carries its own mark, `ticketdUploads` set to the Workspace folder's identity, and never the Workspace folder's mark (`ticketdSync`), so no listing of the Workspace folder reaches it: sync does not read what is inside it as records or Attachments, never writes, renames, replaces or removes anything in it, and keeps no state about it. A Drive file in it that happens to carry a record's marks (`ticketdKind` and `ticketdId`) is not read either. Whichever desktop needs it first creates it, once; a desktop finds it again by its mark, never by its name, and the oldest one is used if two exist. Replacing a Workspace, disconnecting and connecting again leave it as it is. S3 has no such folder: Files cannot keep new files there.

In Google Drive, the Workspace folder carries the Workspace name and the `ticketdSync` mark with the role `workspace`. It holds the record folders listed above, `attachments/`, the two JSON files and, once Files uses it, `Uploads/`. Older versions skip folders they do not recognize, including the ticket tag vocabulary folders.

Every desktop writes the two JSON files. A desktop whose write meets a newer file reads it and adds its own entries again, and each sync run puts back an entry of its own that is missing. Editing these files by hand is not supported: an entry that does not validate is ignored.

Both carry `format` (1 when omitted). The device registry uses format 1. The Attachment manifest uses format 2 for file history, format 3 for retention metadata, and format 4 for explicit merges. When the Attachment manifest exceeds the 8 MiB shared-file limit, it switches to a format-5 page index. Clients refuse newer manifests before rewriting them. Entries and fields this version does not know are written back as they were read.

The format-5 index contains ordered `pages`. Each entry gives the base64url SHA-256 of the decoded bytes in `sha256` and the provider `version`. The page key is `content-page-<sha256>` in the device files collection. Each page holds a JSON string representing up to 4 MiB of bytes encoded in base64. Decoding and concatenating the verified pages yields the full manifest, including attachment entries, histories, and merges. A desktop publishes pages first, then writes the index with the expected manifest version. If that write loses a race, it loads the winning index and reapplies its changes. Retries reuse identical pages. Once a manifest uses pages, it keeps that format. Previous pages stay in storage so a desktop reading an earlier index can finish.

Expiry prevents ticketd from retrieving that revision's bytes and reclaims its local payload when current content or a kept version does not share it. The provider's immutable object may still occupy storage. Workspace sync does not delete provider objects on expiry.

The folder is identified by the Workspace's own identity, which every desktop that downloads the Workspace takes over, so an Attachment link in a description (`ticketd://attachment/<Workspace>/<Attachment>`) means the same on each of them. Attachments that only reference a file elsewhere are not synced.
