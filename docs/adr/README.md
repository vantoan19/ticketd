# Architectural Decision Records

ADRs record consequential architectural decisions with genuine trade-offs. Do not rewrite what an accepted ADR decided; add a new ADR that supersedes or narrows it, and update the Status column below.

Add a new ADR using the next unused 4-digit number (`NNNN-short-slug.md`). Keep each ADR focused on context, decision, and consequences rather than narrating implementation details. `./scripts/check fast` enforces unique numbering via `scripts/check-docs.mjs`.

| -------------------------------------------------------------------- | ---------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Number | Decision | Status |
| [0001](0001-ticket-level-edit-conflicts.md) | Detect stale edits at ticket granularity | Superseded by [0003](0003-defer-record-versioning.md) |
| [0002](0002-atomic-writes-and-retries.md) | Atomic writes with replayable request outcomes | Active |
| [0003](0003-defer-record-versioning.md) | Defer record versioning | Partially superseded by [0015](0015-optional-expected-values-guard-editor-saves.md) |
| [0004](0004-shared-core-local-workspace.md) | Shared Rust core with direct local database access | Active |
| [0005](0005-plate-editor-with-canonical-markdown.md) | Plate editing with canonical Markdown | Active |
| [0006](0006-external-ticket-authority.md) | External ticket authority with inbound synchronization | Active |
| [0007](0007-context-storage-and-graph-queries.md) | Relational context storage and bounded graph queries | Active |
| [0008](0008-attachment-backup-container.md) | Single-file attachment backups with recoverable restore | Upload-lock recovery narrowed by [0055](0055-skip-upload-recovery-while-backup-holds-lock.md) |
| [0009](0009-draft-retention.md) | Durable private drafts and separate Undo attachment protection | Active |
| [0010](0010-local-attachment-quarantine.md) | Reversible local quarantine with short writer coordination | Active |
| [0011](0011-markdown-file-sync-through-google-drive.md) | Workspace sync as one Markdown file per record in Google Drive | Extended by [0018](0018-s3-sync-storage-signed-in-through-the-aws-cli.md); tag set-merge superseded for grouped tags by [0034](0034-grouped-ticket-tag-choices-use-sync-fields.md) Definition compatibility extended by [0086](0086-protect-newer-automation-definitions-in-sync.md). |
| [0012](0012-automations-on-a-workspace-event-log.md) | Automations on a Workspace event log, with runs as records around Chats | Active |
| [0013](0013-desktop-reads-from-one-change-token.md) | Desktop reads refresh from one change token, behind one reads module | Active |
| [0014](0014-the-migration-ladder-defines-the-workspace-format.md) | The migration ladder defines the Workspace format | Active |
| [0015](0015-optional-expected-values-guard-editor-saves.md) | Optional expected values guard editor saves | Active |
| [0016](0016-one-warm-workspace-session-per-process-wal-inside-it.md) | One warm Workspace session per process, WAL inside it | Active |
| [0017](0017-local-only-structured-logs.md) | Local-only structured logs | Active |
| [0018](0018-s3-sync-storage-signed-in-through-the-aws-cli.md) | An S3 bucket as Workspace sync storage, signed in through the AWS CLI | Active |
| [0019](0019-in-app-updates-and-the-bundled-cli.md) | In-app updates and the bundled CLI | Active |
| [0020](0020-full-access-in-a-persons-chat.md) | Full access in a person's Chat | Active |
| [0021](0021-route-external-tickets-to-projects-by-project-remote.md) | Route external tickets to projects by Project remote | Narrowed to active Projects by [0026](0026-archive-projects-without-losing-identity.md) |
| [0022](0022-harnesses-plug-into-ticketds-chat-vocabulary.md) | Harnesses plug into ticketd's Chat vocabulary | Chat-off assumptions superseded by [0030](0030-chats-are-available-at-launch.md) |
| [0023](0023-ci-runs-the-jobs-a-change-needs.md) | CI runs the jobs a change needs, split into shards | Extended with visual lane by [0033](0033-run-desktop-design-checks-in-a-visual-lane.md) |
| [0024](0024-ticket-source-extensions-run-out-of-process.md) | Ticket source extensions run out of process | Active |
| [0025](0025-antigravity-uses-acp-for-person-driven-chats.md) | Antigravity uses ACP for person-driven Chats | Chat-off assumptions superseded by [0030](0030-chats-are-available-at-launch.md); executable search superseded by [0035](0035-find-antigravity-through-the-login-shell.md); readiness, usage, and auto-update flag superseded by [0060](0060-antigravity-uses-official-cli-status-and-usage.md) |
| [0026](0026-archive-projects-without-losing-identity.md) | Archive Projects without losing their identity | Active |
| [0027](0027-chat-attachments-belong-to-their-chat.md) | Chat attachments belong to their Chat | Active |
| [0028](0028-github-goes-through-the-github-cli.md) | GitHub sign-in uses the GitHub CLI | Rate-limit rule superseded by [0037](0037-scope-github-rate-limit-pauses.md) |
| [0029](0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md) | Sub-agents are a lane of their own in a Chat | Partially superseded by [0041](0041-allow-direct-input-when-codex-confirms-it.md) and [0042](0042-autonomous-linking-for-chats-and-sub-agents.md); refined by [0044](0044-track-background-tasks-in-a-lane-of-their-own.md); extended by [0067](0067-continue-chat-after-usage-limit.md) |
| [0030](0030-chats-are-available-at-launch.md) | Chats are available at launch | Active |
| [0031](0031-workspace-instructions-are-documents.md) | Workspace instructions are Documents | Active |
| [0032](0032-chats-keep-their-first-workflow-guide.md) | Chats keep their first workflow guide | Active |
| [0033](0033-run-desktop-design-checks-in-a-visual-lane.md) | Run desktop design checks in a visual lane | Active |
| [0034](0034-grouped-ticket-tag-choices-use-sync-fields.md) | Grouped ticket tag choices use Workspace sync field merging | Extended by [0045](0045-sync-scoped-tag-choices-and-managed-attachment-tags.md) |
| [0035](0035-find-antigravity-through-the-login-shell.md) | Find Antigravity through the login shell | Extended by [0061](0061-unify-harness-cli-discovery-and-non-sensitive-cache.md) |
| [0036](0036-keep-pull-request-observations-on-the-reading-device.md) | Keep pull request observations on the reading device | Active |
| [0037](0037-scope-github-rate-limit-pauses.md) | Scope GitHub rate-limit pauses | Active |
| [0038](0038-validate-required-views-in-backups.md) | Validate required views in Workspace backups | Active |
| [0039](0039-keep-a-place-per-destination-and-a-window-history.md) | Keep a place per destination and a window history | Active |
| [0040](0040-isolate-html-previews-on-loopback.md) | Isolate live HTML previews on per-session loopback origins | Active |
| [0041](0041-allow-direct-input-when-codex-confirms-it.md) | Allow direct input when Codex confirms it | Active |
| [0042](0042-autonomous-linking-for-chats-and-sub-agents.md) | Autonomous linking for Chats and sub-agents | Active |
| [0043](0043-plans-keep-their-own-updates-evidence-and-files.md) | Plans keep their own updates, evidence and files | Active |
| [0044](0044-track-background-tasks-in-a-lane-of-their-own.md) | Track background tasks in a lane of their own | Active |
| [0045](0045-sync-scoped-tag-choices-and-managed-attachment-tags.md) | Sync scoped tag choices and managed Attachment tags | Active |
| [0046](0046-retain-accepted-chat-observations.md) | Retain accepted Chat observations in a local journal | Active |
| [0047](0047-scope-instructions-to-projects.md) | Scope instructions to Projects | Active |
| [0048](0048-chat-follow-ups-queue-first.md) | Chat follow-ups are queue-first | Active |
| [0049](0049-immutable-payloads-for-managed-file-history.md) | Managed file IDs refer to immutable revision payloads | Active |
| [0050](0050-sync-file-expiry-without-deleting-provider-objects.md) | Sync file expiry without deleting provider objects | Active |
| [0051](0051-name-workspace-migrations.md) | Name Workspace migrations | Active |
| [0052](0052-fence-live-zip-preview-delivery.md) | Fence live ZIP preview delivery | Active |
| [0053](0053-embedded-browser-engine-and-isolation.md) | Isolate the embedded Browser in multiwebview child views with separate data stores | Active |
| [0054](0054-terminal-process-ownership-and-agent-reads.md) | Terminal process ownership and agent reads | Active. Command authentication revised by [0078](0078-authorize-app-commands-by-live-session.md) |
| [0055](0055-skip-upload-recovery-while-backup-holds-lock.md) | Skip upload recovery while a backup holds the upload lock | Active |
| [0056](0056-optional-agent-participation.md) | Keep saved Agents optional in Chat | Memory rule superseded by [0057](0057-sync-agent-memory.md); one-Harness rule by [0090](0090-a-chat-can-change-who-does-its-work.md) |
| [0057](0057-sync-agent-memory.md) | Sync saved memories with their Agent | Accepted |
| [0058](0058-artifact-version-identity.md) | Preserve complete Artifact versions across offline edits | Accepted |
| [0059](0059-agent-context-in-chat.md) | Supply Agent context with the addressed Turn | Accepted |
| [0060](0060-antigravity-uses-official-cli-status-and-usage.md) | Antigravity uses official CLI status and usage | Active |
| [0061](0061-unify-harness-cli-discovery-and-non-sensitive-cache.md) | Unify Harness CLI discovery and cache only non-sensitive metadata | Active |
| [0062](0062-artifact-attempts.md) | Keep a version that is being written in a local record of its own | Accepted |
| [0063](0063-derive-artifact-removal-from-synced-facts.md) | Derive an Artifact's removal from synced facts | Accepted |
| [0064](0064-artifact-revision-requests.md) | Bind an Artifact revision to the request that authorized it | Accepted |
| [0066](0066-design-destinations-and-version-previews.md) | Name Design destinations in the version and preview exactly that version | Accepted |
| [0067](0067-continue-chat-after-usage-limit.md) | Continue a Chat after a usage limit resets | Active |
| [0068](0068-branch-chat-from-earlier-message.md) | Branch a Chat from an earlier message | Active |
| [0069](0069-project-statuses.md) | Keep a ticket's kind and its Project status as a pair | Extended by [0073](0073-workspace-workflow.md) |
| [0070](0070-keep-ticket-entries-in-sync-files.md) | Keep ticket entries in the sync file before storing them | Active |
| [0073](0073-workspace-workflow.md) | Resolve statuses and fields for the Workspace and each Project | Accepted |
| [0074](0074-keep-today-todos-apart-from-their-sources-and-ticks.md) | Keep Today to-dos apart from their sources and ticks | Active |
| [0075](0075-keep-connector-sign-ins-on-this-computer.md) | Keep connector sign-ins on this computer | Accepted. Transport boundary narrowed by [0077](0077-own-browser-grant-maintenance-in-core.md) |
| [0076](0076-desktop-owns-connector-changes.md) | The desktop owns connector changes | Active |
| [0077](0077-own-browser-grant-maintenance-in-core.md) | Keep browser grant renewal and revocation with the credential keeper | Active |
| [0078](0078-authorize-app-commands-by-live-session.md) | Authorize app commands by live Harness session | Active |
| [0079](0079-give-every-agent-a-scratchpad.md) | Give every Agent in ticketd its own scratchpad | Active |
| [0080](0080-picture-designs-in-an-unseen-window.md) | Take pictures of Design screens in a window nobody sees | Active |
| [0081](0081-run-design-commands-through-a-tool-that-asks-nothing.md) | Run the Design commands through a tool that asks nothing | Active |
| [0082](0082-carry-a-designs-requests-on-ordinary-chat-messages.md) | Carry a Design's requests on ordinary Chat messages | Active |
| [0083](0083-keep-edits-to-a-design-by-hand-as-a-local-draft.md) | Keep edits to a Design by hand as a local draft | Active |
| [0084](0084-let-comments-on-a-design-wait-on-this-computer.md) | Let comments on a Design wait on this computer | Active |
| [0085](0085-keep-a-reviewed-tool-after-harmless-changes.md) | Keep a reviewed tool after harmless changes | Active |
| [0086](0086-protect-newer-automation-definitions-in-sync.md) | Protect newer Automation definitions in Workspace sync | Active |
| [0087](0087-ticket-type-is-a-ticket-property.md) | Store ticket type as a ticket property | Active |
| [0088](0088-a-worktree-record-outlives-its-folder.md) | A worktree record outlives its folder | Accepted |
| [0089](0089-resolve-ticket-status-through-its-workflow.md) | Resolve a ticket's status through its Workflow | Accepted |
| [0090](0090-a-chat-can-change-who-does-its-work.md) | A Chat can change who does its work | Accepted |
| [0091](0091-one-hold-for-every-way-into-a-harness.md) | One hold for every way into a Harness | Active |
| [0092](0092-proof-that-a-chats-program-ended.md) | Proof that a Chat's program ended | Active |
| [0093](0093-sending-a-handoff-is-the-approval.md) | Sending a handoff is the approval | Active |
| [0094](0094-project-workflow-overrides.md) | Resolve Project Workflow choices without duplicating shared definitions | Accepted |
| [0095](0095-a-visit-is-one-stay-at-a-step.md) | Identify each workflow visit by its arrival | Accepted |
| [0096](0096-clean-up-finished-work-on-this-computer.md) | Clean up finished work on this computer | Accepted |
| [0097](0097-a-step-ends-with-a-named-result.md) | End Workflow step work with one named result | Accepted |
| [0098](0098-template-applies-ordinary-setup-changes.md) | Apply templates through the ordinary setup operations | Accepted |
| [0099](0099-run-workflow-steps-in-the-automation-engine.md) | Run Workflow steps in the Automation engine | Accepted |
| [0100](0100-give-each-ticket-its-own-folder.md) | Give each ticket its own folder | Accepted |
| [0101](0101-keep-one-chat-for-a-ticket-and-a-step.md) | Keep one Chat for a ticket and a step | Accepted |
| [0104](0104-give-an-answer-to-the-chat-that-asked-once.md) | Give an answer to the Chat that asked, once | Accepted |
| [0105](0105-a-plans-review-is-a-list-of-facts.md) | Keep a Plan's review as facts that never change | Accepted |
| [0106](0106-a-report-belongs-to-the-tickets-it-saw.md) | A Plan report counts for the tickets it saw | Accepted |
| [0107](0107-templates-in-the-app-read-the-same-file.md) | The app reads a template as the command does | Accepted |
| [0108](0108-your-templates-stay-on-their-computer.md) | Keep saved templates on their computer and leave private texts out | Accepted |
| [0109](0109-plan-linked-work-before-updating-the-worktree.md) | Plan linked work before updating the worktree | Accepted |
| [0110](0110-review-storage-removal-in-the-core.md) | Review Storage removal in the core | Accepted |
| [0111](0111-old-files-are-read-with-the-types-of-today.md) | Read old ticket files with the current ticket types | Accepted |
| [0112](0112-read-board-columns-from-the-selected-workflows.md) | Read Board columns from the selected Workflows | Accepted |
| [0113](0113-start-an-agent-once-for-a-visit-where-the-move-was-made.md) | Start an Agent once for a visit, where the move was made | Accepted |
| [0114](0114-keep-the-permission-of-a-step-on-each-computer.md) | Keep the permission of a step on each computer | Accepted |
| [0115](0115-a-templates-agents-arrive-reading.md) | Give a template's Agents access with one answer per Workflow | Accepted |
