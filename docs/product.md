# ticketd product invariants

This document defines ticketd's purpose, non-goals, principles, and cross-cutting domain invariants for contributors. [GLOSSARY.md](../GLOSSARY.md) defines canonical terms, [docs/internals/00-architecture.md](internals/00-architecture.md) covers runtime boundaries, and [`docs/adr/README.md`](adr/README.md) records the architectural decisions behind them. End-user workflows live in [`apps/docs/content/docs/`](../apps/docs/content/docs/).

## Purpose

ticketd is a local ticket workspace: a desktop application for people and a fast CLI for coding agents sharing one local SQLite Workspace. It is the system of record for locally owned tickets and a working surface for tickets owned by external trackers. People organize work, write context, and visualize Plans in the desktop app; agents record progress and retrieve bounded context through the CLI, whether run externally or inside a native Chat.

## Non-goals

- **Not an IDE, coding harness, or hosted SaaS:** ticketd does not replace coding harnesses, proxy LLM API calls, or store provider OAuth/API credentials.
- **No autonomous workflow takeover:** ticketd does not automatically prioritize, summarize, decompose, or close tickets, and never forces a mandatory issue-type or review workflow.
- **No background daemon or multi-user server:** Desktop and CLI share one local file directly with no always-on server process; multi-user hosting is out of scope.

## Principles

- **The user stays in control.** Tickets express intended outcomes; recording work requires only a title. People and agents control statuses explicitly, and review is optional.
- **CLI-first agent ergonomics.** The CLI is the agent interface (no MCP server required) and bundles version-matched guidance (`ticketd skills get`) plus a portable discovery skill (`ticketd skills install`).
- **One shared core.** Desktop and CLI call `ticketd-core` for all business rules, validation, and transactions.
- **Local-first and user-owned storage.** Backups, sync storage (Google Drive or S3), and external trackers stay under the user's own accounts and tools (`gh`, `aws`, harness CLIs).

## Domain invariants

### Workspace, projects, tickets, and trash

- **Single local Workspace:** Lives in the OS application-data directory outside repository checkouts. Holds Projects, Plans, tickets, Documents, Activities, Attachments, Chats, Automations, and a shared tag vocabulary.
- **Projects represent repositories:** A Project has a stable identity across checkout moves/renames, optional unique case-insensitive Project remote (`host/owner/name`), and active/archived state. Archiving hides a Project from active navigation while keeping all identity, settings, and ticket links intact. Project context is local to each UI or CLI interaction; unlinked ("No project") is valid.
- **Tickets:** One work-item type (`ticket`). A Ticket reference (`T-<2-letter device code><counter>`, e.g. `T-KQ43`) is assigned on creation and never changes. Valid statuses are `Todo`, `In progress`, `In review`, `Done`, `Canceled`, and `Duplicate`. Checklist items inside Markdown bodies never block `Done`.
- **Hierarchy and dependencies:** At most one level of subtickets (subtickets cannot have subtickets). Hierarchy and blocking dependencies are independent. `Ready` and `Blocked` apply only to non-trashed `Todo` tickets; `In review`, `Canceled`, and `Duplicate` prerequisites remain unresolved blockers until cleared or completed.
- **Trash is recoverable:** Tickets and Documents are trashed rather than permanently deleted. Trashed tickets cannot be edited until restored (except visible tickets detaching links, following, or reminders), keep their relationships intact, and do not change whether prerequisites are satisfied.
- **Scoped tag groups:** Tags share one Workspace vocabulary (name, color, icon, description). A tag group enforces zero-or-one selection only within its scoped collections (Tickets, Documents, Attachments); outside that scope each tag stays independently assignable.

### Context management

- **Documents:** Stable-identity Markdown records with optional title and optional author-written one-line summary (never auto-generated). Linkable from multiple tickets, Plans, and Documents without duplication. `Current work` classifies ordinary Documents by active Plan or open non-trashed ticket links, keeps Workflow guides, Workspace topics and active Project topic Instructions in an **Instructions** group, and loads finished (including archived Projects' topics) and unlinked groups on demand.
- **Workspace and Project instructions:** Workflow guides and per-topic Instructions (`tickets`, `updates`, `documents`, `files`, `evidence`, `plans`) are Documents. The Workspace keeps a shared guide library and a default; each Project can use the default, choose a guide, or choose **No guide**. A Project can also add topic instructions that **Add to Workspace** (default) or **Replace Workspace** for that topic, and keeps them while archived (read-only until reactivated). Precedence is the person's task, then the Project topic, the Workspace topic when included, then the workflow guide. Plain-text CLI reads and Chats resolve the Project from the execution folder, managed worktree, or a single linked Project ([ADR 0047](adr/0047-scope-instructions-to-projects.md)); New Chat previews the effective guide and its source, and Chats freeze their initial guide ([ADR 0032](adr/0032-chats-keep-their-first-workflow-guide.md)). Manage them in Settings › AI › Instructions › **By Project** or from a Project row.
- **Activities and ticket history:** Authored Activities (shown as "updates" in the UI) carry a required brief, optional details Document, and optional descriptive Editing agent attribution; they are editable and deletable. Deleting an Activity makes its details Document visible in ordinary Documents browsing rather than deleting it. Automatic history is append-only and separate from authored Activities.
- **Plans and zero mixing:** A ticket belongs to at most one Plan (optional). Plan progress is explicit status counts of non-trashed members (parents and subtickets equally), never percentages. Plans own their own updates, Implementation evidence, direct files, and five automatic Plan events (`plan_events`); Plan records never merge with, count alongside, or fall back to member ticket records ([ADR 0043](adr/0043-plans-keep-their-own-updates-evidence-and-files.md)).
- **Attachments and drafts:** Local Attachments are immutable workspace-managed snapshots protected from quarantine by live references, Trash, recoverable drafts, and Undo states. Quarantine is reversible; purge is explicit and leaves identity/references intact with unavailable status. External Drive references and uploaded copies never delete remote files on detachment or cancellation.
- **Bounded context graph:** Explicit relationship tables power item-centered and workspace graphs with explicit node/edge bounds and explicit omission markers; tags never synthesize edges.

### Ticket sources

- **Authority vs. provenance ([ADR 0006](adr/0006-external-ticket-authority.md)):** Externally owned tickets synchronize authoritative tracker fields inbound while keeping local status progress, Activities, Plan membership, dependencies, and tags in ticketd. Publishing a locally owned ticket is a one-time outward transfer that preserves its ticketd identity. Explicitly taking ownership stops sync while preserving external provenance; discovery never recreates or re-claims taken-over tickets.
- **Active-Project routing:** External tickets route to an active Project matching their Project remote; archived Projects never auto-receive new tickets.
- **Built-in GitHub + out-of-process extensions:** Built-in GitHub integration authenticates via the user's `gh` CLI (with per-Project host login overrides and scoped rate-limit pauses). Linear and third-party sources run as out-of-process Contract 2 stdio extensions ([ADR 0024](adr/0024-ticket-source-extensions-run-out-of-process.md)).

### Workspace sync

- **User-owned file sync:** Keeps one person's desktops aligned via one chosen storage at a time — either a Google Drive folder or a versioned S3 bucket accessed through the user's AWS CLI profile (ticketd stores no AWS secrets). Sync never publishes to external trackers.
- **Readable Markdown & three-way merge:** Each ticket, Document, Plan, and Project syncs as one unencrypted Markdown file. Disjoint field changes and ordinary tag sets merge automatically against the device's last-synced copy; same-field conflicts (including conflicting choices in a scoped tag group) keep the local value and mark the record **Needs review**.
- **Version history:** Local edits and incoming sync replacements save prior ticket/Document states locally for 30 days; restoring a version is an ordinary edit.

### Backup, restore, and export

- **Restore points vs. standalone backups:** The desktop saves one local restore point on first open each day and on each "Back up now" (retaining the last 7 plus labeled pre-restore/pre-upgrade safety copies), sharing Attachment bytes on that device. `ticketd backup PATH` creates a single portable file that restores anywhere. Restoring validates integrity and required views ([ADR 0038](adr/0038-validate-required-views-in-backups.md)) and assigns a fresh device code.
- **Exports:** Full-workspace JSON export and per-ticket Markdown export are deterministic, local-only snapshots (see [export formats](contracts/export.md)).

### Saved Agents and discussions

The [accepted design for optional participation](adr/0056-optional-agent-participation.md) establishes these requirements for native Agents.

- **Ordinary Chat** starts, queues, steers where supported and resumes with no saved Agent. Inviting an Agent preserves the original conversation.
- **Discussions** can begin with a comment alone. Only an explicit local send to an Agent starts work there. The source and its expanded Chat share one conversation. Each invited Agent uses its own session and permissions. A direct answer appears at the source. Private advice stays in Chat.
- **Context** includes the original question, the addressed Agent's current defaults, relevant saved memories and the material the person chooses to share. The person can inspect and adjust what goes with the question. Agent defaults yield to the request and applicable ticketd guidance. Saved facts and excerpts grant no authority. All personal Agents can look up readable Workspace records on demand.
- **Session continuity** follows [what the participant has already received](adr/0059-agent-context-in-chat.md). When a previously supplied memory is corrected, forgotten, excluded or loses scope, the next send uses a fresh session for that participant in the same visible Chat. Keep the earlier transcript readable and carry forward only reviewed, eligible context.
- **Memory** belongs to one Agent, within a Project or across Projects. Save explicit requests immediately and ask before saving suggestions. With [Workspace sync](adr/0057-sync-agent-memory.md) enabled, saved memories, corrections, scope changes and forget actions follow that Agent across the person's desktops. Only the owning Agent can recall a memory within its scope. The person can inspect, correct and forget it. Forgetting stops future recall on each desktop once applied there. Earlier transcripts stay intact.
- **Continuity** keeps the same identity and Home entry across compatible Harness changes. A change affecting Automations is reviewable before it applies to future runs. Unattended permissions remain independent.

### Native Chats

- **Launch-ready harness supervision ([ADR 0030](adr/0030-chats-are-available-at-launch.md)):** Chats supervise the person's installed harnesses (Claude Code, Codex, Antigravity) under the harness's own authentication, billing, and native session. A Chat is standalone and optionally links to Projects, tickets, Documents, and Plans.
- **Codex accounts:** Choose a named account or System login beside Folder in New Chat. The default in Settings applies to future Chats. A saved Chat keeps its original account and draft when sign-in expires. To use a different account, start a separate Chat. Removing the default restores System login for future Chats. Older Chats and Automations use System login. Codex manages credentials in separate local homes. Named accounts require Codex 0.169.0 or later. If a restored Chat has a saved verifier but its local account is missing, choose **Restore account** and sign in to the original account and workspace. This restores the account binding. Resuming still requires the original Codex session to be available.
- **Conversation:** Follow-ups are queue-first. While a Turn runs, `Enter` queues the message to run after it; answering an open question still sends immediately. Where the harness can steer (and the message has no images it cannot take), the person can explicitly steer the running Turn with `Cmd/Ctrl+Enter`, the caret menu's **Steer now**, or a queued message's Steer button; `Cmd/Ctrl+Enter` with an empty message box steers the top steerable queued message. Claude Code's steer interrupts the running tool; Codex and Antigravity read it after the current step. Slash commands and messages that introduce new links always wait for a new Turn. A harness that cannot steer stays Queue-only.
- **Turns, sub-agents, and background tasks:** Every harness plugs into one shared vocabulary (Turn, Step, Progress note, Stretch, Main agent, Sub-agent, Background task, Monitoring). Sub-agents and background tasks run in their own lanes without distorting Turn boundaries; finite background tasks hold Monitoring until settled without blocking new messages.
- **Permissions, Automations, and local state:** Person-driven Chats support configurable access including Full access ([ADR 0020](adr/0020-full-access-in-a-persons-chat.md)). Automation runs are device-local and start from local person or ticket-source Workspace events (never incoming sync), a schedule, or a run-now request; an Automation may run non-agent steps only (such as `Notify me`), while agent steps use dedicated Automation agents with explicit tool, turn, and time bounds. Chat transcripts, attachments, worktree claims, and Automation runs stay local to the device.
- **Local Git inspection & user-confirmed handoffs:** When a Chat runs in a Git repository, read-only branch telemetry (`chat_git_status`), user-confirmed local commits (`chat_git_commit`), and hosted pull-request compare links (`chat_git_open_pr`) invoke structured Git arguments inside the Chat's validated execution folder without shell strings, never auto-push to remotes, and derive `Open PR ↗` `https://` URLs strictly from `origin`. Batched diff review annotations (`Send review`) and sandboxed interactive visual cards (`Send to Chat`) populate Composer text rather than submitting turns autonomously.
