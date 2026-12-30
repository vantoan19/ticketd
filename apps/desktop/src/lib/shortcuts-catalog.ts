import { workspaceGraphEnabled } from "@/lib/feature-availability";
import {
  shortcut as runtimeShortcut,
  type ShortcutBinding,
  type ShortcutId,
} from "@/lib/shortcuts";

/*
 * Full keyboard shortcuts catalog for Settings › Keyboard shortcuts and
 * Settings Search. Kept separate from `lib/shortcuts.ts` so English labels,
 * notes, scope captions, and documentation-only rows stay out of the boot bundle.
 */

/** Stable documentation order, independent of action and palette priority. */
export const SHORTCUT_SCOPES = [
  "Everywhere",
  "Lists",
  "Ticket",
  "Plans",
  "Graphs",
  "Whiteboards",
  "Chat",
  "Dialogs and menus",
] as const;
export type ShortcutScope = (typeof SHORTCUT_SCOPES)[number];
/**
 * Settings hides shortcuts for unavailable pages and keys that extend a
 * focused button or palette row. The registry still supplies their labels.
 */
export type UnlistedScope = "Not listed";

export type Shortcut = ShortcutBinding & {
  scope: ShortcutScope | UnlistedScope;
  label: string;
  /** One sentence where the label alone would surprise. */
  note?: string;
};

export const SCOPE_CAPTIONS: Record<ShortcutScope, string> = {
  Everywhere:
    "Letter keys pause while you type or while a dialog or menu is open.",
  Lists:
    "In ticket lists and boards, the Inbox, Files and Documents. A list is one stop for Tab.",
  Ticket: "On the open ticket, or the focused one in a list or board.",
  Plans: "On a Plan or the Plans page, as noted.",
  Graphs:
    "In a graph canvas (dependencies, connections, Documents), while it has focus. ⌘+ and ⌘− stay the app’s zoom.",
  Whiteboards: "On an open board. A works in the gallery too.",
  Chat: "In a Chat's message box and its requests.",
  "Dialogs and menus": "In any dialog, menu or sheet.",
};

function bound(
  id: ShortcutId,
  scope: ShortcutScope | UnlistedScope,
  label: string,
  note?: string,
): Shortcut {
  return {
    ...runtimeShortcut(id),
    scope,
    label,
    ...(note !== undefined && { note }),
  };
}

export const SHORTCUTS: readonly Shortcut[] = [
  {
    id: "whiteboard-write",
    keys: [["A"]],
    scope: "Whiteboards",
    label: "Write a note",
  },
  {
    id: "whiteboard-place",
    keys: [["N"]],
    scope: "Whiteboards",
    label: "Place a note on the canvas",
  },
  {
    id: "whiteboard-connect",
    keys: [["L"]],
    scope: "Whiteboards",
    label: "Connect two notes",
  },
  {
    id: "whiteboard-group",
    keys: [["Mod", "G"]],
    scope: "Whiteboards",
    label: "Group the selected notes",
  },
  {
    id: "whiteboard-notes",
    keys: [["Tab"], ["Shift", "Tab"]],
    scope: "Whiteboards",
    label: "Move between notes",
  },
  {
    id: "whiteboard-select",
    keys: [["Space"]],
    scope: "Whiteboards",
    label: "Select the focused note",
  },
  {
    id: "whiteboard-edit",
    keys: [["Enter"]],
    scope: "Whiteboards",
    label: "Edit the note",
  },
  {
    id: "whiteboard-move",
    keys: [["ArrowLeft"], ["ArrowUp"], ["ArrowDown"], ["ArrowRight"]],
    shown: [["←", "↑", "↓", "→"]],
    scope: "Whiteboards",
    label: "Move the selected notes",
  },
  {
    id: "whiteboard-width",
    keys: [
      ["Mod", "ArrowLeft"],
      ["Mod", "ArrowRight"],
    ],
    shown: [["Mod", "←", "→"]],
    scope: "Whiteboards",
    label: "Make the selected notes narrower or wider",
  },
  {
    id: "whiteboard-tags",
    keys: [["T"]],
    scope: "Whiteboards",
    label: "Tag the selected notes",
  },
  {
    id: "whiteboard-chat",
    keys: [["Mod", "L"]],
    scope: "Whiteboards",
    label: "Add the selected notes to a Chat",
  },
  bound("whiteboard-trash", "Whiteboards", "Move the selected notes to Trash"),
  {
    id: "whiteboard-fit",
    keys: [["0"]],
    scope: "Whiteboards",
    label: "Fit the board to the window",
  },
  {
    id: "whiteboard-find",
    keys: [["Mod", "F"]],
    scope: "Whiteboards",
    label: "Search boards and notes, or find a note on a board",
  },
  {
    id: "whiteboard-duplicate",
    keys: [["Mod", "D"]],
    scope: "Whiteboards",
    label: "Duplicate the selected notes",
  },
  {
    id: "whiteboard-rename",
    keys: [["F2"]],
    scope: "Whiteboards",
    label: "Rename the board",
  },
  {
    id: "whiteboard-menu",
    keys: [["Shift", "F10"]],
    scope: "Whiteboards",
    label: "Open the note menu",
  },
  {
    id: "whiteboard-select-all",
    keys: [["Mod", "A"]],
    scope: "Whiteboards",
    label: "Select all notes",
  },
  {
    id: "whiteboard-pointer",
    keys: [["V"]],
    scope: "Whiteboards",
    label: "Select tool",
  },
  {
    id: "whiteboard-hand",
    keys: [["H"]],
    scope: "Whiteboards",
    label: "Pan tool",
  },
  {
    id: "whiteboard-pan",
    keys: [["ArrowLeft"], ["ArrowUp"], ["ArrowDown"], ["ArrowRight"]],
    shown: [["←", "↑", "↓", "→"]],
    scope: "Whiteboards",
    label: "Move the canvas when nothing is selected",
  },
  {
    id: "whiteboard-zoom-in",
    keys: [["+"], ["="]],
    shown: [["+"]],
    scope: "Whiteboards",
    label: "Zoom the board in",
  },
  {
    id: "whiteboard-zoom-out",
    keys: [["-"]],
    shown: [["−"]],
    scope: "Whiteboards",
    label: "Zoom the board out",
  },
  {
    id: "whiteboard-undo",
    keys: [["Mod", "Z"]],
    scope: "Whiteboards",
    label: "Undo your last step on a board",
  },
  {
    id: "whiteboard-redo",
    keys: [["Mod", "Shift", "Z"]],
    scope: "Whiteboards",
    label: "Redo",
  },
  bound("page-zoom-in", "Everywhere", "Zoom in"),
  bound("page-zoom-out", "Everywhere", "Zoom out"),
  bound("graph-zoom-in", "Graphs", "Zoom the graph in"),
  bound("graph-zoom-out", "Graphs", "Zoom the graph out"),
  bound("page-zoom-reset", "Everywhere", "Reset zoom"),
  bound("inbox-primary", "Lists", "Run the Inbox entry’s suggested action"),
  bound("inbox-read", "Lists", "Mark the Inbox entry read or unread"),
  bound("inbox-reply", "Lists", "Reply to the Inbox entry on its Ticket"),
  bound("inbox-remind", "Lists", "Snooze or remind me about the Inbox Ticket"),
  bound("inbox-next", "Lists", "Read the next Inbox entry"),
  bound("inbox-previous", "Lists", "Read the previous Inbox entry"),
  bound(
    "history-back",
    "Everywhere",
    "Back to the previous place",
    "The mouse Back button does the same. Not while typing.",
  ),
  bound(
    "history-forward",
    "Everywhere",
    "Forward again after going back",
    "The mouse Forward button does the same. Not while typing.",
  ),
  bound(
    "command-palette",
    "Everywhere",
    "Search tickets and go anywhere",
    "In the rich editor, this inserts a link.",
  ),
  bound("go-inbox", "Everywhere", "Go to Inbox"),
  bound("go-all", "Everywhere", "Go to All tickets"),
  bound("go-ready", "Everywhere", "Go to Ready"),
  bound("go-progress", "Everywhere", "Go to In progress"),
  bound("go-today", "Everywhere", "Go to Today"),
  bound("go-chats", "Everywhere", "Go to Chats"),
  bound("go-documents", "Everywhere", "Go to Documents"),
  bound("go-whiteboards", "Everywhere", "Go to Whiteboards"),
  bound("go-settings", "Everywhere", "Go to Settings"),
  bound("go-trash", "Everywhere", "Go to Trash"),
  bound("new-ticket", "Everywhere", "New ticket"),
  bound("capture", "Everywhere", "New Document"),
  {
    id: "quick-capture-type",
    keys: [
      ["Mod", "1"],
      ["Mod", "2"],
      ["Mod", "3"],
    ],
    scope: "Everywhere",
    label: "In Quick Capture, switch to Note, Ticket or Document",
  },
  bound(
    "add-to-chat",
    "Everywhere",
    "Add the selected text to a Chat",
    "Select text in a Document, a description or an update first.",
  ),
  bound(
    "settings-search",
    "Everywhere",
    "Search Settings",
    "While Settings is open.",
  ),
  bound(
    "tabs-open-terminal",
    "Everywhere",
    "Open a Terminal",
    "Opens the Tabs panel on a Terminal or starts one.",
  ),
  bound(
    "tabs-new-terminal",
    "Everywhere",
    "New Terminal tab",
    "In an open Chat, ticket or Plan.",
  ),
  bound(
    "tabs-close",
    "Everywhere",
    "Close the active tab",
    "While the Tabs panel is open.",
  ),
  {
    id: "tabs-switch",
    keys: [["Mod", "1–9"]],
    scope: "Everywhere",
    label: "Switch to tab 1–9",
    note: "While the Tabs panel is open.",
  },
  bound("attachments-search", "Lists", "Search files"),
  bound("attachments-move", "Lists", "Move between files"),
  bound("attachments-fold", "Lists", "Fold or unfold a file group or stack"),
  bound("attachments-add", "Lists", "Add files"),
  bound("attachments-open", "Lists", "Open file"),
  bound("attachments-more", "Lists", "More file actions"),
  bound("attachments-details", "Lists", "Show file details"),
  bound("attachments-next", "Lists", "Next file in the viewer"),
  bound("attachments-previous", "Lists", "Previous file in the viewer"),
  {
    id: "attachments-zoom",
    keys: [["+"], ["-"], ["0"]],
    scope: "Lists",
    label: "Zoom a PDF or picture in, out, or to fit",
  },
  bound("attachments-find", "Lists", "Find in a log or text file"),
  bound("attachments-html-find", "Lists", "Find in an HTML preview"),
  bound("attachments-wrap", "Lists", "Wrap or unwrap the lines of a log"),
  bound("attachments-back", "Lists", "Back to Files"),
  bound("documents-search", "Lists", "Search this Documents list"),
  bound("documents-move", "Lists", "Move between Documents"),
  bound(
    "documents-find",
    "Lists",
    "Find in a Document",
    "While a Document is open.",
  ),
  bound("documents-pin", "Lists", "Pin or unpin the focused Document"),
  {
    id: "documents-time",
    keys: [["→"]],
    scope: "Lists",
    label: "Focus the Document’s exact updated time",
    note: "Esc or Left arrow returns to the row.",
  },
  bound("board-move", "Lists", "Move between cards and columns"),
  bound("board-quick-look", "Lists", "Quick Look at a card’s pictures"),
  bound(
    "workspace-graph-filter",
    workspaceGraphEnabled ? "Lists" : "Not listed",
    "Filter the Workspace graph",
  ),
  bound(
    "workspace-graph-view",
    workspaceGraphEnabled ? "Lists" : "Not listed",
    "Switch Workspace graph between Graph and List",
  ),
  bound("list-move", "Lists", "Move between tickets"),
  {
    id: "list-ends",
    keys: [["Home"], ["End"]],
    scope: "Lists",
    label: "Go to the first or last ticket",
  },
  bound("list-open", "Lists", "Open the focused ticket"),
  {
    id: "list-select",
    keys: [["Space"]],
    scope: "Lists",
    label: "Select the focused ticket for bulk changes",
  },
  {
    id: "list-select-range",
    keys: [
      ["Shift", "↑"],
      ["Shift", "↓"],
    ],
    scope: "Lists",
    label: "Extend the selection",
    note: "Shift-click a checkbox to select the range from the last one.",
  },
  bound("list-select-all", "Lists", "Select every listed ticket"),
  bound("list-clear-selection", "Lists", "Clear the selection"),
  bound(
    "resize",
    "Lists",
    "Resize the list and detail",
    "Focus the divider first.",
  ),
  bound("ticket-status", "Ticket", "Change status"),
  bound("ticket-project", "Ticket", "Change project"),
  bound("ticket-plan", "Ticket", "Move to Plan"),
  bound("ticket-tags", "Ticket", "Edit tags"),
  bound("ticket-assign", "Ticket", "Assign an Agent"),
  bound("ticket-reminder", "Ticket", "Remind me"),
  bound("ticket-add-today", "Ticket", "Add to Today"),
  bound("ticket-follow", "Ticket", "Follow ticket"),
  bound("ticket-update", "Ticket", "Write an update"),
  bound("ticket-copy-reference", "Ticket", "Copy reference"),
  bound(
    "ticket-agent-chat",
    "Ticket",
    "Open the agent’s Chat",
    "While the open ticket shows an agent.",
  ),
  bound("ticket-find-description", "Ticket", "Find in the description"),
  bound(
    "ticket-review-done",
    "Ticket",
    "Move a ticket in review to Done",
    "On a Ready for review card, outside a text field.",
  ),
  bound(
    "ticket-review-send-back",
    "Ticket",
    "Send work back",
    "On a Ready for review card, outside a menu or text field.",
  ),
  bound(
    "ticket-add-blocker",
    "Ticket",
    "Add a blocker",
    "In the Add ticket property menu or the blockers popover.",
  ),
  bound(
    "ticket-review-send-back-submit",
    "Ticket",
    "Ask for a change with the update",
    "In the Ask for a change field.",
  ),
  {
    id: "ticket-edit",
    keys: [["E"]],
    scope: "Ticket",
    label: "Edit the description",
  },
  bound(
    "create-submit",
    "Ticket",
    "Create the ticket",
    "In the New ticket dialog.",
  ),
  bound(
    "update-post",
    "Ticket",
    "Post the update, or save the one being edited",
    "In the update composer.",
  ),
  {
    id: "editing-done",
    keys: [["Esc"]],
    scope: "Ticket",
    label: "Finish editing the description or a Document",
    note: "While editing; nothing is discarded.",
  },
  bound(
    "flow-full-graph",
    workspaceGraphEnabled ? "Plans" : "Not listed",
    "Open the Plan’s full graph",
    "While a Flow card has focus.",
  ),
  bound(
    "flow-move",
    "Plans",
    "Select a Flow ticket",
    "While a Flow card has focus.",
  ),
  bound("flow-find", "Plans", "Find in Flow", "While a Flow card has focus."),
  bound("flow-open", "Plans", "Open the selected Flow ticket"),
  bound(
    "new-plan",
    "Plans",
    "New Plan",
    "On the Plans page; not while typing.",
  ),
  bound("plan-rename", "Plans", "Rename the Plan"),
  bound("chat-send", "Chat", "Send, or queue while a turn runs"),
  bound(
    "chat-steer",
    "Chat",
    "Steer the running turn, or steer the top queued message",
  ),
  bound("chat-model", "Chat", "Choose the harness, model and effort"),
  {
    id: "chat-stop",
    keys: [["Esc"]],
    scope: "Chat",
    label: "Stop the turn",
    note: "From an empty message box, when no menu or dialog is open.",
  },
  {
    id: "chat-request",
    keys: [["↑"]],
    scope: "Chat",
    label: "Move to the waiting request",
    note: "From an empty message box.",
  },
  {
    id: "chat-leave-sub-agent",
    keys: [["Mod", "["], ["Esc"]],
    scope: "Chat",
    label: "Leave a sub-agent's view",
    note: "Back to the main agent, when no menu or dialog is open. It never stops the sub-agent.",
  },
  {
    id: "chat-pick",
    keys: [["1–9"]],
    scope: "Chat",
    label: "Pick a request's option",
  },
  bound("chat-find", "Chat", "Find in Chat"),
  {
    id: "chat-undo-suggestion",
    keys: [["Mod", "Z"]],
    scope: "Chat",
    label: "Take back a suggestion you just chose",
  },
  {
    id: "palette-drill",
    keys: [["Tab"], ["→"]],
    scope: "Dialogs and menus",
    label: "Open a palette action's options",
  },
  {
    id: "palette-back",
    keys: [["Backspace"]],
    scope: "Dialogs and menus",
    label: "Back to palette actions",
    note: "From an empty search in a drill-in.",
  },
  {
    id: "palette-pick",
    keys: [["1–9"]],
    scope: "Dialogs and menus",
    label: "Pick a palette option",
    note: "Inside a property drill-in.",
  },
  bound(
    "dialog-submit-form",
    "Dialogs and menus",
    "Submit the form",
    "In Plan, Project and evidence forms.",
  ),
  bound(
    "close",
    "Dialogs and menus",
    "Close the top surface",
    "Closes only the foremost dialog, menu or sheet, and never throws away a draft.",
  ),
  bound("go-agent-skills", "Not listed", "Open Agent skills"),
  bound("go-sync", "Not listed", "Open Workspace sync"),
];

/** The full catalog entry (with label, scope, and note) for an id. */
export function catalogShortcut(id: string): Shortcut {
  const found = SHORTCUTS.find((item) => item.id === id);
  if (!found) throw new Error(`Unknown shortcut ${id}`);
  return found;
}
