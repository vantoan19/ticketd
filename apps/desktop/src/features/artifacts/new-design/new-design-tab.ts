import { useEffect, useEffectEvent } from "react";
import type { OwnerTabs, TabTarget } from "@/features/tabs/owner-tabs";
import { designNew } from "@/lib/api/design-new";

export const NEW_DESIGN_TITLE = "New Design";
/** The New Design conversation fits the compact reading layout beside its canvas. */
export const MIN_NEW_DESIGN_CHAT_WIDTH = 384;

export function newDesignTarget(chatId: string): TabTarget {
  return { kind: "new-design", chatId, title: NEW_DESIGN_TITLE };
}

export const NOTHING_MADE = "Closed New Design. No Artifact was created.";

const openNew = (store: OwnerTabs) =>
  new Set(
    store
      .snapshot()
      .open.flatMap((tab) => (tab.kind === "new-design" ? [tab.chatId] : [])),
  );

/**
 * Hears that a tab "New Design" went, by whatever way it was closed, and says so
 * where nothing had been made. A tab the saved Design took over answers false.
 */
export function useNewDesignClosed(
  store: OwnerTabs,
  onNothingMade: () => void,
) {
  const closed = useEffectEvent((chatId: string) => {
    void designNew.close(chatId).then(
      (nothing) => nothing && onNothingMade(),
      () => {},
    );
  });
  useEffect(() => {
    let before = openNew(store);
    return store.subscribe(() => {
      const now = openNew(store);
      for (const chatId of before) if (!now.has(chatId)) closed(chatId);
      before = now;
    });
  }, [store]);
}
