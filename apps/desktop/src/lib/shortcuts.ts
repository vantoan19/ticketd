import { workspaceGraphEnabled } from "@/lib/feature-availability";
import { isMacPlatform } from "@/lib/platform";

/*
 * The one keyboard registry (proposal P18). Settings › Keyboard shortcuts,
 * tooltips (`shortcutLabel`), menu shortcut slots and `aria-keyshortcuts`
 * all read from it, so a key is written once. List only keys that work:
 * add an entry in the same change as its handler, and match events with
 * `matchesShortcut` where a handler can.
 *
 * Keys are written platform-neutral: "Mod" is ⌘ on macOS and Ctrl elsewhere,
 * "Shift" and "Alt" are the modifiers, anything else is the key itself
 * ("N", "Enter", "↑", "F2", "1–9").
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

export type Shortcut = {
  id: string;
  /** Alternatives, each a chord of keys pressed together. */
  keys: string[][];
  /** Alternatives of ordered chords (G, then I); never simultaneous keys. */
  sequences?: readonly (readonly (readonly string[])[])[];
  scope: ShortcutScope | UnlistedScope;
  /** The keys on macOS, where they differ from `keys`. */
  macKeys?: string[][];
  /**
   * The keys Settings shows when fewer than every alternative reads better
   * (Zoom in shows ⌘ + only). The spoken label and the handlers keep `keys`.
   */
  shown?: string[][];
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

export const SHORTCUTS = [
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
  {
    id: "whiteboard-trash",
    keys: [["Backspace"], ["Delete"]],
    shown: [["⌫"]],
    scope: "Whiteboards",
    label: "Move the selected notes to Trash",
  },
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
  {
    id: "page-zoom-in",
    keys: [
      ["Mod", "="],
      ["Mod", "+"],
      ["Mod", "Shift", "+"],
    ],
    shown: [["Mod", "+"]],
    scope: "Everywhere",
    label: "Zoom in",
  },
  {
    id: "page-zoom-out",
    keys: [["Mod", "-"]],
    scope: "Everywhere",
    label: "Zoom out",
  },
  {
    id: "graph-zoom-in",
    keys: [["+"], ["Shift", "+"], ["="]],
    shown: [["+"]],
    scope: "Graphs",
    label: "Zoom the graph in",
  },
  {
    id: "graph-zoom-out",
    keys: [["-"]],
    shown: [["−"]],
    scope: "Graphs",
    label: "Zoom the graph out",
  },
  {
    id: "page-zoom-reset",
    keys: [["Mod", "0"]],
    scope: "Everywhere",
    label: "Reset zoom",
  },
  ...(
    [
      [
        "inbox-primary",
        ["Mod", "Enter"],
        "Run the Inbox entry’s suggested action",
      ],
      ["inbox-read", ["E"], "Mark the Inbox entry read or unread"],
      ["inbox-reply", ["R"], "Reply to the Inbox entry on its Ticket"],
      ["inbox-remind", ["H"], "Snooze or remind me about the Inbox Ticket"],
      ["inbox-next", ["J"], "Read the next Inbox entry"],
      ["inbox-previous", ["K"], "Read the previous Inbox entry"],
    ] as const
  ).map(([id, keys, label]) => ({
    id,
    keys: [[...keys]],
    scope: "Lists" as const,
    label,
  })),
  {
    id: "history-back",
    keys: [["Alt", "←"]],
    macKeys: [["Mod", "["]],
    scope: "Everywhere",
    label: "Back to the previous place",
    note: "The mouse Back button does the same. Not while typing.",
  },
  {
    id: "history-forward",
    keys: [["Alt", "→"]],
    macKeys: [["Mod", "]"]],
    scope: "Everywhere",
    label: "Forward again after going back",
    note: "The mouse Forward button does the same. Not while typing.",
  },
  {
    id: "command-palette",
    keys: [["Mod", "K"]],
    scope: "Everywhere",
    label: "Search tickets and go anywhere",
    note: "In the rich editor, this inserts a link.",
  },
  ...(
    [
      ["go-inbox", "I", "Go to Inbox"],
      ["go-all", "A", "Go to All tickets"],
      ["go-ready", "R", "Go to Ready"],
      ["go-progress", "P", "Go to In progress"],
      ["go-today", "T", "Go to Today"],
      ["go-chats", "C", "Go to Chats"],
      ["go-documents", "D", "Go to Documents"],
      ["go-whiteboards", "W", "Go to Whiteboards"],
      ["go-settings", "S", "Go to Settings"],
      ["go-trash", "X", "Go to Trash"],
    ] as const
  ).map(([id, key, label]) => ({
    id,
    keys: [],
    sequences: [[["G"], [key]]],
    scope: "Everywhere" as const,
    label,
  })),
  {
    id: "new-ticket",
    keys: [["C"]],
    scope: "Everywhere",
    label: "New ticket",
  },
  {
    id: "capture",
    keys: [["Mod", "Shift", "N"]],
    scope: "Everywhere",
    label: "New Document",
  },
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
  {
    id: "add-to-chat",
    keys: [["Mod", "L"]],
    scope: "Everywhere",
    label: "Add the selected text to a Chat",
    note: "Select text in a Document, a description or an update first.",
  },
  {
    id: "settings-search",
    keys: [["Mod", "F"]],
    scope: "Everywhere",
    label: "Search Settings",
    note: "While Settings is open.",
  },
  {
    id: "tabs-open-terminal",
    keys: [["Ctrl", "`"]],
    scope: "Everywhere",
    label: "Open a Terminal",
    note: "Opens the Tabs panel on a Terminal or starts one.",
  },
  {
    id: "tabs-new-terminal",
    keys: [["Mod", "T"]],
    scope: "Everywhere",
    label: "New Terminal tab",
    note: "In an open Chat, ticket or Plan.",
  },
  {
    id: "tabs-close",
    keys: [["Mod", "W"]],
    scope: "Everywhere",
    label: "Close the active tab",
    note: "While the Tabs panel is open.",
  },
  {
    id: "tabs-switch",
    keys: [["Mod", "1–9"]],
    scope: "Everywhere",
    label: "Switch to tab 1–9",
    note: "While the Tabs panel is open.",
  },
  ...(
    [
      ["attachments-search", [["/"]], "Search files"],
      [
        "attachments-move",
        [["↑"], ["↓"], ["J"], ["K"], ["Home"], ["End"]],
        "Move between files",
      ],
      [
        "attachments-fold",
        [["←"], ["→"]],
        "Fold or unfold a file group or stack",
      ],
      ["attachments-add", [["Mod", "Shift", "U"]], "Add files"],
      ["attachments-open", [["O"]], "Open file"],
      ["attachments-more", [["."]], "More file actions"],
      ["attachments-details", [["I"]], "Show file details"],
      ["attachments-next", [["J"]], "Next file in the viewer"],
      ["attachments-previous", [["K"]], "Previous file in the viewer"],
      [
        "attachments-zoom",
        [["+"], ["-"], ["0"]],
        "Zoom a PDF or picture in, out, or to fit",
      ],
      ["attachments-find", [["Mod", "F"], ["/"]], "Find in a log or text file"],
      ["attachments-html-find", [["Mod", "F"]], "Find in an HTML preview"],
      ["attachments-wrap", [["W"]], "Wrap or unwrap the lines of a log"],
      ["attachments-back", [["Esc"]], "Back to Files"],
    ] as const
  ).map(([id, keys, label]) => ({
    id,
    keys: keys.map((chord) => [...chord]),
    label,
    scope: "Lists" as const,
  })),
  {
    id: "documents-search",
    keys: [["/"]],
    scope: "Lists",
    label: "Search this Documents list",
  },
  {
    id: "documents-move",
    keys: [["↑"], ["↓"], ["J"], ["K"], ["Home"], ["End"]],
    scope: "Lists",
    label: "Move between Documents",
  },
  {
    id: "documents-find",
    keys: [["Mod", "F"]],
    scope: "Lists",
    label: "Find in a Document",
    note: "While a Document is open.",
  },
  {
    id: "documents-pin",
    keys: [["P"]],
    scope: "Lists",
    label: "Pin or unpin the focused Document",
  },
  {
    id: "documents-time",
    keys: [["→"]],
    scope: "Lists",
    label: "Focus the Document’s exact updated time",
    note: "Esc or Left arrow returns to the row.",
  },
  {
    id: "board-move",
    keys: [["↑"], ["↓"], ["←"], ["→"]],
    scope: "Lists",
    label: "Move between cards and columns",
  },
  {
    id: "board-quick-look",
    keys: [["Space"]],
    scope: "Lists",
    label: "Quick Look at a card’s pictures",
  },
  {
    id: "workspace-graph-filter",
    keys: [["F"]],
    scope: workspaceGraphEnabled ? "Lists" : "Not listed",
    label: "Filter the Workspace graph",
  },
  {
    id: "workspace-graph-view",
    keys: [["Shift", "V"]],
    scope: workspaceGraphEnabled ? "Lists" : "Not listed",
    label: "Switch Workspace graph between Graph and List",
  },
  {
    id: "list-move",
    keys: [["↑"], ["↓"], ["J"], ["K"]],
    scope: "Lists",
    label: "Move between tickets",
  },
  {
    id: "list-ends",
    keys: [["Home"], ["End"]],
    scope: "Lists",
    label: "Go to the first or last ticket",
  },
  {
    id: "list-open",
    keys: [["Enter"]],
    scope: "Lists",
    label: "Open the focused ticket",
  },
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
  {
    id: "list-select-all",
    keys: [["Mod", "A"]],
    scope: "Lists",
    label: "Select every listed ticket",
  },
  {
    id: "list-clear-selection",
    keys: [["Esc"]],
    scope: "Lists",
    label: "Clear the selection",
  },
  {
    id: "resize",
    keys: [["←"], ["→"]],
    scope: "Lists",
    label: "Resize the list and detail",
    note: "Focus the divider first.",
  },
  ...(
    [
      ["ticket-status", "S", "Change status"],
      ["ticket-project", "P", "Change project"],
      ["ticket-plan", "L", "Move to Plan"],
      ["ticket-tags", "T", "Edit tags"],
      ["ticket-assign", "A", "Assign an Agent"],
      ["ticket-reminder", "H", "Remind me"],
      ["ticket-add-today", "D", "Add to Today"],
      ["ticket-follow", "F", "Follow ticket"],
      ["ticket-update", "R", "Write an update"],
    ] as const
  ).map(([id, key, label]) => ({
    id,
    keys: [[key]],
    scope: "Ticket" as const,
    label,
  })),
  {
    id: "ticket-copy-reference",
    keys: [["Mod", "Shift", "C"]],
    scope: "Ticket",
    label: "Copy reference",
  },
  {
    id: "ticket-agent-chat",
    keys: [["O"]],
    scope: "Ticket",
    label: "Open the agent’s Chat",
    note: "While the open ticket shows an agent.",
  },
  {
    id: "ticket-find-description",
    keys: [["Mod", "F"]],
    scope: "Ticket",
    label: "Find in the description",
  },
  {
    id: "ticket-review-done",
    keys: [["Mod", "Enter"]],
    scope: "Ticket",
    label: "Move a ticket in review to Done",
    note: "On a Ready for review card, outside a text field.",
  },
  {
    id: "ticket-review-send-back",
    keys: [["B"]],
    scope: "Ticket",
    label: "Send work back",
    note: "On a Ready for review card, outside a menu or text field.",
  },
  {
    id: "ticket-add-blocker",
    keys: [["B"]],
    scope: "Ticket",
    label: "Add a blocker",
    note: "In the Add ticket property menu or the blockers popover.",
  },
  {
    id: "ticket-review-send-back-submit",
    keys: [["Mod", "Enter"]],
    scope: "Ticket",
    label: "Ask for a change with the update",
    note: "In the Ask for a change field.",
  },
  {
    id: "ticket-edit",
    keys: [["E"]],
    scope: "Ticket",
    label: "Edit the description",
  },
  {
    id: "create-submit",
    keys: [["Mod", "Enter"]],
    scope: "Ticket",
    label: "Create the ticket",
    note: "In the New ticket dialog.",
  },
  {
    id: "update-post",
    keys: [["Mod", "Enter"]],
    scope: "Ticket",
    label: "Post the update, or save the one being edited",
    note: "In the update composer.",
  },
  {
    id: "editing-done",
    keys: [["Esc"]],
    scope: "Ticket",
    label: "Finish editing the description or a Document",
    note: "While editing; nothing is discarded.",
  },
  {
    id: "flow-full-graph",
    keys: [["Shift", "G"]],
    scope: workspaceGraphEnabled ? "Plans" : "Not listed",
    label: "Open the Plan’s full graph",
    note: "While a Flow card has focus.",
  },
  {
    id: "flow-move",
    keys: [["J"], ["K"], ["↑"], ["↓"], ["←"], ["→"], ["Home"], ["End"]],
    scope: "Plans",
    label: "Select a Flow ticket",
    note: "While a Flow card has focus.",
  },
  {
    id: "flow-find",
    keys: [["/"]],
    scope: "Plans",
    label: "Find in Flow",
    note: "While a Flow card has focus.",
  },
  {
    id: "flow-open",
    keys: [["Enter"]],
    scope: "Plans",
    label: "Open the selected Flow ticket",
  },
  {
    id: "new-plan",
    keys: [["N"]],
    scope: "Plans",
    label: "New Plan",
    note: "On the Plans page; not while typing.",
  },
  {
    id: "plan-rename",
    keys: [["F2"]],
    scope: "Plans",
    label: "Rename the Plan",
  },
  {
    id: "chat-send",
    keys: [["Enter"]],
    scope: "Chat",
    label: "Send, or queue while a turn runs",
  },
  {
    id: "chat-steer",
    keys: [["Mod", "Enter"]],
    scope: "Chat",
    label: "Steer the running turn, or steer the top queued message",
  },
  {
    id: "chat-model",
    keys: [["Mod", "Shift", "M"]],
    scope: "Chat",
    label: "Choose the harness, model and effort",
  },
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
  {
    id: "chat-find",
    keys: [["Mod", "F"]],
    scope: "Chat",
    label: "Find in Chat",
  },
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
  {
    id: "dialog-submit-form",
    keys: [["Mod", "Enter"]],
    scope: "Dialogs and menus",
    label: "Submit the form",
    note: "In Plan, Project and evidence forms.",
  },
  {
    id: "close",
    keys: [["Esc"]],
    scope: "Dialogs and menus",
    label: "Close the top surface",
    note: "Closes only the foremost dialog, menu or sheet, and never throws away a draft.",
  },
  ...(
    [
      ["go-agent-skills", "Open Agent skills"],
      ["go-sync", "Open Workspace sync"],
    ] as const
  ).map(([id, label]) => ({
    id,
    label,
    keys: [["Enter"]],
    scope: "Not listed" as const,
  })),
] as const satisfies readonly Shortcut[];

export type ShortcutId = (typeof SHORTCUTS)[number]["id"];

/** The keys that work on this platform: `macKeys` on macOS when the entry has them. */
export function shortcutKeys(
  entry: Pick<Shortcut, "keys" | "macKeys">,
  mac = isMacPlatform(),
): string[][] {
  return (mac && entry.macKeys) || entry.keys;
}

/** The registry entry for an id. */
export function shortcut(id: ShortcutId): Shortcut {
  const found = SHORTCUTS.find((item) => item.id === id);
  if (!found) throw new Error(`Unknown shortcut ${id}`);
  return found as Shortcut;
}

const MAC_GLYPHS: Record<string, string> = {
  Ctrl: "⌃",
  Mod: "⌘",
  Shift: "⇧",
  Alt: "⌥",
  Enter: "↵",
};
const OTHER_NAMES: Record<string, string> = {
  Ctrl: "Ctrl",
  Mod: "Ctrl",
};

/** One key as this platform writes it: ⌃ ⌘ ⇧ ⌥ on macOS, Ctrl Shift Alt elsewhere. */
export function keyGlyph(key: string, mac = isMacPlatform()): string {
  return (mac ? MAC_GLYPHS[key] : OTHER_NAMES[key]) ?? key;
}

/** A chord as one label for a tooltip: "⇧⌘N" on macOS, "Ctrl+Shift+N" elsewhere. */
export function chordLabel(chord: readonly string[], mac = isMacPlatform()) {
  if (!mac) return chord.map((key) => keyGlyph(key, false)).join("+");
  // macOS writes modifiers in a fixed order before the key: ⌃⌥⇧⌘.
  const order = ["Ctrl", "Alt", "Shift", "Mod"];
  const modifiers = order.filter((key) => chord.includes(key));
  const rest = chord.filter((key) => !order.includes(key));
  return [...modifiers, ...rest].map((key) => keyGlyph(key, true)).join("");
}

/** The first alternative as a tooltip label: "⌘L" or "G then I". */
export function shortcutLabel(id: ShortcutId, mac = isMacPlatform()): string {
  const entry = shortcut(id);
  const sequence = entry.sequences?.[0];
  if (sequence)
    return sequence.map((chord) => chordLabel(chord, mac)).join(" then ");
  const [first = []] = entry.shown ?? shortcutKeys(entry, mac);
  return chordLabel(first, mac);
}

const ARIA_NAMES: Record<string, string> = {
  Ctrl: "Control",
  Shift: "Shift",
  Alt: "Alt",
  Esc: "Escape",
  "↑": "ArrowUp",
  "↓": "ArrowDown",
  "←": "ArrowLeft",
  "→": "ArrowRight",
};

/** The `aria-keyshortcuts` value for this platform: "Meta+Shift+N" on macOS. */
export function ariaKeyShortcuts(id: ShortcutId, mac = isMacPlatform()) {
  return shortcutKeys(shortcut(id), mac)
    .map((chord) =>
      chord
        .map((key) =>
          key === "Mod"
            ? mac
              ? "Meta"
              : "Control"
            : key === "+"
              ? "Plus"
              : (ARIA_NAMES[key] ?? key),
        )
        .join("+"),
    )
    .join(" ");
}

const SPOKEN: Record<string, string> = {
  Ctrl: "Control",
  Mod: "Command",
  "↑": "Up arrow",
  "↓": "Down arrow",
  "←": "Left arrow",
  "→": "Right arrow",
  Esc: "Escape",
  "1–9": "1 to 9",
};

/** What a screen reader says for the keys: "Command plus Shift plus N". */
export function spokenKeys(
  keys: readonly (readonly string[])[],
  mac = isMacPlatform(),
  sequences?: Shortcut["sequences"],
): string {
  if (sequences?.length)
    return sequences
      .map((sequence) =>
        sequence.map((chord) => spokenKeys([chord], mac)).join(" then "),
      )
      .join(" or ");
  return keys
    .map((chord) =>
      chord
        .map((key) =>
          key === "Mod" && !mac ? "Control" : (SPOKEN[key] ?? key),
        )
        .join(" plus "),
    )
    .join(" or ");
}

/** Whether a keyboard event is one of the shortcut's chords on this platform. */
export function matchesShortcut(
  event: Pick<
    KeyboardEvent,
    "key" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey"
  > & { code?: string },
  id: ShortcutId,
  mac = isMacPlatform(),
): boolean {
  return shortcutKeys(shortcut(id), mac).some((chord) => {
    const mod = chord.includes("Mod");
    const explicitCtrl = chord.includes("Ctrl");
    const wantMeta = mod && mac;
    const wantCtrl = explicitCtrl || (mod && !mac);
    if (event.metaKey !== wantMeta || event.ctrlKey !== wantCtrl) return false;
    if (event.shiftKey !== chord.includes("Shift")) return false;
    if (event.altKey !== chord.includes("Alt")) return false;
    const key = chord.find(
      (part) => !["Mod", "Ctrl", "Shift", "Alt"].includes(part),
    );
    if (!key) return false;
    if (key === "`" && event.code === "Backquote") return true;
    const pressed = event.key === " " ? "Space" : event.key;
    return pressed.toLowerCase() === (ARIA_NAMES[key] ?? key).toLowerCase();
  });
}
