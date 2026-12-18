import { isMacPlatform } from "@/lib/platform";

export type TerminalKeyAction = "app" | "copy" | "paste" | "terminal";

export type TerminalKeyEventLike = Pick<
  KeyboardEvent,
  "key" | "code" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey"
> & {
  type?: string | undefined;
};

function hasPrimaryModifier(
  event: TerminalKeyEventLike,
  mac: boolean,
): boolean {
  return mac
    ? event.metaKey && !event.ctrlKey
    : event.ctrlKey && !event.metaKey;
}

function digitTabIndex(event: TerminalKeyEventLike): number | null {
  if (/^[1-9]$/.test(event.key)) {
    return Number(event.key) - 1;
  }
  const match = /^Digit([1-9])$/.exec(event.code);
  if (match?.[1]) {
    return Number(match[1]) - 1;
  }
  return null;
}

/** Whether the keyboard event is `⌃\`` (`Ctrl+Backquote`), on every platform. */
export function isOpenTerminalShortcut(event: TerminalKeyEventLike): boolean {
  return (
    event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    !event.shiftKey &&
    (event.code === "Backquote" || event.key === "`")
  );
}

/** Whether the keyboard event is `⌘T` (macOS) or `Ctrl+T` (Windows/Linux). */
export function isNewTerminalShortcut(
  event: TerminalKeyEventLike,
  mac = isMacPlatform(),
): boolean {
  return (
    hasPrimaryModifier(event, mac) &&
    !event.altKey &&
    !event.shiftKey &&
    event.key.toLowerCase() === "t"
  );
}

/** Whether the keyboard event is `⌘W` (macOS) or `Ctrl+W` (Windows/Linux). */
export function isCloseTabShortcut(
  event: TerminalKeyEventLike,
  mac = isMacPlatform(),
): boolean {
  return (
    hasPrimaryModifier(event, mac) &&
    !event.altKey &&
    !event.shiftKey &&
    event.key.toLowerCase() === "w"
  );
}

/** Returns the 0-based tab index (`0..8`) for `⌘1–9` / `Ctrl+1–9`, or `null`. */
export function tabSwitchShortcutIndex(
  event: TerminalKeyEventLike,
  mac = isMacPlatform(),
): number | null {
  if (!hasPrimaryModifier(event, mac) || event.altKey || event.shiftKey) {
    return null;
  }
  return digitTabIndex(event);
}

/**
 * Classifies a keyboard event while a Terminal has focus.
 *
 * A focused terminal receives every key EXCEPT:
 * - `⌘K` / `Ctrl+K` (command palette)
 * - `⌘W` / `Ctrl+W` (close active tab)
 * - `⌘T` / `Ctrl+T` (new Terminal tab)
 * - `⌃\`` (`Ctrl+Backquote`, open/focus Terminal)
 * - `⌘1–9` / `Ctrl+1–9` (switch tabs)
 * - Platform Copy/Paste (`⌘C`/`⌘V` on macOS; `Ctrl+Shift+C`/`Ctrl+Shift+V` on Windows/Linux)
 */
export function classifyTerminalKey(
  event: TerminalKeyEventLike,
  mac = isMacPlatform(),
): TerminalKeyAction {
  if (isOpenTerminalShortcut(event)) {
    return "app";
  }

  const primary = hasPrimaryModifier(event, mac);
  if (!primary || event.altKey) {
    return "terminal";
  }

  const lower = event.key.toLowerCase();
  if (!event.shiftKey) {
    if (lower === "k" || lower === "w" || lower === "t") {
      return "app";
    }
    if (digitTabIndex(event) !== null) {
      return "app";
    }
    if (mac && lower === "c") {
      return "copy";
    }
    if (mac && lower === "v") {
      return "paste";
    }
    return "terminal";
  }

  if (!mac) {
    if (lower === "c") {
      return "copy";
    }
    if (lower === "v") {
      return "paste";
    }
  }

  return "terminal";
}
