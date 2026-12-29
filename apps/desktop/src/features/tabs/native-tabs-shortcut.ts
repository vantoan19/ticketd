import { listen } from "@tauri-apps/api/event";
import { useEffect, useEffectEvent } from "react";
import { z } from "zod";
import { lazySchema } from "@/lib/api/lazy-schema";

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

export const TABS_SHORTCUT_BLOCKING_LAYER =
  '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]:not([data-state="closed"]), [role="menu"]:not([data-state="closed"]), [role="listbox"]:not([data-state="closed"])';

export function subscribeNativeTabsShortcut(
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
    if (document.querySelector(TABS_SHORTCUT_BLOCKING_LAYER)) return;
    onTrigger();
  });

  useEffect(() => {
    if (!enabled) return;
    return subscribeNativeTabsShortcut(handleCommand);
  }, [enabled]);
}
