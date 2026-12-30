import { isMacPlatform } from "@/lib/platform";

/*
 * Slim runtime keyboard bindings (proposal P18). Tooltips (`shortcutLabel`),
 * menu shortcut slots, `aria-keyshortcuts`, and `matchesShortcut` read from
 * this binding map; human-readable labels, notes, and scope captions live in
 * `lib/shortcuts-catalog.ts` so Settings loads them lazily.
 *
 * Keys are written platform-neutral: "Mod" is ⌘ on macOS and Ctrl elsewhere,
 * "Shift" and "Alt" are the modifiers, anything else is the key itself
 * ("N", "Enter", "↑", "F2", "1–9").
 */

export type ShortcutBinding = {
  id: string;
  /** Alternatives, each a chord of keys pressed together. */
  keys: string[][];
  /** Alternatives of ordered chords (G, then I); never simultaneous keys. */
  sequences?: readonly (readonly (readonly string[])[])[];
  /** The keys on macOS, where they differ from `keys`. */
  macKeys?: string[][];
  /**
   * The keys Settings and tooltips show when fewer than every alternative
   * reads better (Zoom in shows ⌘ + only). The spoken label and handlers keep `keys`.
   */
  shown?: string[][];
};

const k = (
  keys: string[][],
  extra?: Omit<ShortcutBinding, "id" | "keys">,
): Omit<ShortcutBinding, "id"> => (extra ? { keys, ...extra } : { keys });

const seq = (key: string): Omit<ShortcutBinding, "id"> => ({
  keys: [],
  sequences: [[["G"], [key]]],
});

export const SHORTCUT_BINDINGS = {
  "whiteboard-trash": k([["Backspace"], ["Delete"]], { shown: [["⌫"]] }),
  "page-zoom-in": k(
    [
      ["Mod", "="],
      ["Mod", "+"],
      ["Mod", "Shift", "+"],
    ],
    { shown: [["Mod", "+"]] },
  ),
  "page-zoom-out": k([["Mod", "-"]]),
  "graph-zoom-in": k([["+"], ["Shift", "+"], ["="]], { shown: [["+"]] }),
  "graph-zoom-out": k([["-"]], { shown: [["−"]] }),
  "page-zoom-reset": k([["Mod", "0"]]),
  "inbox-primary": k([["Mod", "Enter"]]),
  "inbox-read": k([["E"]]),
  "inbox-reply": k([["R"]]),
  "inbox-remind": k([["H"]]),
  "inbox-next": k([["J"]]),
  "inbox-previous": k([["K"]]),
  "history-back": k([["Alt", "←"]], { macKeys: [["Mod", "["]] }),
  "history-forward": k([["Alt", "→"]], { macKeys: [["Mod", "]"]] }),
  "command-palette": k([["Mod", "K"]]),
  "go-inbox": seq("I"),
  "go-all": seq("A"),
  "go-ready": seq("R"),
  "go-progress": seq("P"),
  "go-today": seq("T"),
  "go-chats": seq("C"),
  "go-documents": seq("D"),
  "go-whiteboards": seq("W"),
  "go-settings": seq("S"),
  "go-trash": seq("X"),
  "new-ticket": k([["C"]]),
  capture: k([["Mod", "Shift", "N"]]),
  "add-to-chat": k([["Mod", "L"]]),
  "settings-search": k([["Mod", "F"]]),
  "tabs-open-terminal": k([["Ctrl", "`"]]),
  "tabs-new-terminal": k([["Mod", "T"]]),
  "tabs-close": k([["Mod", "W"]]),
  "attachments-search": k([["/"]]),
  "attachments-move": k([["↑"], ["↓"], ["J"], ["K"], ["Home"], ["End"]]),
  "attachments-fold": k([["←"], ["→"]]),
  "attachments-add": k([["Mod", "Shift", "U"]]),
  "attachments-open": k([["O"]]),
  "attachments-more": k([["."]]),
  "attachments-details": k([["I"]]),
  "attachments-next": k([["J"]]),
  "attachments-previous": k([["K"]]),
  "attachments-find": k([["Mod", "F"], ["/"]]),
  "attachments-html-find": k([["Mod", "F"]]),
  "attachments-wrap": k([["W"]]),
  "attachments-back": k([["Esc"]]),
  "documents-search": k([["/"]]),
  "documents-move": k([["↑"], ["↓"], ["J"], ["K"], ["Home"], ["End"]]),
  "documents-find": k([["Mod", "F"]]),
  "documents-pin": k([["P"]]),
  "board-move": k([["↑"], ["↓"], ["←"], ["→"]]),
  "board-quick-look": k([["Space"]]),
  "workspace-graph-filter": k([["F"]]),
  "workspace-graph-view": k([["Shift", "V"]]),
  "list-move": k([["↑"], ["↓"], ["J"], ["K"]]),
  "list-open": k([["Enter"]]),
  "list-select-all": k([["Mod", "A"]]),
  "list-clear-selection": k([["Esc"]]),
  resize: k([["←"], ["→"]]),
  "ticket-status": k([["S"]]),
  "ticket-project": k([["P"]]),
  "ticket-plan": k([["L"]]),
  "ticket-tags": k([["T"]]),
  "ticket-assign": k([["A"]]),
  "ticket-reminder": k([["H"]]),
  "ticket-add-today": k([["D"]]),
  "ticket-follow": k([["F"]]),
  "ticket-update": k([["R"]]),
  "ticket-copy-reference": k([["Mod", "Shift", "C"]]),
  "ticket-agent-chat": k([["O"]]),
  "ticket-find-description": k([["Mod", "F"]]),
  "ticket-review-done": k([["Mod", "Enter"]]),
  "ticket-review-send-back": k([["B"]]),
  "ticket-add-blocker": k([["B"]]),
  "ticket-review-send-back-submit": k([["Mod", "Enter"]]),
  "create-submit": k([["Mod", "Enter"]]),
  "update-post": k([["Mod", "Enter"]]),
  "flow-full-graph": k([["Shift", "G"]]),
  "flow-move": k([["J"], ["K"], ["↑"], ["↓"], ["←"], ["→"], ["Home"], ["End"]]),
  "flow-find": k([["/"]]),
  "flow-open": k([["Enter"]]),
  "new-plan": k([["N"]]),
  "plan-rename": k([["F2"]]),
  "chat-send": k([["Enter"]]),
  "chat-steer": k([["Mod", "Enter"]]),
  "chat-model": k([["Mod", "Shift", "M"]]),
  "chat-find": k([["Mod", "F"]]),
  "dialog-submit-form": k([["Mod", "Enter"]]),
  close: k([["Esc"]]),
  "go-agent-skills": k([["Enter"]]),
  "go-sync": k([["Enter"]]),
} as const satisfies Record<string, Omit<ShortcutBinding, "id">>;

export type ShortcutId = keyof typeof SHORTCUT_BINDINGS;

const BINDING_BY_ID = new Map<string, ShortcutBinding>(
  Object.entries(SHORTCUT_BINDINGS).map(([id, entry]) => [
    id,
    { id, ...entry } as ShortcutBinding,
  ]),
);

/** Sequence shortcuts (`G` then `<key>`) consumed by `useCommandKeys`. */
export const SEQUENCE_SHORTCUTS: readonly ShortcutBinding[] = [
  ...BINDING_BY_ID.values(),
].filter((entry) => entry.sequences !== undefined);

/** The keys that work on this platform: `macKeys` on macOS when the entry has them. */
export function shortcutKeys(
  entry: Pick<ShortcutBinding, "keys" | "macKeys">,
  mac = isMacPlatform(),
): string[][] {
  return (mac && entry.macKeys) || entry.keys;
}

/** The registry binding for an id. */
export function shortcut(id: ShortcutId): ShortcutBinding {
  const found = BINDING_BY_ID.get(id);
  if (!found) throw new Error(`Unknown shortcut ${id}`);
  return found;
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
  sequences?: ShortcutBinding["sequences"],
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
