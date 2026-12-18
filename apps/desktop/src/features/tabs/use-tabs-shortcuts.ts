import { listen } from "@tauri-apps/api/event";
import { useEffect, useEffectEvent } from "react";
import { z } from "zod";
import { lazySchema } from "@/lib/api/lazy-schema";
import {
  isCloseTabShortcut,
  isNewTerminalShortcut,
  isOpenTerminalShortcut,
  tabSwitchShortcutIndex,
} from "@/features/tabs/terminal/terminal-keys";

export const TABS_SHORTCUT_EVENT = "ticketd://tabs-shortcut";

const tabsShortcutSchema = lazySchema(() =>
  z.enum([
    "command-palette",
    "open-terminal",
    "new-terminal",
    "close-tab",
    "select-tab-1",
    "select-tab-2",
    "select-tab-3",
    "select-tab-4",
    "select-tab-5",
    "select-tab-6",
    "select-tab-7",
    "select-tab-8",
    "select-tab-9",
  ]),
);

export type TabsShortcutCommand = z.infer<typeof tabsShortcutSchema>;

const BLOCKING_LAYER =
  '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]:not([data-state="closed"]), [role="menu"]:not([data-state="closed"]), [role="listbox"]:not([data-state="closed"])';

function subscribeNativeTabsShortcut(
  handler: (command: TabsShortcutCommand) => void,
): () => void {
  let active = true;
  let unlisten: (() => void) | null = null;
  void Promise.resolve()
    .then(() =>
      listen<unknown>(TABS_SHORTCUT_EVENT, ({ payload }) => {
        if (!active) return;
        const parsed = tabsShortcutSchema.safeParse(payload);
        if (parsed.success) {
          handler(parsed.data);
        }
      }),
    )
    .then(
      (dispose) => {
        if (!active) {
          dispose();
        } else {
          unlisten = dispose;
        }
      },
      () => {},
    );
  return () => {
    active = false;
    unlisten?.();
  };
}

/**
 * Listens for host-forwarded native menu shortcuts (e.g. `⌘K` when an isolated
 * Browser child webview holds OS focus) and invokes `onTrigger` when no modal
 * overlay blocks it.
 */
export function useNativeTabsShortcut(
  command: TabsShortcutCommand,
  onTrigger: () => void,
  enabled = true,
) {
  const handleCommand = useEffectEvent((incoming: TabsShortcutCommand) => {
    if (incoming !== command) return;
    if (document.querySelector(BLOCKING_LAYER)) return;
    onTrigger();
  });

  useEffect(() => {
    if (!enabled) return;
    return subscribeNativeTabsShortcut(handleCommand);
  }, [enabled]);
}

/**
 * Shared Tabs & Terminal keyboard shortcuts for any open Main object
 * (Chat, Ticket, or Plan):
 * - `⌃\`` (`Ctrl+Backquote`): open/focus a Terminal tab (or create one)
 * - `⌘T` / `Ctrl+T`: open a new Terminal tab
 * - `⌘W` / `Ctrl+W`: close the active tab while the Tabs panel is open
 * - `⌘1–9` / `Ctrl+1–9`: switch to tab 1–9 while the Tabs panel is open
 *
 * Also receives host-forwarded `"ticketd://tabs-shortcut"` events emitted by
 * native menu accelerators when an isolated Browser child webview has OS focus.
 */
export function useTabsShortcuts({
  enabled,
  panelOpen,
  hasActiveTab,
  tabCount,
  onOpenTerminal,
  onNewTerminal,
  onCloseActiveTab,
  onSelectTabIndex,
}: {
  enabled: boolean;
  panelOpen: boolean;
  hasActiveTab: boolean;
  tabCount: number;
  onOpenTerminal: () => void;
  onNewTerminal: () => void;
  onCloseActiveTab: () => void;
  onSelectTabIndex: (index: number) => void;
}) {
  const handleKeyDown = useEffectEvent((event: KeyboardEvent) => {
    if (
      event.defaultPrevented ||
      event.isComposing ||
      event.keyCode === 229 ||
      document.querySelector(BLOCKING_LAYER)
    ) {
      return;
    }

    if (isOpenTerminalShortcut(event)) {
      event.preventDefault();
      event.stopPropagation();
      onOpenTerminal();
      return;
    }

    if (isNewTerminalShortcut(event)) {
      event.preventDefault();
      event.stopPropagation();
      onNewTerminal();
      return;
    }

    if (panelOpen && hasActiveTab && isCloseTabShortcut(event)) {
      event.preventDefault();
      event.stopPropagation();
      onCloseActiveTab();
      return;
    }

    if (panelOpen && tabCount > 0) {
      const index = tabSwitchShortcutIndex(event);
      if (index !== null && index < tabCount) {
        event.preventDefault();
        event.stopPropagation();
        onSelectTabIndex(index);
      }
    }
  });

  const handleNativeShortcut = useEffectEvent(
    (command: TabsShortcutCommand) => {
      if (document.querySelector(BLOCKING_LAYER)) {
        return;
      }
      if (command === "open-terminal") {
        onOpenTerminal();
        return;
      }
      if (command === "new-terminal") {
        onNewTerminal();
        return;
      }
      if (command === "close-tab") {
        if (panelOpen && hasActiveTab) {
          onCloseActiveTab();
        }
        return;
      }
      if (command.startsWith("select-tab-")) {
        const digit = Number(command.slice("select-tab-".length));
        const index = digit - 1;
        if (panelOpen && index >= 0 && index < tabCount) {
          onSelectTabIndex(index);
        }
      }
    },
  );

  useEffect(() => {
    if (!enabled) return;
    const listener = (event: KeyboardEvent) => handleKeyDown(event);
    window.addEventListener("keydown", listener);
    const unlisten = subscribeNativeTabsShortcut(handleNativeShortcut);
    return () => {
      window.removeEventListener("keydown", listener);
      unlisten();
    };
  }, [enabled]);
}
