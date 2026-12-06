# ticketd product description

This document describes what ticketd does today, for contributors.
[GLOSSARY.md](../GLOSSARY.md) defines the terms used here, [architecture](architecture.md)
describes how the behavior is built (a Tauri desktop and a Rust CLI over one shared
core and local SQLite, with no daemon), and the ADRs in `docs/adr` record the
decisions behind it. The [contribution guide](../CONTRIBUTING.md#choose-a-starting-point) explains how to report bugs and propose changes.

## Purpose

ticketd is a local ticket workspace: a desktop application for people and a fast
command line for agents, sharing the same work and context. It is the system of
record for locally owned tickets and a working surface for tickets that an external
tracker owns. People capture and organize work, write context, and visualize Plans
in the desktop application; agents create tickets, report progress, and retrieve
bounded context through the CLI. Coding agents keep their own reasoning, skills, and
tool loops, whether the person runs them in an external harness or in a native Chat.

ticketd does not replace coding harnesses, IDEs, or execution environments, and it
does not schedule agents or summarize, prioritize, or decompose tickets by itself.

## Principles

- **The user stays in control.** Tickets express intent, scope, and expected
  outcomes. People and agents manage statuses themselves, including completion, and
  review is optional. Recording work needs only a title.
- **Fit existing workflows.** The CLI is the agent interface; MCP is not required.
  The CLI bundles version-matched guidance (`ticketd skills get`) and can install a
  portable discovery skill (`ticketd skills install`). Guidance teaches commands,
  data semantics, and recovery, not how to write tickets or run development.
- **Shared core.** The desktop and the CLI call the same core for business rules,
  context queries, and consistent writes. ticketd never owns provider credentials or
  replaces a harness's sign-in.

## Updates

The desktop checks GitHub for newer stable releases and verifies downloads before
offering to install them on a restart you confirm. On macOS and Windows, a verified
update also installs when you quit ticketd, unless it changes the workspace format. In **Settings › About**, you
can turn off scheduled checks or check on demand. The CLI bundled with the
desktop updates with it. Standalone CLI copies are updated by hand.
See [in-app updates](install.md#in-app-updates).

## Product model

### Workspace, projects, and Plans

- One local Workspace contains projects, Plans, tickets, Documents, Activities,
  Chats, and their shared tag vocabulary. It lives in the operating system's
  application-data directory, outside repository checkouts. `ticketd workspace`
  prints its path and format versions.
- A **Project** represents one repository, not a grouping of work. Its explicit
  identity survives repository moves and renames, and several local checkouts may
  refer to it. Registered checkout paths locate projects and can suggest a Project
  remote from Git configuration. Git is optional. A ticket optionally links to
  one project ("No project" is valid).
- **Archived Projects** leave active navigation and stay visible under Projects
  → Archived. Archive works with open tickets and keeps the Project's identity,
  settings, and links, including links on tickets in Trash. Open tickets from the
  Archived view to continue work on existing tickets. Reactivate a Project to
  change its settings. Both desktop actions offer Undo.
- **Project context** is local to each UI or CLI interaction. An explicit selection
  takes precedence; the CLI otherwise infers the project from a registered checkout
  that contains the current directory. With neither, new tickets stay unlinked.
- A **Plan** is a named grouping of tickets pursuing a shared objective, potentially
  spanning projects. A ticket optionally belongs to one Plan. A Plan needs only a
  name and may have a short purpose, one spec Document, and supporting Documents.
- A Plan is Active or explicitly Archived. Archiving hides it from active Plan views;
  its tickets remain searchable and editable with statuses and relationships
  unchanged. Reactivation is supported. Archiving is never automatic, and linking,
  hierarchy, and dependencies never add a ticket to a Plan.
- Plan progress is a count by status of all non-trashed member tickets, parents and
  subtickets equally. It is not a completion percentage. Canceled and Duplicate stay
  visible as their own counts.

### Tickets

- There is one work-item type: **ticket**. Tags such as bug, research, or feature
  provide categories; there is no mandatory issue-type system. Tags come from a
  shared Workspace vocabulary and are independent of other relationships.
- Settings › Workspace › Tags manages shared tags for Tickets, Documents, and Files.
  It shows each tag's usage by collection. A group such as Type applies to the
  selected collections. Items in those collections can have one value from the
  group. Choosing a different value replaces the current one, and choosing the
  empty value clears that group. Each tag remains independently assignable
  outside the group's scope. Existing groups start with Tickets selected.
- Expanding scope or moving tags into a group previews overlapping assignments.
  Choose the value each affected item keeps before applying. A stale review
  refreshes before saving. Removing scope keeps all assignments. The status line
  offers Undo for reviewed changes and identifies the item if a later assignment
  makes restoration unsafe.
- A workspace tag can use a built-in glyph or an uploaded image. The desktop
  keeps a static thumbnail with the tag, shows the icon on compact ticket
  surfaces, and keeps the tag's name in settings, pickers and filters.
- The ticket list and status board share their filters. Select any combination
  of values or the empty choice within a group. Tickets must match every
  selected group and carry every selected individual tag.
- Only the title is mandatory; project and Plan links are optional. A ticket
  describes an intended outcome, even when it has subtickets.
- A **Ticket reference** is short and unique across the Workspace: `T-`, the
  creating installation's two-letter device code, and that device's counter, for
  example `T-KQ43`. A reference never changes, including when project or Plan links
  change. A plain number such as `T-42` is not a reference. The one exception to
  uniqueness is a Workspace file copied by hand, until sync detects the copy
  ([ADR 0011](adr/0011-markdown-file-sync-through-google-drive.md#identity)).
- Descriptions are Markdown with checklists. Checklist items have no independent
  status or dependencies, and unchecked items do not prevent Done. Acceptance
  criteria are written in the body; there is no separate field.
- **Activities** are timestamped, editable, deletable updates with a required
  human-readable brief and an optional supporting Document. The editing agent is
  recorded when supplied; ticketd stores no human names. Attribution is descriptive,
  not verified identity or authorization.
- **Ticket history** is automatic and separate from authored Activities. It records
  status, relationship, project and Plan membership, and trash and restore changes.

### Hierarchy

- A ticket may have one level of subtickets; a subticket cannot have its own.
- Hierarchy and dependencies are separate relationships. Neither creates the other.
- Parents and subtickets are ordinary rows in the same flat list; users need not
  expand a parent to find its subtickets. A subticket shows its parent link, and
  lists can filter to a parent and its subtickets (`--family` in the CLI).
- Parent and subtickets may link to different projects and Plans, and nothing
  cascades: a parent may be Done with open children, and completing children does not
  complete the parent.

### Dependencies

- `A blocks B` is the same as `B is blocked by A`. Dependencies are added and
  removed from the UI and the CLI and may connect tickets across projects.
- Self-dependencies, cycles, and duplicate edges are rejected, consistently under
  concurrent writes.
- Readiness guides selection; unresolved dependencies never prevent starting or
  completing work. Dependencies remain after completion, so readiness is recalculated
  if a prerequisite reopens.

### Status and derived availability

| Stored status | Meaning                                            |
| ------------- | -------------------------------------------------- |
| Todo          | Work has not started                               |
| In progress   | Work is underway                                   |
| In review     | Implementation is finished; review is pending      |
| Done          | Work is complete and no further review is required |
| Canceled      | Work will not continue                             |
| Duplicate     | The same outcome is represented by another ticket  |

People and agents move locally owned tickets between these statuses directly.
Review may be skipped. Transitions are recorded in history and never change related
tickets. Marking a ticket Duplicate follows [Duplicates](#duplicates).

**Ready** and **Blocked** are derived, never stored:

- Ready is a Todo ticket outside the trash with no unresolved blocking dependency.
- Blocked is a Todo ticket outside the trash with an unresolved blocking dependency.
- In progress, In review, Done, Canceled, and Duplicate tickets have neither
  indicator, and neither does a trashed ticket, whatever its status. Their
  dependency lists still show unresolved prerequisites.
- Only a Done prerequisite satisfies a dependency. In review, Canceled, and
  Duplicate prerequisites stay unresolved: remove an obsolete dependency or replace
  it with the right one; cancellation does not resolve it.
- Reopening a prerequisite recalculates availability for Todo dependents; started
  dependents keep their status. Trashing a Done prerequisite leaves it satisfied;
  trashing an unfinished one leaves it unresolved.

### Reviewing from a ticket

The Ready for review card shows the latest report, acceptance and blocker counts, and implementation evidence. An update can put unchecked Markdown checklist items under an `## Open checks` heading to show those checks beside Evidence. Choose **Move to Done** to finish a locally owned ticket, or **Send back** to write what needs to change. Send back saves the reason as your update and moves the ticket to In progress together. On a GitHub-owned ticket, the card offers **Open on GitHub** for closure, and the Send back update stays in ticketd.

When the status change that opened the review is credited to an active, person-driven Chat, the desktop queues a ticketd prompt that points to the saved update. An idle Chat can resume its existing session. A busy Chat takes the prompt in queue order, and a paused queue waits for the person to resume it. The card shows the handoff or recovery action separately from the saved review decision. A Chat in Archive or Trash, a Chat still owned by an Automation, or a Chat without resumable history cannot pick up the feedback automatically.

The card confirms your decision and offers **Next to review** in the current list's order. The ticket stays open until you choose to move on. The pane offers **Undo** for Move to Done and Send back. Undo applies to the status change from that decision. Undoing Send back restores In review and removes the update from that decision. It also withdraws the queued handoff when it can still be canceled. If the Chat already received or may have received the prompt, the reviewer can open the Chat from the Undo confirmation.

### Trash

- Tickets can be trashed and restored; permanent deletion is not supported. Identity
  and relationships are preserved. Trashing a parent leaves its children visible, with
  a link naming the trashed parent.
- A trashed ticket must be restored before its content, status, or relationships
  change, except that a visible ticket may remove its relationship to a trashed one.
  An unresolved trashed prerequisite is shown explicitly on its dependents.
- Hierarchy and dependency validity still apply across trashed tickets, so restoring
  cannot introduce an invalid relationship.

## Primary workflows

**An agent creates a plan; the person reviews it.** The person brainstorms in a
native Chat or an external harness. The agent creates tickets, tags, hierarchy, and
dependencies through the CLI, typically in one atomic batch. The person reviews the
flat list and dependency graph and edits content or relationships in the UI. The
agent reads current information before continuing.

**An agent finds work and retrieves context.** The agent queries Ready tickets for a
project, retrieves a ticket with the context it needs in one call, does the work in
its harness, and reports status, findings, and outcomes through the CLI. The UI
reflects those changes without a restart.

**A person manages work directly.** The person creates a ticket with a title, adds
content, tags, and relationships when needed, records Activities, updates status, and
opens the graph to understand dependency chains.

## Desktop views

- **List.** A flat stream with search and filters: project (including No project),
  Plan, status, tags, Ready or Blocked, parent, and ticket source. Search covers
  titles, bodies, and authored Activity briefs.
- **Board.** An alternative layout of the same collections, with six fixed status
  columns (empty ones included). Each column reads its own bounded batch, shows its
  total, and offers Load more. Dragging a card, or the Change status action, uses the
  same validation as elsewhere and implies no order within a column. There is no
  manual rank, swimlane, or custom column. List is the default, and the choice is
  remembered locally; a Plan also keeps its own List or Board choice for the
  session. Board and List show live work reported by the local Chat
  host. Hover or focus reveals the task. The List also opens the worker's Chat
  or sub-agent view from its state lane.
- **Ticket detail.** Description, Activities and history, links, hierarchy,
  dependencies, tags, Documents, attachments, evidence, reminder, and Chats.
- **Places.** All tickets, Ready, In progress, each Project and Trash keep their
  place while you visit another view: their filters, their open ticket (beside the
  list or at full width), the list's or Board's scroll and how far that ticket is read. Coming back, including from the
  Inbox, shows the view as you left it. A Project's place is its own, apart from All
  tickets and from other Projects. Choosing the view you are already in starts it
  afresh. Places last for the session on this computer only: a new launch starts
  clean, and nothing is synced. A ticket that was deleted, trashed or restored
  meanwhile drops out of its place quietly.
- **Plans, Chats and Inbox keep their place.** A Plan comes back on the view you left
  (Overview, List, Board or Flow) with its selection, open ticket and scroll. Each Plan
  keeps its own List or Board choice, so choosing Board in one Plan and List in
  another does not change either; a Plan not yet chosen for opens on the choice
  remembered on this computer. Chats keeps
  the open Chat with its unsent draft and scroll, and the ticket open beside it.
  The Inbox keeps its selected entry, if it is still listed. Like every place,
  these last for the session on this computer only.
- **Files and Documents keep their place.** Files keeps Current work or Recent,
  its search, and the open file preview with the list's scroll. Documents keeps
  the open Document and its scroll. Coming back from another view shows them as
  you left them; choosing Documents while you are in it returns to its list. Like
  the ticket views, these last for the session on this computer only. A file or
  Document that was deleted meanwhile drops out of its place quietly.
- **Back and Forward.** The window keeps one history for the session, on this computer
  only. Alt+← and Alt+→ (⌘[ and ⌘] on macOS) and the mouse's Back and Forward buttons
  retrace it. A sidebar move, a link, a chip, a palette jump, Settings and a record
  opened beside where it came from (a ticket beside a Chat) each add a step. Walking
  a list with J and K, or clicking rows in the same list, replaces the current step
  instead, so Back never replays every row. A new step after Back drops Forward.
  Back first closes a record open beside its origin, or a sub-agent's view, then
  returns to the previous place with its filters, open item and scroll as far as
  the place remembers them. The keys leave a text field or editor that has focus
  alone.
- **Settings returns to where you were.** Opening Settings adds a step, and the way
  back at the top left names the place you came from: the open ticket, file or
  Document if one was open ("Back to T-KQ1", "Back to login-form.html"), otherwise
  the sidebar name of the place ("Back to Trash", "Back to Ready", the Project's or
  Plan's own name, or "Back to Files"). Clicking it does what Back does and brings
  that place back as you left it.
- **Palette jumps open a ticket where it lives.** Choosing a ticket in the
  command palette opens it in All tickets, on its row, selected and scrolled into
  view, or in Trash if the ticket is trashed, so the list beside it is truthful.
  Only the filters and search of All tickets that would hide the ticket are
  cleared, and only for that visit: the others stay on, and every remembered filter
  is back when the ticket closes or you leave. If the ticket is on a page of the list
  not yet loaded, the list loads pages until its row appears. The jump is a history step. The top left of the list's header then names the
  place the jump replaced, such as "← Trash", with no path after it, and its
  accessible name is "Back to Trash". Clicking it does what Back does and returns
  to that place as you left it. The next step clears it. A link to a ticket that was
  deleted meanwhile shows its error beside the same way back.
- **Plan view.** Opening a Plan starts on its Overview: the Plan's record on the
  left (title, purpose, latest update, evidence, files and Documents, activity) and
  its tickets on the right (progress, grouped tickets, Since you last looked,
  ticket files), side by side; a narrow window switches between Plan and Tickets.
  Opening a ticket leaves the split for the ticket beside its Plan. Progress updates in one continuous track with
  proportional status bands. The track opens member tickets beside the Overview
  and shows status counts above 60 counted tickets. Start chat opens an editable
  draft with the Plan preselected as a linked record. Work appears under Needs you,
  In progress, Ready, Blocked, Held by source and Done. Tickets held by their source
  still count toward progress. Needs you lists tickets with pending Chat requests
  before reviews, and each request opens on its originating Chat or sub-agent.
  Rows show current local AI work when available. Reviews and active tickets
  otherwise show the first sentence of their latest update. A paperclip opens attached
  files. Ready favors tickets that unblock more Plan work and offers Start in
  Chat while Chats are on. Blocked
  names what each ticket waits on and folds above three tickets. Done starts
  folded and keeps Canceled and Duplicate under Not counted. Switch to List,
  Board or the dependency Flow for other ticket views. Dependencies from outside
  the Plan appear as boundary nodes. A Plan can be archived and reactivated.
  List folds Done by default and remembers the choice per Plan on this computer.
  Shared parent or project labels are hidden when every displayed row has the same one.
- **A ticket opens beside its Plan.** With a ticket open beside a Plan's Overview,
  List or Flow, the Plan's header becomes that pane's own first row, level with the
  ticket's header: the Plan's name and count, its view as a menu ("Overview ⌄",
  "List ⌄" or "Flow ⌄"), Start chat and Add tickets as icons, and Plan actions. The
  List's pane starts at 400 px. Opening a card in the Flow opens its ticket beside the
  Flow, which stays on Flow with the card selected, and its lanes share the narrower
  pane; Escape or × returns to the full Flow. The Board keeps its peek over the board.
  Where the panes stack, the ticket replaces the pane and names the way back, as
  "← Flow".
- **Plans.** Cards show progress, current status words, and the latest
  member change. Plans with reviews come first, then newest changes, with the
  order held while the page is open. An orange dot marks reviews or a Plan
  ready to wrap up. Otherwise a blue dot marks Plans that moved since the last
  look on this computer. The sidebar also marks Plans with reviews. Archived cards
  show how much work is left and offer Reactivate with Undo.
- **Editor.** Descriptions, Activities, and Documents edit in place with Markdown
  shortcuts, slash commands, checklists, fenced code, simple GFM tables, and offline
  Mermaid diagrams. Markdown stays canonical, source editing is always available, and
  viewing content never rewrites it. Descriptions autosave with visible state,
  Activities submit explicitly, and drafts survive navigation, failed saves, and
  external refresh. If saved content changes beneath a draft, the person chooses to
  reload or save over it; nothing merges automatically.

- **Tray icon and Quick Capture.** While ticketd is running, it places a monochrome
  `ticketd` icon in the menu bar / system tray (always on by default; toggleable in
  **Settings › Preferences › Quick capture**). Closing the main window hides it to the
  tray by default so Quick Capture stays available without keeping a window open;
  active Chats and switched-on Automations still stay alive in the tray even when that
  preference is off. Left-clicking the tray icon on macOS and Windows (or pressing the
  configured global shortcut, `Alt+Shift+T` / `⌥⇧T` by default) toggles the floating
  **Quick Capture** bar over the active application; on Linux, clicking the tray icon
  opens the tray menu, so Quick Capture is opened from the tray menu or global
  shortcut. Right-clicking opens the native tray menu (`Quick Capture`, `New Ticket…`,
  `New Document…`, `Capture Screenshot…` on macOS, live Chat status when active, `Open
ticketd`, `Settings…`, and `Quit ticketd`). Quick Capture creates a **Ticket**
  (Title, Markdown note, Project defaulting to the main window's active project
  context, Plan, and Tags) or **Document** (optional Title, Markdown note, Plan, and
  Tags). Users can stage multiple images via macOS interactive region or window
  screenshot capture, clipboard paste, or file drop/pick; discarding a draft before
  submitting leaves no orphan attachments (submission validates inputs before
  importing local attachments, though a storage error mid-submission may retain an
  already-imported local snapshot for safe retry). Captures never block on Google
  Drive connectivity: images save immediately as local Workspace Attachments so
  Ticket/Document creation succeeds offline, and when attachment uploads target Google
  Drive, a durable background queue uploads them and promotes the saved references
  when Drive is reachable again.

- **Settings.** One window of pages in five groups, each page opening with its title
  and one line saying what it is for: **Preferences** (Appearance, Attention, Quick
  capture),
  **Workspace** (Workspace sync, Files, Backups & export), **AI** (Command line, Agent
  skills, Agents, and Automations), **Connections** (Ticket sources)
  and **Help** (Keyboard shortcuts, Diagnostics, About). A search field above the groups
  finds a setting by name. Things you can have several of, such as a connection, are rows
  on their page that open in place with a way back; the sidebar never lists them.
  **Set up ticketd** sits above the groups until it is finished or hidden, with a progress
  ring, and Settings opens on it meanwhile. Its five steps tick from real state on this
  computer, never by hand: agents can use ticketd (the `ticketd` command is on PATH and
  every agent found has the skill, installed together with one administrator prompt),
  an agent has written its first update, and, optionally, a ticket source is connected,
  Workspace sync is on and notifications are allowed. Hiding the checklist, or finishing
  it, removes the row; searching "set up" still finds the page. Nothing is sent anywhere
  to know a step is done.
  Backups & export is one page for where the Workspace file is, the restore points to go
  back to, and the copies to take elsewhere.

The interface follows [DESIGN.md](../DESIGN.md).

## CLI and context contract

The CLI calls the shared core directly. It needs no daemon and works with the
desktop closed. [CLI workflows](cli.md) holds worked examples; `ticketd --help` and
command-specific `--help` list every command and option, and `ticketd skills get`
prints the guide that matches the executable.

- Most data commands print JSON on stdout. Diagnostics go to stderr. Runtime
  failures exit with status 1 and argument validation errors exit with status 2.
- `ticketd instructions` and `ticketd instructions <topic>` print plain text,
  like `ticketd skills get` and `ticketd document link`. Agents working in their
  own terminal read the workflow guide before starting and read topic
  instructions before that kind of work.
- Agent mode never prompts. Multiline content comes from `--file`, `--body-file`,
  `--details-file`, or standard input (`-`) so it avoids shell quoting.
- Agents use the CLI and core. They do not write SQL or treat Markdown exports as the
  system of record.

For a worked example using the returned project ID and ticket reference, see
[Create a ticket and verify an update](cli.md#create-a-ticket-and-verify-an-update).

### Capabilities

Beyond the examples above, command groups cover tags (`add-tag`), parents
(`set-parent`), dependencies (`add-dependency`), trash (`trash`, `restore`), `history`,
projects, Plans, Documents, Activities, evidence, and hosted Chats (`chat rename`,
`chat link`, `chat unlink`, `chat links`). `list` and `search` combine
filters (project, `--unlinked`, Plan, status, tag, `--availability ready|blocked`,
`--family`, `--source`) and page with `--limit` and `--offset`.

### Writes

- **Atomic batches.** `ticketd batch plan.json` (or `-` for stdin) applies a JSON
  array of `create` and `change` operations; all succeed or none persist, and an error
  names the failing operation's index. Names such as `$parent` refer to tickets
  created earlier in the batch. Requests are bounded (1 MiB, 100 operations).
- **Safe retries.** `ticketd write` runs a JSON write request with `--request-id`.
  When the Workspace is temporarily locked, the CLI retries the same request
  and reports success after its outcome commits. If contention persists beyond
  the retry window, the command reports the Workspace error.
  Repeating an ID with the same content returns the original result without repeating
  changes; reusing it with different content fails. Outcomes persist atomically with
  the changes and are kept in backups. `activity add`, `activity edit`,
  `document create`, and `document change` also accept `--request-id`.
- **Field-level last write wins.** Writes need no record versions. A change updates
  only the fields it supplies, clearing is explicit, and relationship edits are
  explicit additions and removals. Optional expected values let the desktop editor
  reject a stale save ([ADR 0015](adr/0015-optional-expected-values-guard-editor-saves.md)).
- **Attribution.** `--agent` names the editing agent; a missing name does not prove a
  human made the change.

### Context

`ticketd context T-KQ42` returns one consistent read of a ticket with its derived
availability and tags. Scopes such as `--project`, `--plan`, `--relationships`,
`--activities`, `--documents`, `--backlinks`, `--evidence`, and `--pull-requests` add
related information; an omitted scope is absent. Output is bounded and deterministic:
scope pages hold at most 20 items, capped text has a `truncated` flag, and `next_offset`
says how to fetch more. `plan context` does the same for a Plan. ticketd never returns
the whole Workspace by default and does not use AI to select context.

The pull request scope reads the device-local observations for the selected
GitHub CLI account. It includes freshness and the time of the last successful read.

## Context management

Tickets are workable outcomes; Documents hold context. Desktop and CLI use the same
core workflows for Documents, Activities, Plans, tags, and links
([ADR 0007](adr/0007-context-storage-and-graph-queries.md)).

### Documents

- A **Document** is Markdown with its own ID, an optional title, and no mandatory
  type. Without a title, its heading is the first nonempty line (or, for activity
  details, the Activity's brief). A Document may also carry a **summary**: one
  plain line written by its author (`--summary` on `document create` and `document
change`; an empty value clears it) or by a person in the reader's Edit mode. The
  reader shows it under the meta line. ticketd never writes one.
- Capture opens an editor at once with no required field, autosaves, and creates
  nothing if left empty. Documents opens on **Current work** with pinned items above:
  the Documents of Active Plans and open tickets, one group per Plan, each Plan's spec
  first, then "Open tickets" and "Instructions", with "Finished work" and "No Plan or ticket" closed below
  and read when opened. Recent (by recently opened, recently updated, or title) stays one
  click away; the view and which groups are open are remembered on this computer. Tags,
  pins, and links are optional.
- Searching Documents shows where each result matched: **Titles** (the title holds every
  word) first, then **Inside Documents** with the matching passage under the title. The
  words are marked with a fill and an underline, each group shows its count, and the
  search field shows the total.
- **Filters** applies within the selected view or search. Each selected ordinary
  tag is required, and each active tag group accepts any checked value, including
  its empty choice. **Untagged** finds Documents with zero assignments.
  **Display → Group by tag** keeps the view, search, filters and matching
  selection. A Document appears under each of its tags, or under **Untagged**.
  The result count counts each Document once.
- Reading a long Document: an outline of its headings opens from the right edge, and
  each h2 and h3 can be folded to its first sentence, one at a time or with Fold all
  in the outline. Folds are kept per Document on this computer, never change the
  Markdown, and editing shows everything.
- A Document can be read at full width: the reader's button hides the list, and the
  choice is remembered on this computer. The header then shows "N of M" with Previous
  and Next Document buttons that follow the list as it shows (the chosen view and its
  order), and the outline becomes a rail beside the text with the sections, Fold all,
  Back to top (once scrolled) and the Document's Linked Plans and tickets, all kept in view; once everything is folded, the rail shows how many sections are folded and Unfold all instead of the list. Narrow windows keep taking
  turns between the list and the reader.
- Documents use recoverable trash; permanent deletion is not supported. A Document can
  create a ticket and be linked to several tickets and Plans.
- CLI: the `document` command group (`create`, `show`, `read`, `change`, `recent`,
  `search`, `pin`, `tag`, `trash`, `restore`, `link-ticket`, `create-ticket`, and
  reference queries).

### Workspace instructions

- Settings › AI › Instructions has an autosaving editor for workflow guides and
  topic instructions. Both are Markdown Documents in the Instructions group in
  Documents. The CLI reads the exact Markdown and its revision with
  `ticketd instructions --json` and edits saved Markdown with
  `ticketd instructions edit`. Edits require the Document ID and saved revision.
- A Workspace can keep several workflow guides, choose one for new Chats and
  Automation runs, or choose No guide. The first guide is chosen when it is
  created. New guides start with an editable outline for ticket types, the
  Workspace's tags, workflows by type, and reporting to ticketd. Duplicating a
  guide keeps its text in a new Document and leaves the choice as it was.
- Trashing the chosen guide clears the choice and offers a Restore action.
  Restoring brings the guide back for a person to choose. Undo immediately after
  moving the chosen guide to Trash restores it and chooses it again.
- Tickets, Updates, Documents, Files, Evidence and Plans each have space for one
  set of instructions with three starter lines. Switching guides leaves topic
  instructions in place. Agents read the latest instructions before work on
  that topic. A topic's instructions take precedence over the guide for that
  work, and the person's task takes precedence over both.
- Document roles and the Workspace's guide choice sync through Google Drive and
  S3. Concurrent guide choices appear in Needs review. If two desktops write
  instructions for the same topic, one Document keeps the role and both keep
  their content.

### Activities and activity details

- One chronological ticket feed combines automatic history events and authored
  Activities. Each Activity belongs to one ticket, and its author, including an agent,
  supplies the brief; ticketd does not generate summaries.
- Add update shows one brief editor and Add details a second; posting creates the
  Activity and its supporting Document atomically. Unposted text persists per ticket
  across navigation, failed submission, and restart. An existing Document can be linked
  instead.
- Activity details stay out of ordinary Document browsing and search until the person
  chooses Keep in Documents or sets one as a Plan spec; neither changes its identity.
  Deleting an Activity keeps its details and makes them discoverable.
- Ticket detail shows the original author and known device and short checkout
  labels on recorded work. File and Document links can name who linked them
  separately from their source. Edits preserve the original details and older
  records show the parts their Workspace already knew.
- Automatic events cannot be edited individually. External source conversations are
  separate, read-only provenance.

### Plans

A Plan page shows its purpose, linked Documents, progress, and tickets. Set as spec
selects an existing Document as the Plan's principal long-form entry point without
copying it. Creating a ticket from inside a Plan makes it a member. Flow shows open
tickets in Can start, After one step, and Later. Later appears when it has tickets.
Outside blockers are named on the tickets that wait on them. The CLI's `plan`
command group includes `spec`, `document`, and `context`.

The Plan Overview shows when a ticket entered its current status and puts
reviews that unblock the most work first, with longer waits breaking ties.
The head no longer links to a member ticket's pull request; the Plan's own
Evidence shows its pull requests.

A Plan keeps its own record, separate from its tickets and with no master ticket.
Plan updates are authored like a ticket's: run-level progress such as a start, a
merged wave, a change of direction, a request for the person, or a handoff, with
optional details Document. Archived Plans accept them too. Plan Evidence takes the
same kinds as a ticket's (pull request, commit, branch, worktree, verification). Its
pull request rows are static: name, number and a link, with no live state. Files and
Documents holds the spec, linked Documents and files attached directly to the Plan.
A Plan's updates, evidence and files never mix with its tickets': a member's pull
request is not the Plan's evidence, and a member's files are not the Plan's files.

Five changes appear in the Plan's Activity on their own: renamed, purpose changed,
spec set or cleared, archived or reactivated, and evidence added or removed. Tickets
joining or leaving and supporting Documents do not. Activity shows Updates or All.

A Plan update newer than the last one this person saw on this computer is new. The
Latest update card shows a blue dot beside New, and so does the Plan switch on a
narrow window. It opens no Inbox entry, never repeats in Since you last looked, and
does not change the Plans page or the sidebar dot. Plan records sync between desktops
and are never published to GitHub.

An active Plan without tickets shows how to start on Overview, Board, and
Flow. Add tickets opens the existing ticket picker. With Chat enabled,
Plan it with an agent opens New Chat with the Plan preselected as a linked
record and an editable draft that mentions its spec Document when available.
The person sends the message when ready.

An active Plan with tickets shows Ready to wrap up on the Overview when all
tickets are closed or the only open tickets are waiting solely on tickets
outside the Plan. Move opens the Plan picker for the remaining tickets.
Archive Plan acts immediately, with Undo and Retry on the status line.

The Tickets rail's Ticket files section groups direct Attachments by member ticket. Go
through all opens a single viewer in Overview order. Each file names the
ticket it came from and offers Open ticket. Archived Plans show the total and
keep Go through all available.

On an active Plan's Overview, Since you last looked shows the latest change
for up to five tickets. It includes status changes, tickets joining the Plan,
and the first sentence of authored updates. Each entry opens its ticket.
The first successful activity read sets the baseline without showing older
changes. The last look stays fixed during each visit. Leaving the Plan or
closing the app saves the latest activity the Overview displayed on this
computer, so changes that arrive after the display are still new on return.

### Context graph

The graph shows tickets, Documents, and Plans and their explicit relationships. It
opens around the selected item at one hop, with search, filters, expansion, and a
connected-items list alongside. Scopes are bounded and report omitted information by
relationship group. Relationship kinds keep
distinct meanings (blocks, parent of, related, discovered, mentions, attached, in Plan,
spec of, and others; see [GLOSSARY.md](../GLOSSARY.md#language)). Tags filter or color
nodes but never create edges. Activities are not nodes: their supporting Documents
connect to the owning ticket. The desktop Workspace graph page is hidden pending
improvements. The workspace scope is available through `ticketd graph --context --workspace`.

## Shipped extensions

### Attention inbox

People follow tickets to collect changes in an inbox: new authored Activities, status
changes, and relationship changes, with read and unread state and navigation to the
change. Following and read state are personal, local preferences. Sync conflicts and
due reminders also arrive here. CLI: `ticketd inbox`.

The desktop Inbox also holds everything AI needs from the person under "Needs you":
agent reviews, due reminders, and every Chat that is waiting, meaning an approval, a
question, or a failure not yet seen. Chats count by the same rule as the Chats overview
(active and archived Chats, never Trash), so the Inbox count and the Chat list never
disagree. A Chat entry opens that Chat beside the list at its decision; a ticket entry
opens its triage card. The sidebar's orange Inbox count equals the Needs you entries, and
Chats shows only what is working and finished Chats not yet seen.

### References and contextual relationships

References in descriptions and Activities are clickable, and each ticket lists incoming
backlinks with the passage containing the reference. Related and Discovered
relationships connect tickets without affecting readiness or hierarchy
(`add-relationship`, `backlinks`).

### Bulk editing

People select tickets in the list and change status, project, or Plan, add or
remove tags, or set or clear one tag group across the selection. A group change
leaves other groups and ordinary tags in place and records the change in each
ticket's history. Each bulk edit applies atomically to every selected ticket or
to none.

### Reminders

A person has at most one reminder per ticket, with reschedule, snooze, and dismiss.
A reminder brings the ticket back to attention without changing status or
readiness. Due reminders appear in the inbox while the desktop runs, and missed ones
appear at the next start. CLI: `ticketd reminder` (`set`, `snooze`, `dismiss`).

### Duplicates

Marking a ticket Duplicate requires choosing its canonical ticket; status and
relationship change together and are recorded in history. Each duplicate points
directly to one canonical ticket, and self-links and cycles are rejected. Blocking
dependencies on the duplicate are reviewed first: each is replaced on the canonical
ticket, removed, or retained, and all decisions apply atomically with cycle
validation. Removing the designation restores the status held before. Duplicate and
Canceled blockers never satisfy their dependents. CLI: `mark-duplicate`,
`preview-duplicate`, `remove-duplicate`; see [CLI workflows](cli.md#duplicates).

### Implementation evidence

People and agents attach named evidence to a ticket: pull request URLs, commits,
branches, worktree paths, and verification results. CLI: `ticketd evidence add`,
`edit`, `delete`, and `list`; `context --evidence`.

The **Pull requests** group in Evidence shows the status of linked github.com
pull requests readable by the selected GitHub CLI account. Open and draft
pull requests show GitHub’s review decision and the checks for the current
revision. GitHub uses the test merge commit when it reports checks and the PR
head otherwise. Open a check or review in GitHub for details or to take action.
The authored evidence link follows the ticket in Workspace sync. Each device
reads and keeps its own observations.

### Local attachments

An **Attachment** is a reusable file identity within one Workspace, stored as an
immutable local snapshot with its original bytes, filename, size, and a separate
display name. The per-file limit is 100 MiB.

- Files attach to a ticket from its property rail, or insert into any editor as
  Markdown links (`ticketd://attachment/<workspace-id>/<attachment-id>`) by file
  selection, drop, or screenshot paste, with per-file progress, Cancel, and Retry.
- **Files** opens on Current work. It groups files from open tickets and Active Plans
  by Plan, followed by Open tickets. A Document's files are current if the Document
  belongs to an Active Plan or is linked to an open ticket. Finished work and
  Unused are folded below. Unused shows its total size and offers Clean up. Recent
  lists files newest first. Search shows matches by display name, original filename,
  and file ID first, then the files of matching tickets and Plans.
- Images, video, and audio preview locally. Drag an image or PDF to pan when it
  extends past the preview. A PDF opens as pages with a page number, zoom and Fit.
  A log or text file opens with line numbers, Find, Wrap lines and copy (the whole
  file up to 20 MB, otherwise its last 5 MB, and the viewer says which).
- The Attachment viewer runs local UTF-8 HTML files up to 50 MiB in an isolated
  preview. JavaScript, embedded fonts and images, and online HTTPS resources work
  by default. The page keeps its authored appearance and supports its own
  controls and navigation. Transparent pages use the browser's default canvas
  for their color scheme. Following an external HTTPS or mailto link shows its
  destination. Choose **Open link** to open it in the system's default handler.
  Details describes the interactive, online sandbox. For a report larger than
  50 MiB, the viewer explains the file is too large and offers **Export**.
- Local ZIP Attachments with browser-ready HTML pages can preview with their
  bundled styles, scripts, fonts and images. The viewer opens a root
  `index.html` or `index.htm` when present, including inside a single wrapper
  folder. Otherwise it starts on the first page by path. The Page control shows
  the active page and lets you search and switch pages in a multi-page bundle.
  Relative links between pages stay in the preview and update the picker.
  Details shows the page count. ZIPs without browser-ready HTML can be exported.
- In Files, **Open viewer** expands the selected Attachment into the dialog
  while keeping your place in the list. **Full-window** expands the dialog
  within the ticketd window. HTML previews offer zoom, **Fit**, **Actual size**,
  **Find in page** and **Reload preview**. Use Cmd+F or Ctrl+F to find text, see
  the match count and step through matches. Reload restarts the active page
  while keeping the zoom and Find query.
- HTML Attachment cards show a static, offline still with embedded data fonts
  when usable markup fits within 8 MiB. Larger files and pages without usable
  static content fall back to a file tile.
- File tags belong to the Attachment identity and appear wherever the same file
  is used. They can be assigned to unused snapshots and Google Drive references
  and survive quarantine and restore. A new snapshot starts untagged.
- Files combines text search, file type and the same tag filters as Documents.
  **Group by tag** shows individual files under each assigned tag or **Untagged**.
  The count uses Attachment identity, so reuse and multiple tags count once.
  Plan and Recent views build filtered stacks from the matching files. Their
  contact sheet and preview controls walk that set. Opening the home from a
  file's header shows its complete set.
- Cleanup is explicit and reversible: unused files move to quarantine, can be
  restored, and are removed only by a confirmed purge that rechecks every protecting
  reference (saved references, drafts, Undo, Trash).
- **Export Markdown with files** writes Markdown, referenced snapshots, and a
  manifest into a new folder ([export](export.md)). Backups carry every retained file.
- CLI: the `attachment` command group (`add`, `list`, `search`, `link`, `detach`,
  `export`, `usage`, `quarantine`, `purge`, and more).

### Google Drive references and uploads

Authorization uses ticketd's Google app registration and the `drive.file` scope, so
only files the person selects are accessible. Credentials stay in the operating
system's secure store.

- **References.** The attachment picker has a Google Drive tab. A reference points at
  current Drive content, not a snapshot; Docs, Sheets, and Slides open in Drive.
  Last-known metadata survives offline and provider failures, and each access failure
  has its own recovery. Removing a reference never deletes the Drive file or changes
  sharing. CLI: `attachment drive-add`, `drive-resolve`, `drive-authorize`.
- **Uploads.** Settings › Storage lets you choose where new attachments go
  on this computer (works offline, included in backups) or in Google Drive
  (not in backups). Files already attached stay
  where they are. Each upload keeps its destination through retry and restart, and a
  provider failure never silently falls back to local storage. Uploads are durable
  operations whose retry verifies provenance, size, and digest. An uploaded copy is not
  an immutable snapshot: ticketd compares its checksum and size and exports its bytes
  only when they verify. CLI: `attachment destination`, `drive-upload`,
  `drive-upload-status`.
  - **One Google sign-in.** Files and Workspace sync use the same Google account and the
    same stored credential, so one consent serves both. The Files page names the account
    ("`sam.lee@gmail.com`, the one Workspace sync uses") with Use another account…, and
    Workspace sync's step 3 offers the same. Switching signs both in with the new
    account, and a dialog says what changes in each before anything does: sync stops on
    this computer until a Workspace is chosen in the new account, and new files are kept
    on this computer until Google Drive is chosen again. When the sign-in ends, both show
    it, and one Sign in again resumes both; it has to be the same account, and another account is
    refused until Use another account… moves both. Choosing Drive on Files after sync has signed
    in needs no second consent, and Workspace sync set up after Files used Drive signs in
    with that account without asking again.
  - **Where uploads go.** While Workspace sync is on Google Drive, uploads go to an
    **Uploads** folder inside the sync folder, and the page offers no folder to choose
    (a Drive folder chosen earlier gives way to it). While sync is off or on S3, the
    folder is the one chosen in Drive, with Change folder…. Workspace sync treats Uploads
    as the person's files: it never reads it as Workspace files, and Replace, Disconnect
    and Reconnect never touch it (their dialogs say so). See
    [sync file format](sync-file-format.md#files-that-are-not-records).
- Backups keep remote metadata and operations, never remote bytes or credentials.

### Ticket sources

Settings › Source Control shows the active GitHub CLI login for each
configured host. Sign in opens the browser and shows the one-time code in
ticketd. Under **Project logins**, an active Project with a GitHub host can
choose a different login already signed into the GitHub CLI for that host.
**Use active login** clears that choice. The same logins serve issue imports
and linked pull requests. You can link a `github.com` pull request in a
ticket’s Evidence with zero issue import repositories.

GitHub Issues is built in as one integration per device. Open the GitHub row
in Settings › Ticket sources to manage repositories, assignee and label
filters, and refresh. Its sign-in summary links to Source Control. To use an
Enterprise host for the first repository, choose **Add a repository**, enter
its host and any nondefault port, then choose **Check sign-in**. Removing a
repository stops import and refresh for its tickets, which keep their last
synced content and local work. Adding it again resumes refresh of the
existing tickets.
Linear ships with the desktop app as a ticket source extension. Extensions use the same ticket authority and refresh
workflows as GitHub. [External ticket authority](adr/0006-external-ticket-authority.md)

Install another extension from a local folder with `ticketd source extension add PATH`,
or from Settings › Ticket sources with **Add a custom source**. Both show the
program, its arguments and its declared hosts, ask once, and leave the same
registration. A folder that cannot be added (no `ticketd-source.json`, or a
manifest that needs a newer ticketd) says why before anything is shown. The
provider then appears in Ticket sources with a Custom tag; if its files change
it is listed as stopped until it is added again, from the app or the CLI. Authors can link their build folder with
`ticketd source extension link PATH`. The author guide covers the contract,
the TypeScript example and conformance. [Write a ticket source extension](ticket-source-extensions.md)

- Connect your **Linear** teams with
  a personal API key that can read them. Filter discovery by assignee, labels, or
  project. ticketd syncs the issue's current state and its comments and
  timeline.
- Settings › Ticket sources is one table of every source with its status, what it
  signs in with and what it brings in. An extension's page lets you add,
  rename or remove its account connections. Several accounts can connect to the
  same extension. Connections stay on this device and are excluded
  from Workspace sync, portable backups, and JSON exports.
- Extension credentials go in the system keychain. When a tracker rejects
  authentication, **Needs sign-in** opens the credential fields for that
  connection. On Linux without a usable keyring, ticketd keeps entered
  credentials until the current process closes and displays a notice.
  [Credential setup](ticket-source-extensions.md#supplying-credentials) covers
  environment overrides and password commands.
- Preview discovery rules before saving. The available rules depend on the provider.
  Matching issues are imported on refresh, which runs at desktop startup,
  periodically while the desktop is open, and on demand
  (`ticketd source github refresh` or `ticketd source CONNECTION refresh`).
  When extension connections overlap, one ticket is
  imported and refreshed through one connection. When no local connection covers
  a ticket, it shows its last synced content and says the provider isn’t connected
  on this desktop. The ticket carries the provider’s display name and icon.
  During a manually started refresh, **Cancel sync** is available in Settings › Ticket sources.
- An **externally owned** ticket receives its title, description, confirmed closures
  and reopenings from the tracker. Progress on open issues, Plan membership,
  relationships, tags, Activities, and Documents stay in ticketd.
  A source reports a typed state category and its own name for the state. Every
  non-terminal state is open and imports as Todo. A completed issue is Done, a
  not-planned issue is Canceled, and a duplicate is Duplicate. An unknown state
  gets flagged and keeps the ticket's status. While the issue stays open, people
  and agents manage Todo, In progress, and In review in ticketd. A reopened
  issue returns to Todo. The detail shows the tracker's state name alongside
  ticketd's status, for example “GitHub: Closed (not planned)”.
- A **locally owned** ticket in Todo, In progress, or In review can be published once
  through GitHub or a connection that supports publication. The preview shows
  exactly what would be sent. GitHub selects the ticket's Project remote or uses
  the saved repositories as choices. An extension selects the Project remote
  when its connection lists that repository on the matching host. You can choose
  another allowed destination. Using the Project remote as the default requires
  the preview's fingerprint. Ownership transfers after ticketd confirms that the
  issue exists. Resolve an uncertain result before retrying to avoid creating a
  second issue. Local Activities, Plan membership,
  dependencies, and subtickets are not published, and workspace-only attachment
  links block publication until removed. GitHub refresh keeps the published
  ticket up to date even without an import rule for its repository. Only an
  import rule brings in additional issues. Ongoing synchronization is inbound only.
  Linear publishes to one of the connection’s selected teams. Desktop shows the
  team name and key. On the CLI, pass the team UUID from `--preview` as
  `--destination` when more than one team is configured. The Linear key must
  allow issue creation.
- Recovery of an unresolved GitHub publication uses the original host and
  verified login. A legacy attempt with an unknown login can attach a verified
  issue on the confirmed original host. Ruling out creation requires the
  original login.
  [Recover an unresolved publication](cli.md#recover-an-unresolved-publication)
- If an issue disappears or becomes unavailable, ticketd keeps its status, content,
  and local work and shows a warning. **Take ownership** makes it local and stops
  synchronization.
- A legacy GitHub ticket with an unverified host can hold a potential duplicate
  import until you confirm the issue's current URL on its original host. This
  repairs the link on the existing ticket and preserves its ownership.
  [Recover a legacy GitHub issue link](cli.md#recover-a-legacy-github-issue-link)
- A saved connection remains in Sources when its extension is uninstalled.
  You can rename or remove it while the extension is unavailable.
- Remove a connection in Settings › Ticket sources or with
  `ticketd source CONNECTION remove`. Its tickets keep their external identity,
  last synced content, status and local work, and show **Connection removed** on
  this desktop. Discovery of the same issue through a covering connection resumes
  sync unless you took ownership. Any unresolved publication stays recorded
  and continues to block a second create.
- Extension stderr stays in bounded local logs with known credentials redacted.
  The Diagnostics export includes line counts from recent source connection logs.
- Use `ticketd source add PROVIDER` to add a connection and `ticketd source list`
  to find its ID. When several connections can publish, pass
  `ticketd source publish T-XYZ --connection CONNECTION --preview`.

#### Project remote routing

A newly imported GitHub issue is linked to the active Project whose Project remote
matches its repository, including the host. The ticket arrives in No project
when no Project claims the repository or the Project is archived. An archived
Project keeps its claim, and discovery and refresh continue. Reactivating the
Project resumes routing future imports and preserves earlier assignments. When
import links a Project, it records a Project membership change in the ticket's
history. Project links remain locally editable.
When GitHub confirms a transfer to another repository, refresh follows the issue
on the same ticket and keeps its existing project link and local work.
Changing or clearing a Project remote affects future imports. Each device keeps
its own Project remotes alongside checkout and source settings. Workspace export
and backups include them.
[ADR 0021](adr/0021-route-external-tickets-to-projects-by-project-remote.md)

After setting a Project remote, review the GitHub backfill or select a matching
extension connection and review its effect, then confirm. This adds the repository to discovery when needed and links the existing non-trashed,
unlinked tickets whose source still owns them and reports the same repository.
Backfill includes tickets outside the current discovery filters and records an
ordinary project membership change for each ticket. If the repository is already
listed, backfill works offline. If the source needs setup, the preview identifies
the repository to add. Confirming applies the reviewed changes together. If the
effect changes before confirmation, review the updated preview.

GitHub source settings show the Project each saved discovery repository routes to.
For an archived claim, the destination is No project and the preview names the
archived Project. Link an unclaimed repository to an active Project with a local
checkout and no Project remote, or create a Project from a checkout folder,
then review backfill. Removing a repository from discovery leaves its Project
remote on the Project.

### Workspace sync

A person using ticketd on several desktops gets the same Workspace content and
managed Attachments on each through their own Google Drive or their own S3 bucket.
Every desktop keeps its own local Workspace and stays usable offline. There is no
ticketd account, server, or subscription
([ADR 0011](adr/0011-markdown-file-sync-through-google-drive.md);
[ADR 0018](adr/0018-s3-sync-storage-signed-in-through-the-aws-cli.md);
[sync file format](sync-file-format.md)). A Workspace has one storage. Everything
below applies to both unless it names one.

- **Storage.** One visible folder, in Drive or under a prefix in the bucket, holds one
  Markdown file per ticket, Document, Plan, and project; a ticket's Activities and evidence are sections of its file.
  Managed Attachment tags travel as metadata and are available when the file is set to
  download on demand. Google Drive references and their tags stay on the device
  that holds them. Managed Attachment bytes are ordinary files. Content is stored
  unencrypted, and the live SQLite
  database is never synchronized. Inbox read state, checkout paths, credentials, source
  settings, window layout, drafts, and upload queues stay local.
- **Recorded work.** Other desktops can read saved Activities, status history and
  available evidence. Origin details include known actors and short device and checkout
  labels from the time of the work. A Worktree's full local path stays on the computer
  that recorded it. Chats, tool output, live work indicators, and controls for approvals,
  replies, and stops stay on the Chat's host.
- **Setup.** Settings › Workspace sync takes four steps. First the person says whether
  this computer starts a Workspace or joins one; Start is the default when this computer
  holds tickets or Documents, Join when it is empty, and Join says what it would replace.
  Then Google Drive or S3, and signing in. Then ticketd reads the storage before it writes
  anything: when the storage already holds a Workspace, Join is preselected even if this
  computer holds tickets, with what it holds and what it replaces here, and "Start a
  separate Workspace" is the second option, never preselected, saying that the two can't
  be merged later. Joining downloads the Workspace after a safety backup of this
  computer's. A folder this computer synced before is offered first as Reconnect, which
  merges both sides and replaces nothing. With nothing in the storage, Start goes
  straight to the first sync. The first sync shows its progress and has no Back.
  Independent Workspaces are never merged automatically. A joining desktop takes a fresh
  device code when needed so references never clash. Disconnecting deletes nothing, and
  the same account (or, for S3, the same bucket and prefix) can reconnect to its folder.
  Restoring a backup disconnects the Workspace from its storage, and says so first; afterwards setup offers Reconnect to the folder it used. To move from Drive to S3,
  disconnect Drive and upload the Workspace to a bucket; there is no migration.
- **While syncing.** Settings › Workspace sync shows one status row: the state in a
  word, when sync last checked, and which sign-in it uses. When sync stops (the sign-in
  ended, the folder is missing, storage is full, offline, slowed down, a changed S3
  service, a missing AWS CLI, or any other failure) the same row carries the cause, says
  what is kept meanwhile ("3 changes are saved here and upload after you sign in") and
  offers the one fix, the same as the sidebar Sync status popup. Below it, Computers lists the
  computers that share the Workspace from the device registry as this computer last read
  it: this one first, with Rename…, then the others with their last change and ticket
  codes. A new name reaches the registry on the next run. Options set how often to check
  for changes (at least 30 seconds, 60 by default) with Check now, and whether files from
  other computers download automatically or when opened. The last row stops syncing on
  this computer, which deletes nothing.
- **When it runs.** While the desktop is open: at launch and reconnect, by polling
  the storage (every minute by default), shortly after a save, and on Sync now. Exit
  makes a bounded attempt to upload pending changes. The CLI never contacts the
  storage; its changes upload when the desktop next runs. Local saving continues
  through outages and expired authorization. The Sync status popup and its states work the
  same for both storages and name the one in use.
- **Conflicts.** Each desktop compares both sides with its last-synced copy. Different
  fields combine. Each applicable tag group on a Ticket, Document or managed file
  is its own field. Clearing a choice counts as a change. Ordinary tags and
  other sets combine additions and removals. If the same field changed on both, the local
  value is kept and the record is marked Needs review, with a side-by-side
  comparison (also reachable from the inbox). Text is never merged automatically. A dependency loop formed by two desktops drops the later
  dependency everywhere, with a notice. No conflict copies are created.
- **Tag vocabulary.** Group order, membership, scope, appearance and uploaded
  thumbnails travel with the Workspace. If a layout change and its reviewed
  choices arrive separately, sync waits to apply the layout until the choices
  fit. The Inbox names the affected Ticket, Document or file if its choices
  still need attention.
- **Deletion.** Sync never deletes a record; Trash is a synced field. A missing file or
  failed authorization is never a deletion, and unreadable or newer-format files are
  skipped with a Needs attention notice.
- **Version history.** Each desktop keeps the previous version of a ticket or Document
  whenever an edit or incoming sync replaces it, for 30 days. A History view compares
  versions, and restoring one is an ordinary edit. A desktop that never had a version
  reads earlier ones from Drive's revisions or the bucket's object versions.

#### S3

An S3 bucket is a second storage for Workspace sync. It is for people who keep their
data in AWS, or in an S3-compatible service such as MinIO or Ceph, and would rather
not use a Google account. Drive references and uploaded copies stay Google Drive only.
Setup, IAM permissions and the lifecycle rule are in
[S3 sync setup](install.md#s3-sync-setup).

- **Sign-in.** ticketd uses the AWS CLI v2 (2.13 or later) the person already has and
  one of its profiles, so IAM Identity Center (SSO), assumed roles, MFA and
  credential helpers work as in a terminal. It runs the CLI for the profile list and
  short-lived credentials, keeps those credentials in memory only, asks for fresh ones
  before they expire, and stores no AWS secret: not in the operating system's secure
  store, a backup or the Workspace. It sends the S3 requests itself, never through the
  CLI. When the CLI is missing or too old, or the machine has no profile, setup says
  what to install or create (`aws configure sso` or `aws configure`), and the person
  can choose the `aws` program when it is not found.
- **Setup.** In Settings › Workspace sync the person chooses S3, picks a profile,
  chooses Sign in when the profile needs it (it runs `aws sso login`, or `aws login`
  for a profile set up that way, and opens the browser), then chooses the bucket and a
  key prefix (`ticketd/` by default). The bucket is picked from a list when the
  profile may list buckets and typed otherwise. The bucket's region comes from the
  bucket, and the endpoint of an S3-compatible service from the profile. Then Choose a
  workspace (Upload, Download, Reconnect), First sync, and In sync follow, as with
  Drive. A second desktop uses its own profile, under any name, that reaches the same
  bucket.
- **Bucket check.** Before the first Upload, Download or Reconnect, ticketd checks the
  bucket and refuses one that cannot sync safely, with a message that says what to
  fix: Versioning off or suspended, no conditional writes (a second create with
  `If-None-Match: *` must be refused), a missing permission, a KMS key the profile
  cannot use, a missing bucket, or an unsupported bucket type such as an S3 directory
  bucket. It leaves one small `.ticketd-bucket-check` object under the prefix, because
  sync never deletes. A failed check can be tried again after the fix.
- **Which services.** AWS S3, MinIO and Ceph RGW 20.x are confirmed; the MinIO
  contract tests run in CI. Cloudflare R2 (no Versioning), the Google Cloud Storage XML
  API (it ignores conditional headers) and S3 directory buckets are refused. Because a
  list of services goes out of date, every bucket is checked at setup. Reading an
  endpoint of a profile that has a `services` section needs AWS CLI 2.34.22; an older
  CLI asks the person to update it, and a profile without that section works with any
  supported CLI.
- **Folder layout.** The bucket holds the same record folders as Drive, one readable
  Markdown file per record, but keyed by GUID, since an S3 key cannot be renamed
  without deleting. The readable name is the object's download name in the console.
  Attachments over 16 MiB upload in parts and resume after an interruption from the
  last finished part. A Markdown file uploaded by hand with `aws s3 cp` counts as an
  edit from another device once it validates.
- **Conflicting writes.** A write to S3 fails instead of replacing a file another
  desktop just changed, so that change goes through the normal merge. Versioning keeps
  every version of a file, which History uses.
- **One service per bucket.** ticketd remembers which S3 service (AWS or an
  S3-compatible endpoint) the Workspace's bucket was connected through. If the
  profile is edited to reach another one, sync stops with a message that the profile
  now points to another service, and starts again when the profile points back. To
  move a bucket on purpose, Disconnect, then connect again. A Workspace connected
  before this was remembered takes the profile's service the next time sync works.
- **Ended sign-in.** When the AWS session ends (an IAM Identity Center session lasts
  8 hours by default), the Sync status popup and the Workspace sync page show Sign in to AWS
  again, with a Sign in button, and no dialog interrupts the person. Changes keep
  saving on this computer and upload after sign-in. Quitting does not wait on an ended
  session. A profile with static access keys has no session to end.
- **Connected view.** The page shows the AWS identity ticketd uses (from STS), the
  bucket, prefix and profile, and either Open in AWS console (AWS buckets) or Copy
  `s3://` address (any other endpoint), plus the desktop's own settings and
  Disconnect. A missing bucket folder, throttling and no network show the same
  recovery states as Drive, worded for S3.
- **Cost and encryption.** The person pays their provider for requests, storage and
  kept versions. Content is stored as ticketd wrote it, unencrypted by ticketd;
  encryption at rest is the bucket's configuration. A lifecycle rule that expires
  noncurrent versions after more than 30 days keeps storage and listing costs bounded
  and leaves History intact; ticketd recommends it and never sets it.

### Backup, restore, and export

**Restore points.** The first time the desktop opens each day it saves a restore point
of the Workspace in the background, checks it as a restore would, and keeps the last 7.
Back up now in Settings or on the sidebar Sync status popup's Backups row adds one at
once, with no file to choose, and counts among the 7. The Backups row shows the latest
verified restore point, and its card shows the recent points and opens Backups & export.
The popup and Settings both show when a daily or manual backup is running. Both show a
daily backup failure while keeping the latest verified point available. Restore points
stay on this computer in a folder beside the Workspace file. They are never synced,
never part of the Workspace and never inside a sync folder. The Workspace's
retained local files are kept once for all the points that hold them, so seven points
cost about one copy of the files, and deleting an old point never removes a file a newer
one needs. The copies saved before a restore or before an update that changes the
Workspace format are listed with them under a label and are kept besides the 7. A point
that fails its check is listed as one that can't be restored. Writing a point never
holds up the window. Restoring one goes through
the same review as restoring a file, which stays available as Restore from a file….

`ticketd backup PATH` saves a consistent backup including every retained local file.
Complete backups and restore points wait for the Chat history already accepted when
the copy was requested. The Chat can keep running while the backup waits for that
fixed point. If the history cannot be saved, ticketd reports how to retry.
`ticketd inspect-backup` verifies integrity and checksums without restoring, and
`ticketd restore-workspace` restores after saving a safety copy (with `--target`, into
a separate database). The desktop offers the same review and restore, and missing or
damaged bytes block restoration before the current Workspace changes. Pending Chat
history stays with the Workspace that accepted it, including after replacement.
`ticketd export`
writes a portable JSON snapshot, and `ticketd export-markdown` writes Markdown with
files. Backups preserve tag assignments and group scope. The Markdown bundle
manifest includes the saved Document's tags and the tags of known files in the
bundle ([export](export.md)). Backups and exports never contain credentials or remote
file bytes.

### Native Chats

Open Chats from the workspace sidebar. A Chat uses the person's installed
Claude Code, Codex or Antigravity harness with its own sign-in. ticketd detects the installation and guides the person to the harness's login; it does not
collect OAuth tokens, proxy model requests, or change billing. Settings › Agents lists
the agents found on this computer, their readiness, and a fix for a missing sign-in.
Opening an agent shows its sign-in, its program, and the choices last used in New Chat.

The Agents group in the sidebar Sync status popup shows agent readiness and
the ticketd skill on this computer. Codex and Claude Code read available
subscription usage from their installed harness before any Chat starts, cache
the reading in memory on this computer, and refresh it automatically every
minute while the ticketd window is active. The row shows the most consumed
current window and flags 80% or more. The details card shows the reported
windows, including model-specific limits where the harness supplies them, their
resets, and when usage was read. Use the row action to force a fresh usage
check immediately. When the harness has no windows to share, the row reads
“Not reported.” Claude Code's `/usage` command also shows the limits available
to that account. Account and usage details stay on this computer. A failed read
keeps prior usage only when the harness confirms the same account. Antigravity
shows its setup and skill status with usage marked “Not reported.”

- **Identity.** A Chat is a standalone Workspace conversation that can start without a
  project or ticket and link to projects, tickets, Documents, and Plans without being
  owned by any. A Chat keeps the harness it was created with and needs an execution
  folder (an existing one or a persistent managed one). Ticket detail's unified
  **Chats** list shows both directly linked Chats and linked sub-agents (naming each
  sub-agent, its status, and its parent Chat) and opens directly to that Chat or
  sub-agent view; running linked sub-agents also appear immediately in the Ticket's
  live working bar.
  A Plan link opens the Plan from the Chat. Use the Link picker or `ticketd chat link`
  to attach records to an existing Chat.
  Opening a ticket link from a Chat (a linked-record chip, a mention or a receipt)
  shows the ticket beside the conversation and temporarily hides the Chats list
  and Chat details. The ticket's chip stays highlighted. Escape or the ticket's close button
  restores the previous layout, including the Chat details state, selected
  transcript, draft, scroll and open file tabs. The same holds for a Chat open
  beside the Inbox list. In a narrow window the ticket replaces the conversation.
  Before sending, the person picks the harness and, from what it reports, its model,
  effort, and permission mode. Full access, where the harness edits and runs
  commands without asking, is a choice for a person's Chat.
- **Autonomous and explicit links.** Qualifying `ticketd` CLI writes inside a hosted
  Chat (`TICKETD_CHAT_ID`) link touched records automatically when attribution is
  unambiguous across Claude Code, Codex, Antigravity, and Automation Chats; when
  concurrent Steps make attribution ambiguous, no automatic link is created.
  Main-agent writes link Plans (`plan create`,
  `plan rename`, `plan purpose`, `plan spec`, `plan document`, `plan add`) and
  standalone tickets (`create` without a Plan, `change`, `activity add`/`edit`,
  `evidence add`/`edit`, `batch`, `write`) to the Chat, with **Plan-batch restraint**:
  creating member tickets inside a Plan (`create --plan`, or `batch`/`write` creating
  tickets with a Plan) links only the Plan so the Chat header is not flooded. Sub-agent
  writes (`create`, `change`, `activity add`/`edit`, `evidence add`/`edit`, `batch`,
  `write`) link the touched ticket directly to that sub-agent and stay isolated from
  the parent Chat's links; sub-agent Ticket links persist across sub-agent resumes and
  remain visible in a muted `(in Trash)` state when trashed. Read-only commands
  (`show`, `context`, `list`, `search`, `plan show`, `plan context`, `document *`,
  `chat links`), `trash`, `restore`, `plan remove`, tag-only, dependency/relationship-only,
  reminder-only edits, and Document or Project writes never auto-link. Main agents and
  sub-agents can also run `ticketd chat link`, `ticketd chat unlink`, and `ticketd chat links`
  intentionally (for example, a read-only review sub-agent attaching a ticket);
  sub-agent calls route to that sub-agent for tickets only and refuse non-ticket flags.
  Unlinking a record in the desktop UI or with `ticketd chat unlink` suppresses future
  automatic re-linking for that record on that scope until it is explicitly
  linked again: via the Link picker or `ticketd chat link` for a Chat, or via the
  sub-agent's Undo control or `ticketd chat link` run for that sub-agent for a
  sub-agent Ticket link. Agent-driven link changes
  do not trigger redundant mid-session context re-injection on live sessions; manual UI
  link edits and fresh or resumed sessions continue to build or refresh Chat context.
- **Chats list.** Search locally by title, linked ticket reference or project, and
  filter by **All**, **Working** or **Unread**. Pin a Chat from its row menu to keep it
  in **Pinned Chats** at the top of the active list on this device. The remaining
  active Chats are grouped into Working and Not working. All groups, Archived Chats
  and Trash list the newest Chats first. A Chat counts as Working while it waits for
  approval or an answer, or while its background sub-agents keep working. Rows show
  status, the latest activity time, and a live step or sub-agent count where available. Collapse the list to a rail to give the conversation
  more room.
- **Titles.** A Chat is titled by its first line, cut at a word with "…" when it runs
  past 80 characters. A Chat started from a ticket takes the ticket's title instead of
  repeating "Work on T-12:", and the linked chip then shows the reference alone.
  These defaults apply to existing Chats too. An agent can give the current Chat a
  title with `ticketd chat rename "Short task title"`. The Chat header and list
  menus both offer **Rename Chat…**. The saved title appears in
  the header and Chats list. A row's second line
  says what the Chat last did (the first sentence of its last turn's records row, where a
  ticket's status moves read as the net move; else the files it changed, or the first
  words of its reply), and "Working" while it runs.
- **Folder choice.** New Chat offers locally registered Project checkouts,
  recent folders, a Scratch folder, and the system folder chooser. New Chat
  remembers the last folder picked on this computer, including Scratch. A
  Chat opened from a ticket or Plan uses its supplied folder. If the remembered
  folder is missing, New Chat opens on Scratch. If an existing Chat's folder
  goes missing, it can continue in another Project checkout or a folder chosen
  through the system chooser.
- **New worktree.** In New Chat, opt in beside a registered Git folder to
  create a linked checkout from the Project's default branch or another local
  branch or commit. The branch name is editable. First Send creates the checkout
  and starts the agent there. If creation or launch fails, the prompt stays in
  the draft. Retry uses the checkout already created for that send.
- **Reuse a worktree.** New Chat lists available worktrees in Folder, with
  worktrees linked to the ticket first. A Chat resumes in its selected
  checkout. If the folder becomes unavailable, the Chat keeps its history and
  offers folder recovery. A worktree is in use from the start of a Chat or
  Automation session until its process exits, including while it waits for work.
- **Worktree storage.** Settings › Storage lists the worktrees ticketd created on
  this computer, including archived Projects. Sort by Size or Last file edit,
  refresh the measurements or open a checkout folder. Size counts regular files
  including ignored output. Last file edit uses tracked files and unignored
  new files.
- **Review worktree removal.** The Storage row menu opens a fresh review of the
  exact folder, size, current branch, Git state, and any ignored paths. Confirm
  deletion of ignored files before removing the checkout. Active use, local
  changes, or unverified ownership block removal. Review again if the checkout
  changes. Removing the checkout retains the branch, ticket, and Chat history.
- **Workflow guide.** The guide in use goes with the first message of a new Chat,
  including a Chat with no linked records or a Chat started by an Automation.
  The Chat keeps that copy for later context sends. The context Step names the
  guide and the transcript shows the person's own words. Chat context shows
  whether the same Document's Markdown has changed since.
- **Codex composer.** Type `$` to find enabled skills for the Chat's folder.
  Choosing a skill inserts its mention into the draft. At the start of a draft,
  `/` offers the model picker and, when available, the permissions picker.
- **Antigravity.** The person's installed `agy` serves the Chat over ACP. New
  Chats use Antigravity settings by default. Permission choices come from
  the harness, with a native Full access flag that takes effect after a
  restart and resume. Antigravity is available for Chats a person drives.
  Antigravity sub-agents and `/swarm` runs appear in the Chat's sub-agent lane
  with their steps, reasoning, messages, and models (without per-sub-agent
  Stop; see [ADR 0029](adr/0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md)).
  A Chat resumes through Antigravity's native history. If that history is
  unavailable during ordinary resume, ticketd shows a notice and starts an
  empty session. If a permission change required the restart, the queue
  stays paused and the person can explicitly choose **Start fresh**.
  See [ADR 0025](adr/0025-antigravity-uses-acp-for-person-driven-chats.md).
- **Conversation.** The UI streams responses, tool activity, native approval requests,
  and questions. Observed activity is Idle, Working, Waiting for you, Interrupted, or
  Failed; a finished turn is not evidence that the task succeeded. Sending during a
  turn steers it where the harness supports steering. If a permission change is
  pending, the follow-up waits in the queue so it can use the chosen permissions
  on the next turn. Harnesses without steering also queue follow-ups. Edit, reorder
  or remove queued messages before they are sent. Stop pauses the queue and
  requests interruption without claiming every tool stopped.
- **Chat attachments.** Drop files onto the Main Chat pane, paste a screenshot or
  files copied in the system file manager, or choose multiple files with
  **Attach files**. The composer shows removable file and image previews and can
  send attachments with or without text. Chat captures the bytes when a file is
  added and supplies native images or readable file copies to the selected harness
  within its permissions. Queueing, editing, and resending keep the text
  and files together. While a queued message is being edited, its original text and
  files stay saved in the queue and can be reopened after restarting ticketd. Saving
  the edited message replaces the original. Sent files can be saved from Chat history.
- **Chat details and sub-agents.** The right sidebar keeps the Agents tree above
  Files & Attachments, Plan and Context. Open it from the header, or let it open
  when sub-agents start. In a compact pane it opens as a drawer. The tree follows
  every reported level of delegation. Filter it by **All**, **Live** or **Attention**,
  expand a branch, or show earlier finished sub-agents. Use a transcript row, the
  tree or an ancestor breadcrumb to switch between sub-agent transcripts and
  Main Chat. An approval marks the asking sub-agent, any collapsed ancestor, the
  closed sidebar toggle and the Chat row. The selected sub-agent's footer shows
  its status, any approval and Stop where available. Other sub-agent transcripts
  offer **Review** to jump to the request. Reported model, usage and file changes
  appear beside its depth, duration and steps.
- **Direct sub-agent input.** A Codex child thread can take **Steer** while it is
  working or **Send** when idle if that thread confirms direct input support. The
  message appears in the child's transcript and leaves the Main Chat queue alone.
  The Chat stays Working during the child's turn. A refused send leaves the draft
  with the error in that view. Claude Code and Antigravity child transcripts have
  a status footer for inspection. Antigravity reports limited child activity. Its
  Stop control is in Main Chat and stops the whole Chat.
- **Background tasks.** Shell commands, monitors, backgrounded tool calls and
  workflows a harness leaves running appear in the sidebar's **Activity** tree
  (All, Live or Tasks), under Main Chat or the sub-agent that started them, before
  that agent's own sub-agents. A task is one line with its kind, title, and clock or
  outcome. The tree shows when the Chat has any sub-agent or task. Running tasks come
  first, then the latest five finished, with Show earlier. Click a task, a tray
  row or the **Background** badge on the Step that launched it to open its log in a
  tab: live output, the command, its state, and **Stop task**. Claude Code's log is
  read from the task's output file, and says so. With the sidebar closed or narrow, a
  tray pill counts what is running ("2 shells · 1 monitor") and opens the same actions.
- **Monitoring.** When a turn ends cleanly while shell commands, tool calls or
  workflows still run, the Chat reads **Monitoring** instead of Done, and Done comes
  when they finish. You can keep sending, steering and queueing. Monitors and
  long-running tasks do not hold it. A failed or stopped turn is shown as failed or
  stopped. A task that fails does not fail the Chat; Done notes "1 background task
  failed". The Chats list also shows Monitoring Chats under Working.
- **Stopping tasks.** Stop on a task works with Claude Code and Codex. Antigravity
  cannot stop one task, so its rows say so and only Stop on the Chat ends them.
  Stop on the Chat stops the turn, sub-agents and tasks, and stopping a sub-agent
  stops its tasks. Archiving leaves tasks running; moving a Chat to Trash or
  quitting stops them. When an Automation step ends, its leftover tasks are
  stopped. Finished tasks stay in the Chat's history.
- **Contact lost.** A task still running when ticketd quit shows **Contact lost**.
  Your next message tells the harness in a short note, shown under the message.
- **Files in the conversation.** Supported user images, workspace attachment
  images and local images in agent replies appear inline. Local Markdown images
  must resolve to a supported image inside the Chat folder and fit the size limit.
  Other supported attachments appear as cards. Open images, HTML, PDFs, SVGs, or
  text in a file tab. Workspace HTML Attachments and ZIPs with browser-ready
  HTML use the interactive Attachment viewer. External HTTPS and mailto links
  ask for confirmation. HTML attached directly to a Chat message opens as a
  static preview. A changed file opens a unified diff from the turn's change
  summary, edit step or Chat details. **Open externally** is available there.
  Long command output offers **Wrap** and **Open in tab**. The file tab bar hides
  when the last tab closes. Each Chat remembers its open tabs across navigation
  until ticketd restarts.
- **Find in Chat.** Use Cmd+F (Ctrl+F on Windows and Linux) or the header button to
  search the loaded messages, progress notes and steps in the selected transcript.
  Enter and Shift+Enter cycle through highlighted matches. The Main Chat's Turn
  Outline jumps to turns and sub-agent delegations when there is room and more
  than one turn is loaded.
- **Earlier messages.** As you scroll near the top of a Chat, earlier messages
  load automatically and the message you're reading stays in place. If a page
  fails to load, the transcript offers Retry.
- **Working turns.** A turn's progress notes (what the harness says while it
  works) stay in the transcript as lines of its story, and the steps between two
  notes fold into one row each, such as "Read 6 files and ran 3 commands", with
  "· 1 failed" when a step failed. A stretch already done when the Chat opens
  starts folded. The stretch in progress stays open, and one that finishes while
  someone is looking at it folds only after it has left the view, so nothing above
  the newest line moves. What the person opens or closes stays that way for the
  session. When the turn ends its work line folds the notes and stretches together;
  opened, it shows the notes and stretch rows, and a stretch opens to its steps. A
  harness that writes no notes has one stretch per turn, shown as its one stretch
  row, which opens to its steps.
- **Steps.** Each tool call reads as one line in the words of what it did. When Claude
  Code describes a command, the row reads that description and opens to the exact
  command and its output; any other command reads as its first line, muted and cut to
  one line. Paths show their folder muted before the file name, and a long path is cut
  from its start, never its name. A run of reads and searches is one row, "Explored 6
  files · 2 searches". The Chat host reads the description from the stored tool input
  each time the view is built, so existing Chats read this way with no migration
  ([ADR 0022](adr/0022-harnesses-plug-into-ticketds-chat-vocabulary.md)).
- **Lifetime.** Execution belongs to the desktop backend, not the view: navigating away
  keeps work running, and explicit Quit stops it. One ranked status per Chat drives
  the list, sidebar count, app-icon count, and system notifications, which can be
  muted. Settings › Attention holds the one system permission for every
  notification (due reminders and Chats): ticketd asks once, never again, and shows
  Allowed, Allow notifications or Blocked where the system reports it.
- **Durable results.** The records, not the transcript, are the shared context. Agents
  read linked records and write progress back through the CLI as ordinary Activities,
  Documents, evidence, and status changes under native permission rules. Messages never
  become Activities or Documents automatically; Save as Document is offered.
- **Retention and recovery.** History and queued input are saved automatically.
  While the Workspace is temporarily busy, an active Chat still shows its progress
  and responds to Stop. Queued turns wait for the preceding history to save.
  If ticketd exits while a save is pending, the desktop recovers accepted history
  on startup. Live text can be ahead of its most recent saved checkpoint.
  Long Chats open on recent history. Load earlier messages at the top of the
  transcript reveals older saved messages and work. Archive
  hides a Chat while work continues; trash stops work and is recoverable. Complete
  Workspace backups preserve Chat records and the captured files on queued and sent
  messages. Harness credentials and native resume files stay with the harness.
  Uncertain deliveries are never resent automatically.

### Automations

Automations appear in the workspace sidebar and in Settings › Automations
([ADR 0012](adr/0012-automations-on-a-workspace-event-log.md)). An **Automation**
is a Workspace record with one trigger, conditions that must all pass, and a
flow of steps that can branch.

- **Triggers.** A ticket is created or updated, changes status, gains or loses a tag,
  or receives an authored update; or the Automation runs on a schedule or by hand.
  Triggers read a persisted, device-local Workspace event log, and changes that
  arrived through Workspace sync start nothing.
- **Steps.** Change ticket (set status, add or remove a tag, post an update), Notify
  me, If, and steps that run an **Automation agent**: a named definition of harness,
  model, instructions, allowed tools, and turn and time limits, run in its own Chat.
- **Runs.** A run records its event, steps, outcome, and each agent step's Chat. Agent
  steps run with `TICKETD_CHAT_ID` and follow the same autonomous linking rules as
  interactive Chats, automatically linking qualifying follow-up tickets and Plans
  created or updated during the run. Runs
  are local to the device that ran them, and an Automation is switched on or off per
  device. Runs go two at once; there is no setting for it. Scheduled Automations run
  only while ticketd is running, so Settings › Automations offers "Start ticketd when
  you sign in" and says how many scheduled Automations depend on it.
