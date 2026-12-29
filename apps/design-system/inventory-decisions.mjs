// Decisions that source analysis cannot infer. Component names and consumers
// come from the checkout; these entries explain their responsibilities and owners.
const groups = {
  actions: {
    button: [1, "Activate a labeled action with stable busy feedback."],
    "command-block": [2, "Present copyable commands and literal output."],
    "copy-button": [2, "Copy a named value and confirm the result."],
    "icon-button": [
      2,
      "Provide a named icon action with a compact hit target.",
    ],
    kbd: [1, "Show key names and combinations."],
    "path-text": [2, "Keep distinguishing path segments visible."],
    "reveal-button": [
      3,
      "Reveal an attachment or folder through the desktop file action.",
    ],
    "search-highlight": [
      1,
      "Mark the portion of a label matched by the query.",
    ],
    tooltip: [1, "Describe a focused or hovered control briefly."],
  },
  forms: {
    "choice-list": [
      2,
      "Manage keyboard and pointer selection in a choice list.",
    ],
    "choice-tiles": [
      2,
      "Explain an exclusive choice with a labeled visual option.",
    ],
    field: [2, "Bind a field label, hint, and error to its control."],
    input: [1, "Edit a single line of text."],
    label: [1, "Name an input programmatically and visually."],
    picker: [2, "Compose a searchable selection surface."],
    "search-input": [2, "Collect and clear a filter query."],
    "segmented-control": [2, "Switch views of the same material."],
    select: [2, "Choose one value through a trigger and pop-up list."],
    switch: [1, "Toggle an independent setting."],
    "tag-picker": [3, "Create or toggle tags in a tag group draft."],
    textarea: [1, "Edit multiline plain text."],
  },
  overlays: {
    "compact-popover": [2, "Inspect grouped work with a separate row action."],
    command: [2, "Provide a searchable keyboard command list."],
    "confirm-popover": [2, "Confirm a local consequence next to its trigger."],
    "context-menu": [2, "Group actions available from a context target."],
    "context-menu-target": [
      2,
      "Give context actions a keyboard and pointer entry point.",
    ],
    dialog: [2, "Manage modal presence, dismissal, and focus."],
    "dialog-shell": [
      2,
      "Arrange a modal heading, scrolling body, and action row.",
    ],
    "dropdown-menu": [2, "Expose a focused menu of named commands."],
    popover: [
      2,
      "Position an anchored surface and restore focus on dismissal.",
    ],
    "popover-footer": [
      2,
      "Arrange actions and status at the foot of a popover.",
    ],
    "record-link-menu": [3, "Expose actions for a linked record."],
    sheet: [2, "Present an edge-anchored overlay with focus and dismissal."],
  },
  layout: {
    card: [2, "Group content and actions on a bounded surface."],
    disclosure: [2, "Expand or collapse a named region."],
    "list-header": [2, "Arrange the title, filter, and actions for a list."],
    navigator: [2, "Compose navigation, list, and detail regions."],
    "page-header": [
      2,
      "Compose a page heading and actions, including ManagementPage.",
    ],
    resizable: [2, "Resize adjacent panels with keyboard or pointer input."],
    "section-header": [
      2,
      "Align the heading, summary, and action of a section.",
    ],
    separator: [1, "Separate neighboring regions or groups."],
    sidebar: [
      2,
      "Compose expandable navigation and preserve its compact form.",
    ],
    steps: [2, "Present the sequence and progress of a task."],
  },
  records: {
    "grouped-list": [2, "Organize navigable rows under labeled groups."],
    item: [2, "Align a list row's leading mark, copy, and actions."],
    pager: [2, "Expose navigable pages and the current page."],
    "record-link": [3, "Navigate to a record through its reference."],
    reference: [1, "Keep a record reference legible and intact."],
    "row-highlight": [1, "Mark the active or selected row."],
    time: [2, "Show a readable relative time and its exact value."],
    timeline: [2, "Connect chronological entries with a shared rail."],
  },
  status: {
    count: [1, "Display a stable, readable count."],
    motion: [1, "Apply shared motion policy and reduced-motion behavior."],
    "paper-wait": [
      1,
      "Illustrate a sustained first read beside its visible status.",
    ],
    "loading-rows": [
      2,
      "Hold a list's row heights while its data is still coming.",
    ],
    progress: [1, "Expose named progress with a readable value."],
    skeleton: [1, "Reserve space during an initial read."],
    "status-dot": [1, "Mark a status with a compact visual indicator."],
    "status-label": [2, "Pair a status mark with readable text."],
    waiting: [1, "Gate a busy region after the shared delay."],
  },
  feedback: {
    alert: [2, "Present a persistent notice with an optional remedy."],
    badge: [1, "Label a small piece of metadata."],
    "empty-state": [2, "Explain an empty list and offer a useful next action."],
    "failure-alert": [2, "Explain a failed operation and expose recovery."],
    "floating-prompt-card": [
      2,
      "Offer a background decision without taking focus.",
    ],
    "icon-tile": [1, "Frame a mark consistently in a compact tile."],
    "status-line": [2, "Show the outcome of an action with optional Undo."],
  },
  graphs: {
    "graph-kit": [2, "Compose a navigable graph and its selection controls."],
  },
  icons: {
    "desktop-icon": [
      1,
      "Resolve the approved desktop glyph registry and name rules.",
    ],
  },
};
export const sharedDecisions = new Map(
  Object.entries(groups).flatMap(([owner, controls]) =>
    Object.entries(controls).map(([name, [level, responsibility]]) => [
      name,
      { owner, level, responsibility },
    ]),
  ),
);

export const preferredExamples = {
  "desktop-icon": "components-icons--sizes-and-names",
  "paper-wait": "components-progress-and-status--waiting",
  "tag-picker": "product-components-tag-picker--tags",
  "features/attachments/AttachmentThumbnail.tsx":
    "product-examples-files--long-filename",
  "features/chats/HarnessMark.tsx": "product-examples-chats--waiting-for-input",
  "features/settings/layout/SettingsList.tsx":
    "product-examples-settings--create-group",
  "features/tickets/StatusIcon.tsx": "product-components-status--comparison",
  "features/tickets/TicketPicker.tsx":
    "product-components-ticket-picker--search",
};

export const runtimeEvidence = {
  "desktop-icon": {
    usage:
      "The Icons example exercises the registry in compact metadata, navigation, and a named standalone action. The desktop icon test checks the registry and standalone naming.",
    checks: [
      "apps/design-system/Icons.test.tsx",
      "apps/desktop/src/components/ui/desktop-icon.test.tsx",
    ],
    variants: [
      "size: 14, 16, 20 (default 16)",
      "decorative or named with label",
    ],
  },
  "paper-wait": {
    usage:
      "OpenTicket shows the paper figure during an uncached sustained read. The page that waits owns read timing, previous data, and announcements.",
    checks: [
      "apps/desktop/src/features/tickets/open-ticket/open-ticket.test.tsx",
    ],
    variants: [
      "one of six decorative figures",
      "animated or still with reduced motion",
    ],
  },
  "features/tickets/TicketPicker.tsx": {
    responsibility: "Search for Tickets by title or exact reference.",
    states: [
      "Empty prompt, delayed loading, no matches, and search failure",
      "Exact reference first, single selection or staged multi-selection",
    ],
    guidance:
      "Use RecordPicker for recent and mixed records or Documents, as in the Chat LinkPicker. ChoiceList owns keyboard selection, and useTicketSearch owns typed Ticket results. The caller decides when a selection writes.",
    usage:
      "LinkTicketDialog stages one related Ticket before saving. AddTicketsDialog stages several Tickets for a Plan. MarkDuplicateDialog chooses the Ticket to mark before opening duplicate review.",
    checks: [
      "apps/design-system/RecordPickers.test.tsx",
      "apps/desktop/src/features/tickets/list-writes.test.tsx",
    ],
  },
  "features/tickets/StatusIcon.tsx": {
    responsibility: "Display a Ticket status as a semantic glyph.",
    states: [
      "All Ticket statuses, including distinct Canceled and Duplicate glyphs",
      "Accessible status name or decorative glyph beside text",
    ],
    guidance:
      "Use PlanRing or PlanSplitBar for progress across Tickets and StatusDot for a generic status marker. Leave interaction on the containing row or control.",
    usage:
      "TicketList names the status on its row. TicketPicker uses a decorative glyph alongside the rest of the option. Both use the glyphs in status-icons.tsx.",
    checks: ["apps/desktop/src/features/tickets/TicketList.test.tsx"],
  },
  "features/settings/layout/SettingsList.tsx": {
    responsibility: "Arrange Settings rows, controls, and an optional footer.",
    states: [
      "Centered, top-aligned, stacked, or compact rows",
      "Named drill-in opener and optional recessed footer",
    ],
    guidance:
      "Use GroupedList for browsable results or Field for input validation. Compose SettingsRow with a named opener when a row drills in. Independent trailing controls keep their own keyboard stops.",
    usage:
      "TagsPage groups the tag vocabulary and exposes a loading list. TerminalPage uses SettingsList for preferences. The Settings example demonstrates the TagsPage layout.",
    checks: ["apps/design-system/FilesSettings.test.tsx"],
  },
  "features/chats/HarnessMark.tsx": {
    responsibility: "Identify the Chat or Agent harness by its provider mark.",
    states: [
      "Known mark, dimmed unavailable mark, and terminal fallback for an unknown harness",
      "Named when standalone or decorative beside the harness name",
    ],
    guidance:
      "Use the harness catalog to resolve the mark and place it once per Chat surface. Use DesktopIcon for an ordinary UI glyph and a separate status indicator for activity.",
    usage:
      "RightChatSidebar identifies the selected harness. AgentsPage identifies harnesses in Settings and dims unavailable entries. The Chats example shows the mark beside the harness name.",
    checks: ["apps/design-system/InboxChat.test.tsx"],
  },
  "features/attachments/AttachmentThumbnail.tsx": {
    responsibility: "Preview an attached File or show its file-family glyph.",
    states: [
      "File-family fallback, nearby image still, and PDF still in larger previews",
      "Decorative thumbnail with separate filename and action",
    ],
    guidance:
      "Use FileIcon when only the file family matters. Use AttachmentPreview to read or play a File. Keep the accessible filename and actions on the host row or card.",
    usage:
      "AttachmentListRows previews Files in the library, as seen in Long Filename. TicketAttachments uses thumbnails on Ticket attachment cards.",
    checks: ["apps/design-system/FilesSettings.test.tsx"],
  },
  "tag-picker": {
    states: [
      "Case-insensitive reuse, toggle existing tags, and create a new draft tag",
      "Keyboard selection, Escape, and return to the trigger",
    ],
    guidance:
      "Use LibraryTagFilterMenu to narrow Documents or Files and SavedItemTagPicker to change tags on a saved record. Use ChoiceList for a fixed set of generic choices.",
    usage:
      "TicketTagGroupEditDialog is the single production consumer. It stages the group vocabulary for the enclosing review and save. Keep that draft behavior separate from library filters and saved record edits.",
    checks: ["apps/desktop/src/features/settings/pages/TagsPage.test.tsx"],
  },
  "features/tags/SavedItemTagPicker.tsx": {
    responsibility: "Persist tags on a saved Document or File.",
    states: [
      "Toggle an independent tag, replace or clear one scoped group value",
      "Saving, retryable failure, and refreshed selection after conflict",
    ],
    guidance:
      "Use TagPicker for the tag group draft, or LibraryTagFilterMenu to restrict the browse results without a record write. Keep the filter in the library and the write with the opened record.",
    usage:
      "DocumentEditor edits the current Document. PreviewTags edits the saved File from File Details. Each owner refreshes saved data after a write. A conflict asks for a new choice from the refreshed values.",
    exampleGap:
      "No approved example demonstrates a saved tag write and failure. Follow the Document editor and File Details checks for persistence and the picker check for recovery.",
    checks: [
      "apps/desktop/src/features/documents/DocumentEditor.test.tsx",
      "apps/desktop/src/features/attachments/AttachmentTags.test.tsx",
    ],
  },
};

// Reviewed roles where folder placement alone does not determine the level.
export const layoutModules = new Set([
  "app/App.tsx",
  "app/WorkspaceBand.tsx",
  "features/attachments/ViewBar.tsx",
  "features/chats/ChatOutlineRail.tsx",
  "features/chats/ChatTabsPanel.tsx",
  "features/chats/ChatTicketPane.tsx",
  "features/chats/RightChatSidebar.tsx",
  "features/documents/DocumentRail.tsx",
  "features/settings/layout/SettingsDrillIn.tsx",
  "features/settings/layout/SettingsList.tsx",
  "features/settings/layout/SettingsPage.tsx",
  "features/settings/layout/SettingsSection.tsx",
  "features/plans/PlanDetailsSidebar.tsx",
  "features/plans/PlanTicketsRail.tsx",
  "features/plans/record/PlanRecordColumn.tsx",
  "features/settings/SettingsNav.tsx",
  "features/tabs/MainObjectTabsPanel.tsx",
  "features/tabs/MainObjectWorkspace.tsx",
  "features/tabs/TabsPanel.tsx",
  "features/tickets/TicketDetailPane.tsx",
  "features/tickets/TicketDetails.tsx",
  "features/tickets/TicketListPane.tsx",
  "features/tickets/TicketOutline.tsx",
]);
export const screenModules = new Set([
  "features/attachments/AttachmentLibrary.tsx",
  "features/attachments/AttachmentPreview.tsx",
  "features/automations/AutomationEditor.tsx",
  "features/automations/AutomationsView.tsx",
  "features/automations/RunView.tsx",
  "features/chats/ChatDetail.tsx",
  "features/chats/ChatsView.tsx",
  "features/chats/NewChat.tsx",
  "features/documents/ContextGraph.tsx",
  "features/documents/DocumentEditor.tsx",
  "features/documents/Documents.tsx",
  "features/documents/WorkspaceGraph.tsx",
  "features/plans/PlanFlow.tsx",
  "features/plans/PlanList.tsx",
  "features/plans/PlanOverview.tsx",
  "features/projects/Projects.tsx",
  "features/quick-capture/QuickCaptureApp.tsx",
  "features/settings/SettingsView.tsx",
  "features/tabs/browser/ScratchBrowserApp.tsx",
  "features/tickets/FirstRunGuide.tsx",
  "features/tickets/Inbox.tsx",
  "features/tickets/TicketPage.tsx",
  "features/tickets/TicketWorkspaceView.tsx",
  "lib/recovery-screen.tsx",
  "lib/upgrade-screen.tsx",
]);
export const supportModules = new Set([
  "app/lazy-view.tsx",
  "app/PageZoomStatus.tsx",
  "features/attachments/use-markdown-export.tsx",
  "features/automations/flow-cards.tsx",
  "features/automations/use-taken-over-line.tsx",
  "features/backups/RestorePointsProvider.tsx",
  "features/chats/ChatProvider.tsx",
  "features/chats/SubAgentHeaderContext.tsx",
  "features/chats/use-chat-actions.tsx",
  "features/documents/search-match.tsx",
  "features/settings/agents.tsx",
  "features/settings/settings-state.tsx",
  "features/settings/sources/use-add-custom-source.tsx",
  "features/sync-status/AgentSyncRows.tsx",
  "features/sync-status/BackupsSyncRow.tsx",
  "features/sync-status/SourceSyncRows.tsx",
  "features/sync-status/WorkspaceSyncRow.tsx",
  "features/sync/SyncStatusProvider.tsx",
  "features/tabs/browser/AppWebLinkProvider.tsx",
  "features/tabs/browser/ScratchMoveHost.tsx",
  "features/tabs/MainObjectTabsProvider.tsx",
  "features/tabs/owner-tabs-runtime.tsx",
  "features/tabs/record-tab-extension.tsx",
  "features/tickets/inbox-attention.tsx",
  "features/tickets/inbox-triage-context.tsx",
  "features/tickets/InboxTriageProvider.tsx",
  "features/tickets/reminder-presets.tsx",
  "features/tickets/source-activity.tsx",
  "features/tickets/status-icons.tsx",
  "features/tickets/use-attachment-items.tsx",
  "features/updates/UpdatesProvider.tsx",
  "lib/draft-recovery.tsx",
  "lib/workspace-reads/Visibility.tsx",
  "lib/workspace-reads/WorkspaceReads.tsx",
  "main.tsx",
]);

// Desktop 70 handoff groups can share existing production primitives and examples.
export const handoff = [
  [
    "actions",
    "Buttons & shortcuts",
    "button",
    "scenario-patterns-records--create",
  ],
  [
    "fields",
    "Fields & editing",
    "field",
    "components-fields-and-validation--validation",
  ],
  [
    "choices",
    "Choices & switches",
    "choice-tiles",
    "components-selection--preferences",
  ],
  [
    "pickers",
    "Pickers & selection",
    "picker features/tickets/TicketPicker.tsx",
    "product-components-ticket-picker--search",
  ],
  [
    "tags",
    "Tags & references",
    "tag-picker record-link",
    "product-components-tag-picker--tags",
  ],
  [
    "indicators",
    "Status, counts & progress",
    "status-label progress",
    "components-progress-and-status--completion",
  ],
  [
    "menus",
    "Menus & tooltips",
    "dropdown-menu tooltip",
    "components-overlays-dropdownmenu--actions",
  ],
  [
    "popovers",
    "Property edits & popovers",
    "picker popover",
    "interaction-patterns-record-settings--inline",
  ],
  [
    "overlays",
    "Dialogs & sheets",
    "dialog-shell sheet",
    "components-overlays-dialogshell--confirmation",
  ],
  [
    "feedback",
    "Notices & recovery",
    "failure-alert status-line",
    "components-failures-and-alerts--load-failure",
  ],
  [
    "empty",
    "Loading & empty states",
    "paper-wait empty-state",
    "components-progress-and-status--waiting",
  ],
  [
    "motion",
    "Motion & reduced motion",
    "motion",
    "components-motion--disclosure",
  ],
  [
    "navigation",
    "Sidebar & headers",
    "sidebar components/layout/WorkspaceSidebar.tsx",
    "layout-patterns-navigation--application-shell",
  ],
  [
    "panes",
    "Panes & Details",
    "resizable",
    "layout-patterns-navigation--list-and-detail",
  ],
  [
    "filters",
    "Search & filters",
    "search-input",
    "product-examples-tickets--filtered-list",
  ],
  [
    "rows",
    "Lists, Inbox & selection",
    "grouped-list features/tickets/TicketList.tsx",
    "product-components-ticket-rows--list",
  ],
  [
    "cards",
    "Board & ticket cards",
    "card features/tickets/TicketBoard.tsx",
    "layout-patterns-board--rearrange",
  ],
  [
    "ticket",
    "Ticket & preview",
    "features/tickets/TicketWorkspaceView.tsx",
    "product-examples-tickets--release-checklist",
  ],
  [
    "timeline",
    "Updates & Activity",
    "timeline",
    "product-components-activity--review-update",
  ],
  [
    "review",
    "Review & evidence",
    "features/tickets/Evidence.tsx",
    "product-components-evidence--verification",
  ],
  [
    "writing",
    "Document reader & editor",
    "features/documents/DocumentEditor.tsx",
    "product-examples-documents--release-guide",
  ],
  [
    "files",
    "Files & media",
    "features/attachments/AttachmentPreview.tsx",
    "product-examples-files--preview-failure",
  ],
  [
    "chat",
    "Chat & composer",
    "features/chats/ChatDetail.tsx",
    "product-examples-chats--waiting-for-input",
  ],
  [
    "identity",
    "Agents & requests",
    "features/chats/HarnessMark.tsx",
    "scenario-patterns-human-and-ai-agent-work--request",
  ],
  [
    "artifacts",
    "Artifacts & versions",
    "features/chats/ChatDetail.tsx choice-list",
    "scenario-patterns-compare--alternatives",
  ],
  [
    "tabs",
    "Working tabs",
    "features/tabs/TabsPanel.tsx",
    "layout-patterns-navigation--supporting-pane",
  ],
  [
    "tools",
    "Browser, Terminal & diff",
    "features/tabs/browser/ScratchBrowserApp.tsx command-block",
    "interaction-patterns-read-and-rearrange--resize-and-pan",
  ],
  [
    "graphs",
    "Plan Flow & graphs",
    "graph-kit features/plans/PlanFlow.tsx",
    "layout-patterns-canvas--inspect",
  ],
  [
    "automations",
    "Automations & Runs",
    "features/automations/AutomationsView.tsx graph-kit",
    "product-examples-automations--inspect-completed-run",
  ],
  [
    "workspace",
    "Projects & worktrees",
    "features/projects/Projects.tsx",
    "product-examples-projects--checkouts",
  ],
  [
    "settings",
    "Preferences & first run",
    "features/settings/SettingsView.tsx",
    "product-examples-settings--create-group",
  ],
  [
    "tables",
    "Tables & comparisons",
    "features/settings/pages/WorktreeStorage.tsx grouped-list",
    "layout-patterns-management-and-settings--management",
  ],
  [
    "recovery",
    "Sync, recovery & Trash",
    "features/settings/RestoreDialog.tsx steps",
    "scenario-patterns-compare--alternatives",
  ],
];
