# ticketd

ticketd organizes workable outcomes and their supporting context.

## Language

### Workspace & persistence

**Workspace**: The local boundary containing tickets, Documents, Activities, Projects, Plans, Files, Artifacts, Chats, Automations, and their shared tag vocabulary.

**Format version**: The compatibility boundary for the Workspace database. A backup also needs a ticketd build that recognizes all of its applied migrations. _Avoid_: schema version.

**Ticket reference**: A workspace-unique, immutable ticket label (`T-` + 2-letter creating device code + counter, e.g. `T-KQ43`). The ticket's internal UUID, not the reference, is its identity.

**Device code**: Two uppercase letters identifying one Workspace installation in issued Ticket references, preventing collisions across synced desktops. Restored or conflicting installations take a fresh code ([ADR 0011](docs/adr/0011-markdown-file-sync-through-google-drive.md#identity)).

**Restore point**: A verified local desktop copy of the Workspace saved daily on first open or via Back up now (last 7 kept, plus labeled pre-restore/pre-upgrade safety copies). Shares local file contents on this computer; distinct from a portable `ticketd backup` file and from a Version. _Avoid_: snapshot, auto-backup.

**Version**: An earlier local state of one ticket or Document (title, body, status, trash) kept for 30 days on edits or incoming sync. Restoring a Version is an ordinary edit.

**Workspace sync**: Synchronizing one person's Workspace across desktops through their own Google Drive folder or versioned S3 bucket (via AWS CLI profile, no AWS secret stored by ticketd), using one readable Markdown file per synced record. Distinct from external ticket-source sync; never publishes to trackers. _Avoid_: cloud sync, backup.

**Last-synced copy**: A device's baseline copy of a synced record from its last sync, used for three-way field comparison and retained while disconnected.

**Needs review**: The state of a synced record whose same field (or same scoped tag group) changed on two devices. Keeps the local value until resolved; disjoint fields and ordinary tag sets merge automatically.

### Tickets, Projects, Plans, and relationships

**Ticket**: A unit of work describing an intended outcome, optionally linked to one Project and one Plan. A parent ticket keeps its own outcome rather than acting only as a container. _Avoid_: issue, task.

**Ticket type**: What kind of work a ticket is, such as Bug or Feature. A ticket has one type or none. The type chooses the ticket's **Workflow**, the fields it shows, its **Starting description** and what Agents read about it. Types belong to the Workspace. _Avoid_: issue type, category, Type tag.

**Starting description**: The text a **Ticket type** puts into the empty description of a new ticket. _Avoid_: ticket template, form.

**Template**: A portable file of setup choices for one kind of work. A person previews it, then adds a copy to the Workspace or a Project. Existing definitions keep their names and settings. Undo is available while the added parts are unused and unchanged.

**Open Ticket**: The Ticket currently shown in the detail pane; says nothing about its status or external issue state.

**Workflow**: A named set of statuses, with a start for new tickets. **Everyday** is the Workspace's original set. A **Ticket type** can choose another Workflow. A Project that keeps its own or built-in statuses uses those first. _Avoid_: process, Automation.

**Step**: A named place in a **Workflow**. It is a ticket's **Ticket status** while the ticket is there. _Avoid_: stage, column.

**Ticket status**: The name a ticket shows for its status kind. A Workflow or Project can supply that name. Otherwise the ticket shows the built-in name. Status changes never cascade automatically to related tickets.

**Outcome**: A named result of a workflow step and the place it leads to. A result belongs to one **Visit**. A Workflow Chat reports one outcome with an update when it finishes.

**Check**: An Agent's look at work it did not do, at a **Step** with one **Outcome** to your review or an end and one back. It counts for the versions linked on the ticket when the Agent looked. A check is not an acceptance. _Avoid_: Agent review, approval.

**Visit**: One stay of a ticket at a workflow step, from arrival until it leaves. Moving between steps of the same **Status kind** starts a new visit.

**Needs info**: A shared status of kind `Todo` where a ticket waits for one answer. A ticket there has no **Ready** or **Blocked** indicator. An answer returns it to the step that asked, or to the workflow's start if that step is gone.

**Status kind**: One of `Todo`, `In progress`, `In review`, `Done`, `Canceled`, or `Duplicate`. Ready, Blocked, Plan progress, review requests and source closure read the kind. _Avoid_: category, state.

**Workspace status**: A named, colored status shared by tickets without a Project and Projects that use the Workspace workflow. Each has one status kind other than `Duplicate`.

**Project status**: A named, colored status that a Project owns, with one status kind other than `Duplicate`.

**Project status source**: The workflow a Project uses. It can follow the Workspace, use its own statuses or keep the built-in kinds. Before an explicit choice, a Project keeps any private statuses it already has and otherwise follows the Workspace.

**Field**: A named, typed piece of information the Workspace or a Project adds to tickets. Types include text, number, date, link, checkbox, single choice and multiple choice. An **option** is one choice of a choice field, with a name and a color. A **field value** belongs to a ticket and stays when the ticket's type or Project changes. _Avoid_: property, custom column.

**Workspace field**: A field available across the Workspace, including on tickets without a Project. Making a Project field a Workspace field keeps its identity, options and values.

**Field placement**: Where a field appears, whether it shows on cards and which **Ticket types** ask for it. A Project can change each setting independently or leave a Workspace field out while keeping its saved values.

**Default status**: The status a ticket gets when something names only its kind, drawn from the ticket's current workflow.

**In review**: Implementation is finished and awaiting review; remains an unresolved blocker for dependent tickets.

**Ask for a change** describes returning a ticket from `In review` to `In progress` with a saved update explaining why. The desktop queues the update for the credited Chat when it can reach it.

**Done**: Work is complete with no further review required.

**Canceled**: Work will not continue; does not satisfy dependent prerequisites.

**Duplicate ticket**: A `Duplicate` ticket recognized as describing the same outcome as one **Canonical ticket** (the direct target of the duplicate link, not itself a duplicate).

**Parent ticket / Subticket**: One level of work breakdown. Subtickets have independent Project, Plan, and ownership links; completing all subtickets does not complete the parent.

**Blocking dependency**: A directed link requiring one ticket to be `Done` before another is `Ready`. `Canceled` and `Duplicate` blockers remain unresolved until removed; readiness guides selection without blocking work.

**Ready / Blocked**: Derived states for non-trashed `Todo` tickets outside **Needs info**, with zero (`Ready`) or one-or-more (`Blocked`) unresolved blocking dependencies.

**Related tickets**: Tickets linked by shared context without implying hierarchy or blocking.

**Discovery relationship**: A directed link recording that one ticket was discovered while working on another; does not affect readiness.

**Ticket backlink**: An incoming reference from another ticket's description, Activity, or Document, with surrounding passage (never self-referential).

**Trashed ticket / Restoration**: Soft-removed ticket hidden from ordinary lists while keeping relationships intact; permanent deletion is unsupported. Must be restored before editing (except visible tickets detaching links, following, or reminders).

**Checklist item**: A Markdown checkbox inside a ticket body; has no independent status and never blocks `Done`.

**Project**: A repository associated with tickets, keeping stable identity across moves/renames and multiple local checkouts. _Avoid_: work grouping.

**Archived Project**: A Project set aside from active navigation that keeps its identity, links, and restorable state.

**Project remote**: A Project's unique hosted repository identifier (`host/owner/name`, case-insensitive). _Avoid_: origin, git link.

**Project context**: The Project selected for one UI or CLI interaction (explicit selection overrides registered-checkout inference; unlinked displays as "No project").

**Managed worktree**: A local record and linked Git checkout that ticketd creates for a Project. It belongs to a Chat, Ticket, Plan or delegated Agent. The record keeps its branch and path after the checkout folder goes, so the owner can use the same folder again.

**Plan**: A named, optional grouping of tickets pursuing a shared objective across Projects (at most one Plan per ticket). Progress is non-trashed status counts, parents and subtickets equally. _Avoid_: work, initiative.

**Archived Plan**: A Plan hidden from active views that can be reactivated; member tickets remain searchable and editable.

**Plan review**: How a person reviews the tickets of a Plan: ticket by ticket, or once at the end. _Avoid_: review policy, approval mode.

**Plan report**: The result of a Plan that is reviewed once, written when no ticket is open. Accepting it records a decision for that version. It changes no ticket and merges nothing. A **request** for a change is the person's answer to it: work in the Plan that the next report answers first.

**Zero mixing**: The invariant that Plan-owned records (Plan updates, evidence, direct files, Plan events) and ticket-owned records are never merged, counted together, or used as fallbacks for each other.

**Tag**: A label from the shared Workspace vocabulary (name, color, icon, description) classifying tickets, Documents, Files, Artifacts and notes independently of other relationships.

**Tag group**: A named set of tags (at most one group per tag) enforcing zero-or-one selection on its scoped collections (e.g. `Type` on Tickets) while remaining freely assignable elsewhere.

**Followed ticket**: A ticket a person follows to receive updates in their Inbox.

**Inbox review / Review cycle**: A request created when work outside the desktop moves a ticket into a status of kind `In review`. A move between statuses of that kind keeps the same cycle. Undo restores its original cycle, a new submission starts another, and dismissal or deferral applies to one cycle. Reviews from the same Plan share one row in the Inbox. After seven days a review moves into the closed older-reviews group.

**Ticket reminder**: A scheduled prompt bringing a ticket back to attention independently of status or readiness.

### Context, Activities, Documents, Files and Artifacts

**Activity**: An automatic event or authored update attached to one ticket or one Plan. Authored Activities (called **updates** in the UI) have a required brief, optional supporting details Document, and optional Editing agent attribution; automatic events are immutable. Never say "note" in the UI.

**Plan update**: An authored Activity on a Plan (`activity add --plan <ID>`) for run-level progress; never mixes with member tickets or creates Inbox entries.

**Automatic Plan event**: One of seven immutable Plan-level events (rename, purpose change, spec set/cleared, archive/reactivate, Plan evidence added/removed, how the Plan is reviewed, its result accepted).

**Ticket history**: Immutable automatic log of ticket status, relationship, Project/Plan, and trash changes (not body revision history).

**Editing agent**: Descriptive attribution naming the agent behind a write when supplied; not verified identity or permission.

**Document**: Reusable Markdown context with stable identity, optional title, optional author-written **Document summary** (one plain-text line, never auto-generated), and recoverable trash state. Linkable from multiple tickets, Plans, and Documents without duplication.

**Activity details**: A Document created as supporting detail for an authored Activity; initially hidden from ordinary Documents browsing until explicitly kept, designated as a Plan spec, or orphaned by Activity deletion.

**Agent guide**: A Document that says how Agents work in this Workspace. For its new Chats, including those an Automation starts, each Project can use the Workspace default, choose a saved guide, or choose No guide.

**Instructions**: Per-topic Documents (`tickets`, `updates`, `documents`, `files`, `evidence`, `plans`, `whiteboards`) that agents read before that work. The person's request comes first, then Project topic instructions, Workspace instructions when included, and the Agent guide.

**Project topic instructions**: Instructions scoped to a Project, one Document per topic (kept for an Archived Project too). Add to Workspace (`append`) places Project guidance after the Workspace's; Replace Workspace (`replace`) uses the Project's alone.

**Current work**: Default Documents view grouping ordinary Documents by Active Plan or open non-trashed ticket (Plan spec first, then newest). The **Instructions** group follows and holds Agent guides, Workspace topics and active Project topic instructions; **Finished work** (which also holds archived Projects' topics) and **No Plan or ticket** load on demand.

**Implementation evidence**: Named proof of work or verification (PR, commit, branch, worktree, verification output) attached to one ticket or one Plan, subject to Zero mixing.

**Linked pull request**: A hosted PR attached as a ticket's Implementation evidence (watched on-device); a PR recorded on a Plan is a static row and is not watched.

**File** means a stored item or external reference with a stable identity, display name, original filename and metadata. A managed File keeps that identity across revisions, and each direct link belongs to one **Ticket** or **Plan** under **Zero mixing**.

**Files** is the storage layer for individual files and their revisions. **Artifacts** is the library of deliverables built from those files.

**Artifact** is a deliverable in a **Workspace** with one identity and a history of handoffs. Separate alternatives have distinct identities even when their files share a name.

**Artifact version** is one complete handoff of an **Artifact**. It fixes the set of member **Files**, each member's contents and role, and the choice of primary preview. A pin identifies the version someone reviewed even after a later handoff becomes current.

**Artifact attempt** is a version being handed over part by part on one desktop: a **Design** screen by screen. It is writing, unfinished or finished, and it is never an **Artifact version** until it is finished.

**Design page**, **section** and **note** order a large **Design** on its canvas. A page holds part of the screens, a section is a titled group of screens in reading order, and a note is short plain text beside them. All three are part of an **Artifact version**.

**New Design** is a person asking a Chat for a **Design** that does not exist yet. Until the first save it is an **Artifact attempt** without an Artifact, shown on the Chat's tab "New Design" once a screen was handed over.

**Working copy** is the files of a **Design** attempt as ordinary files in one Chat's Agent scratchpad. ticketd saves what changes there into the attempt; the folder itself keeps nothing.

**Edit by hand** is one small change a person makes to a **Design** on its canvas: moving a screen, writing a section title or a note, fixing a few words on a screen, or turning a **control**. The edits wait as one draft on this computer, on the **Artifact version** they started from, until the person saves them as a version. A newer version gets them put on top of it rather than losing them.

**Control** is a value of a **Design** screen that an Agent offers for a person to turn, such as a height or a fill. It changes one style value of the screen's page, and the change is an **edit by hand**.

**Design picture** is a still picture of one screen of one **Artifact version**, taken on this computer and kept there as a cache. It stands in wherever the screen is not running. An Agent can ask for pictures of screens into its scratchpad, with the faults ticketd found on them.

**Version note** is one optional line saved with an **Artifact version**, saying what it changes. It never changes.

**Archived Artifact**: An **Artifact** set aside from the library's ordinary views and from Agent lookup. It keeps its history, links and marks, and can be reactivated.

**Favorite**: The person's own mark on an **Artifact**, kept on their computers. It says nothing about approval.

**Artifact reference** is a link from a Ticket, Plan, Document, Activity or evidence item to an **Artifact**. It either follows the current **Artifact version** or pins one. It belongs only to the record that made it.

**Artifact acceptance** is a record that a person or Agent accepted one exact **Artifact version**, and when. It is optional, never moves to another version, and is separate from any tag. The desktop shows it as Approve and Approved.

**Artifact release** is a person's explicit decision to stop keeping the contents of one historical **Artifact version**. The version keeps its identity and reads as released. It is never automatic.

**Artifact grouping** is one confirmed batch that made **Artifacts** from older **Files** after a person reviewed the proposals. It is what undo reverses.

**Design question** is an Agent's question about a screen or a part of a **Design**, with up to three ready answers: the first entry of a **Discussion**, open until you answer or close it. The turn that asks does not wait. An answer goes to the Agent's Chat as a new message and may lead to a version; it never approves a command.

**Artifact revision request** is a person's explicit instruction in a discussion for one designated Agent to revise one **Artifact** from a particular **Artifact version**. An advice request leaves the decision to revise open. For a Design it needs no saved Agent: whoever answers the Chat that got it may save, and a **Send** carries several comments as one Chat message and one request. Words typed on the canvas with nothing waiting are an **Ask**: one comment that is sent at once and closes with the answer. Each comment gets its own reply, or shows the general answer. Only the live session of the Chat that got it can save the result, in the turn that got it or a turn that goes on with it.

**File home** is the first live owner of a **File** in this order — direct link, ticket description, update or details, then Document, with the earliest reference breaking ties. Trash, drafts and Undo confer no home, so a File with only these references is unused.

**Quarantined File / Purged File**: Reversible move of unused local file contents out of active storage (`Quarantined`, still occupies disk and included in backups) vs. explicitly confirmed permanent byte deletion (`Purged`, retaining identity/references as unavailable). Pending purge requires explicit retry.

**External file reference / Uploaded copy**: References to live provider files (e.g. Google Drive per-file authorized items) or files uploaded by ticketd to a chosen remote folder (Google Drive sync's `Uploads` folder). Detaching or canceling never deletes remote files.

**Recoverable draft**: Durable unpublished editor content whose file references protect files while closed; Undo states hold independent protection.

**Context graph / Workspace graph / Dependencies (graph)**: Bounded views of explicit relationships among tickets, Documents, and Plans (`Workspace graph` spans the Workspace or one Plan; `Dependencies` filters a ticket's item graph to `blocks`).

**Graph relationships**: Each relationship has one name on lines, legends, and filters, read from each end as follows:

| Kind       | Name            | From the source | From the target           |
| ---------- | --------------- | --------------- | ------------------------- |
| blocks     | blocks          | Blocks          | Blocked by                |
| subticket  | parent of       | Parent of       | Subticket of              |
| related    | related         | Related to      | Related to                |
| discovered | discovered      | Discovered      | Discovered from           |
| mention    | mentions        | Mentions        | Mentioned by              |
| attached   | attached        | Has attached    | Attached to               |
| activity   | update mentions | Update mentions | Mentioned in an update on |
| support    | update cites    | Update cites    | Cited in an update on     |
| membership | in Plan         | Contains        | In Plan                   |
| document   | document of     | Has document    | Document of               |
| spec       | spec of         | Has spec        | Spec of                   |

**Board**: A canvas that holds notes, under a name a person can change. **Scratchpad** is the one board every Workspace always has; it cannot be renamed or moved to Trash, and there is no second one.

**Note** (Whiteboards): A short piece of Markdown, with text or a picture, that lies on exactly one board. Not a Document or an Activity. A note takes ungrouped tags from the shared vocabulary; a `#` in its text is only text until the person picks a tag. A note an agent wrote or rewrote carries the Agent's name until a person writes its text again. Moving it to another board keeps its identity; its group and its connectors to notes left behind stay behind.

**Shared notes**: The notes a person put with a Chat message, kept as they were when it was saved. They stay on the device that holds the Chat. Selecting or filtering notes shares nothing.

**Note link**: The connection from a note to a ticket or Document made from it. The note keeps its text; the link stays through moves, Trash, sync and backup.

**Trash** (Whiteboards): Notes and named boards set aside to be restored, apart from the Trash for tickets. A board takes its notes with it. A note taken back by Undo is **withdrawn**, not in Trash.

**Group** (Whiteboards): Notes of one board held together under a name. They move as one; a note is in one group at most.

**Connector**: A line with an arrowhead from one note to another on the same board. It means nothing to ticketd beyond the two notes it joins.

### Ticket sources

**Ticket source**: The system owning a ticket's authoritative record — `ticketd` (**Locally owned ticket**) or an external tracker (**Externally owned ticket**).

**Ticket publication**: One-time outward transfer of a locally owned ticket to an external tracker, making the tracker authoritative while preserving ticketd identity.

**External ticket identity**: Stored provenance linking a ticket to an external record; retained even after ticketd takes ownership and does not by itself imply active sync.

**Source state category**: ticketd's typed interpretation of tracker states (`open`, `completed`, `not planned`, `duplicate`, `unknown`); only the three terminal categories imply a terminal ticket status.

**GitHub integration / GitHub Project login**: Built-in device-local GitHub Issues adapter using the user's `gh` CLI, with optional per-Project login selection per host.

**Ticket source extension / Source connection / Conformance suite**: Out-of-process program implementing ticketd's versioned source contract (`extension`), its device-local account/site config (`Source connection`), and shared contract verification tests (`Conformance suite`).

### Plugins

**Connector** (Plugins): An integration that gives Agents tools for a service and has its own device-local sign-in. Built-in Connectors come with ticketd.

**Plugin**: An integration in the Agent Plugins format that declares Connectors, a Ticket source, or both. A person can add it from a bundle or link a folder for development.

**Plugin bundle**: A single ZIP file (`.ticketd-plugin` or `.zip`) containing one Plugin. Once approved, the installed Plugin is independent of that file.

**Connector sign-in**: One checked connection per Connector on this computer. It can identify a service account or verify access to a hosted server. Its saved key or browser grant lives in the operating system keychain, or in memory for the current session on Linux without Secret Service.

**Item name**: What a Ticket source from a Plugin calls its items, such as "card" and "cards", set in `tickets.items`. Its page and list use it where they would say "issue".

**Plugin logo**: A PNG or SVG image a Plugin, or one of its servers, names as its own, with an optional one for dark mode. ticketd draws it only as an image wherever it names the Plugin, and a Connector without its own uses the Plugin's.

### Today

**Today** is the daily work list and the first Destination. Its day starts at 04:00 on the local computer. **Ready** and **In progress** are counted filters of All tickets.

A **to-do** is a dated or Later item on that list. It can contain the person's own words or point to an existing record.

**Day suggestion** is a proposal from Today’s helper to add a to-do or give work to an agent. It includes the helper, a reason and any proposed recipient. It belongs to one day on this computer.

**Planning Chat** holds the conversation for one Today day and one helper on this computer. It appears in Chats and is archived when the day is over and the Chat is idle.

**Planning turn** is a request in a Planning Chat. The person can write to change the list. A suggestion turn started by ticketd can offer suggestions and ask for clarification.

**Working now** shows active agent work on Today. One Chat has one row even when it covers several tickets. Work on another computer names the computer and uses the last activity ticketd knows about.

A **delegated answer** is a completed Chat turn from work given away on Today, or from a Chat that started its own ticket work. It waits on Today while the ticket or to-do is open. On another computer the list shows where the answer arrived.

**Past** shows days with completed work. **Upcoming** shows work scheduled for future Today days. **Later** holds to-dos without a day.

A **delegation** records who a to-do was given to, when they took it, and which computer holds their Chat.

A **tick** records completion of a to-do on a particular day.

**Not today** defers a request on Today until the next Today day. The same request remains in the Inbox. A new request has its own identity and can appear on Today immediately.

### Native Chats, Automations, and navigation

**Chat** is a standalone conversation with optional links to Projects, tickets, Documents and Plans. A Chat can span separate Harness sessions for different participants or a fresh session for the same participant. Each Turn keeps the Harness that ran it, also after the Chat moves to another.

**Handover** is one pending change of who does the work in a **Chat**, to another Agent or another **Harness**. People read **Hand off** or **Switch Harness**. The person sends it with a message for the destination, and sending is the approval. While it is pending the Chat is held: later messages wait in the Queue behind that one and nothing new reaches the Harness. A running Turn goes on to its end unless the person takes over now. The message then goes by itself once, unless something says it has to wait for the person, such as their own Stop. Once the new side accepts its first message it is responsible for the Chat: words that name nobody go to it, also after a guest answered in between. A plain Chat, one no Agent is responsible for, switches its Harness alone and stays plain; where an Agent works, the Harness is never switched without them. The same Agent can go on with another Harness than their profile names, in that Chat only (shown as “for this Chat only”), until somebody else becomes responsible. A **Discussion**'s Chat and an **Advice** Chat can be handed over too: an answer is published only under the name of the Agent who was asked, so another Agent's words stay in the Chat, while whoever takes over an Advice Chat answers the same question to the same **Lead**. The new side starts from what went with that message: a linked record left out then is not told to the Chat again until the person links or mentions it anew, and a later fresh session takes up no history from before it unless the person picks the messages.

**Held message** is a message still in the **Queue** for the side that had the Chat when a **Handover** was accepted, or one written for the new side of a **Handover** that ended without being accepted. It keeps whom it was for and is never sent by itself: the person sends, edits or removes it. A queued message goes out by itself; a held one never does, and it is not part of the conversation.

**Brief** is what the next **Agent** or **Harness** is told of a **Chat** at a **Handover**: quoted excerpts the person can read, edit or remove before anything is sent. It is background and grants no permission.

**Chat file** means a private snapshot supplied with a draft, queued or sent message in one **Chat**. A deliberate save creates a separate **Workspace** copy.

**Agent's scratchpad** means the folder in the computer's temporary area where the Harness of one Chat may write without asking. It is not the project, holds nothing that lasts, and is not **Scratchpad**, the Whiteboard board.

**Harness** means the installed program that owns sign-in, billing, settings and sessions. Some existing controls label the Harness “Agent”. Use Harness when distinguishing it from a saved profile.

**Model** means the AI model the Harness reports. It can receive credit for ticket writes without identifying a saved Agent.

**Agent** (also **saved Agent**) means a reusable personal identity with a stable ID, instructions and preferences. An Agent uses a Harness and can participate in different Chats. An ordinary Chat requires no saved Agent.

**Assigned Agent** is the saved **Agent** a Ticket names. Assigning starts no work by itself, and the choice stays, shown as unavailable, when that Agent is removed. **Start** is the separate action that opens a Chat for that Agent.

**Agent memory** is a fact or preference a person saves for one **Agent** in a single **Project** or across Projects. It belongs to that Agent across the person's synced desktops.

**Proposal** (shown as a **suggestion**) is a change to an Agent or an Automation that waits for the person. It changes nothing until accepted, and earlier settings can be restored on the desktop that changed them.

**Home Chat** is the Agent's ongoing personal conversation with its owner. Asking that Agent in a different conversation keeps Home history separate.

**Advice** is an answer one **Agent** asks of another on its allowed list while it is replying, one level deep, in a separate Chat. It informs the reply and is never published by itself.

**Adviser** is the Agent asked for **Advice**. It sees only the question and the source material the person approved, and cannot ask anyone else.

**Lead** is the Agent that asked for **Advice**, and stays responsible for the published reply. It is a role in that exchange, not the Harness's **Main agent**. After a handover, a **withheld** reply is an answer the Agent now responsible may not have; only the person can read it.

**Waiting comment** is a comment on a Design that was typed and not yet sent or added as a note. It belongs to this computer and this person; it has the ID its **Discussion** will have.

**Discussion** is a thread attached to a source record or a location in it. It can contain comments alone. After an invitation, one visible Chat can show replies from several Agents running in separate sessions.

**Main agent / Sub-agent**: The primary agent receiving Main Chat messages (`Main agent` — _Avoid_: parent, lead) vs. a sub-agent spawned by the harness under the same session/billing (`Sub-agent` — _Avoid_: subagent, helper, child, task, thread, worker), with its own transcript and direct input where confirmed.

**Background task**: Ongoing work launched by the main agent or a sub-agent after its launching Step (shell command, monitor, backgrounded tool, workflow, long-running process); inspectable in its own lane and stoppable alone where the harness allows. _Avoid_: daemon, job, worker, process.

**Turn / Step / Monitoring**: One harness run until completion/failure/stop (`Turn`, never opened/closed by sub-agents); one normalized action (`Step`); calm post-Turn state while finite background tasks finish (`Monitoring`, never blocks sending).

**Steer / Queue**: ticketd's ordered pending turns (`Queue`, pauseable), which is where a message sent during a running Turn goes by default, vs. an explicit choice to send it into the running Turn instead where the harness supports it (`Steer`).

**Progress note / Stretch / Turn report**: Mid-turn harness text before more work (`Progress note`), collapsed Steps between notes (`Stretch`), and optional harness-supplied reasoning/plan/changed-files summary (`Turn report`).

**Seen and unseen / Muted Chat / Needs you**: Per-Chat read cursor (`Seen and unseen`); silencing OS notifications/badges (`Muted Chat`); unresolved requests, failures, interrupted Chat turns, and unfinished Automation runs (`Needs you`). Reading clears the unread marker. Dealing with the request clears attention.

**Automation / Automation agent / Automation run**: Event- or schedule-triggered multi-step flow enabled per device (`Automation` — _Avoid_: workflow, rule), its reusable step runner definition (`Automation agent`), and one device-local execution record (`Automation run`). The Agent of a Workflow step works in a run of the same kind that belongs to the step.

**Workspace event**: Logged Workspace change (previous/current values and actor) that triggers Automations for local person or ticket-source changes (not incoming Workspace sync, or tickets moved by deleting a status, its Undo or changing its kind); distinct from Ticket history. An **Agent** at a **Step** can also start from one: a move made on this computer into a step that is switched on here.

**Destination / Place / Way back**: A sidebar entry (`Destination`), the session-scoped view state preserved when leaving it (`Place`), and the top-left control returning to the replaced Place by name (`Way back`).

**Main object**: The primary record open in the detail workspace (a Chat, ticket, or Plan) that owns its header (`⋯`, `Details`, `Tabs`) and scopes a set of right-hand tabs.

**Tabs panel**: The collapsible right-hand workspace panel toggled beside a Main object (`520px` default width, device-local width and per-object tab state never synced), holding preview and kept tabs—including one italic preview tab per Main object, and Chats beside a board—and folding the Chat list to its rail while open.

**Terminal**: An interactive login shell running in a PTY inside a Main object's Tabs panel, owned by that Chat, ticket, Plan, or board rather than by a harness Turn; distinct from a **Background task** (agent-launched work in a Chat). Keeps running while the Tabs panel is closed or the person navigates elsewhere, reopens as a fresh shell after app relaunch, and allows scoped read-only CLI inspection (`ticketd terminal list` / `read`) unless marked **Hidden from agents**.

**Browser**: An isolated OS-native child webview inside a Main object's Tabs panel on macOS and Windows, sharing one persistent device-local browsing store separate from ticketd's own webview and holding zero access to ticketd commands, files, or records; hidden on Linux, where web links open in the default system browser.
