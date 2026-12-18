import { useEffect, useEffectEvent } from "react";
import {
  isCloseTabShortcut,
  isNewTerminalShortcut,
  isOpenTerminalShortcut,
  tabSwitchShortcutIndex,
} from "@/features/tabs/terminal/terminal-keys";

const BLOCKING_LAYER =
  '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]:not([data-state="closed"]), [role="menu"]:not([data-state="closed"]), [role="listbox"]:not([data-state="closed"])';

/**
 * Shared Tabs & Terminal keyboard shortcuts for any open Main object
 * (Chat, Ticket, or Plan):
 * - `⌃\`` (`Ctrl+Backquote`): open/focus a Terminal tab (or create one)
 * - `⌘T` / `Ctrl+T`: open a new Terminal tab
 * - `⌘W` / `Ctrl+W`: close the active tab while the Tabs panel is open
 * - `⌘1–9` / `Ctrl+1–9`: switch to tab 1–9 while the Tabs panel is open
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

  useEffect(() => {
    if (!enabled) return;
    const listener = (event: KeyboardEvent) => handleKeyDown(event);
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [enabled]);
}
