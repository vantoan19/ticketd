import { useEffect, useEffectEvent } from "react";
import {
  isCloseTabShortcut,
  isNewTerminalShortcut,
  isOpenTerminalShortcut,
  tabSwitchShortcutIndex,
} from "@/features/tabs/terminal/terminal-keys";
import {
  TABS_SHORTCUT_BLOCKING_LAYER,
  TABS_SHORTCUT_EVENT,
  subscribeNativeTabsShortcut,
  useNativeTabsShortcut,
  type TabsShortcutCommand,
} from "./native-tabs-shortcut";

export { TABS_SHORTCUT_EVENT, useNativeTabsShortcut, type TabsShortcutCommand };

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
      document.querySelector(TABS_SHORTCUT_BLOCKING_LAYER)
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
      if (document.querySelector(TABS_SHORTCUT_BLOCKING_LAYER)) {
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
