import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { DocumentNavigation } from "@/features/documents/navigation";
import type {
  MainObjectTabSnapshot,
  MainObjectTabStore,
} from "./main-object-tabs";

export type MainObjectDocumentOpenOptions = {
  title?: string | undefined;
  keep?: boolean | undefined;
};

export type MainObjectDocumentOpener = (
  documentId: string,
  options?: MainObjectDocumentOpenOptions,
) => void;

/**
 * Provided inside Chat, Ticket, and Plan main objects so clicking any Document
 * link or Details row (even one displaying a source ticket ID) opens that
 * Document in the main object's shared preview slot rather than replacing the
 * main object.
 */
export const MainObjectDocumentOpenerContext =
  createContext<MainObjectDocumentOpener | null>(null);

/**
 * Exposes the Document ID currently active in the enclosing main object's Tabs
 * panel (or `null` when the panel is closed or showing another tab kind), so
 * Details rows highlight the matching Document selection.
 */
export const ActiveMainObjectDocumentContext = createContext<string | null>(
  null,
);

export function useMainObjectDocumentOpener(): MainObjectDocumentOpener | null {
  return useContext(MainObjectDocumentOpenerContext);
}

export function useActiveMainObjectDocumentId(): string | null {
  return useContext(ActiveMainObjectDocumentContext);
}

/**
 * Opens a Document in a `MainObjectTabStore`'s shared preview slot (the same
 * single preview slot shared with files, attachments, and other records).
 */
export function openDocumentInMainObjectTab(
  store: MainObjectTabStore,
  documentId: string,
  options?: MainObjectDocumentOpenOptions,
): string {
  const title = options?.title?.trim() || "Document";
  return store.open(
    {
      kind: "record",
      recordKind: "document",
      id: documentId,
      title,
    },
    options?.keep !== undefined ? { keep: options.keep } : undefined,
  );
}

export function createMainObjectDocumentOpener(
  store: MainObjectTabStore,
  options?: {
    resolveTitle?: ((id: string) => string | undefined) | undefined;
    onOpened?: (() => void) | undefined;
  },
): MainObjectDocumentOpener {
  return (documentId, openOptions) => {
    const title =
      openOptions?.title?.trim() ||
      options?.resolveTitle?.(documentId)?.trim() ||
      "Document";
    openDocumentInMainObjectTab(store, documentId, {
      title,
      keep: openOptions?.keep,
    });
    options?.onOpened?.();
  };
}

export function activeDocumentIdFromMainObjectTabs(
  snapshot: MainObjectTabSnapshot,
  panelOpen: boolean,
): string | null {
  if (!panelOpen || !snapshot.active) return null;
  const active = snapshot.open.find((tab) => tab.key === snapshot.active);
  if (active?.kind === "record" && active.recordKind === "document") {
    return active.id;
  }
  return null;
}

const EMPTY_TAB_SNAPSHOT: MainObjectTabSnapshot = {
  open: [],
  active: null,
  selectionVersion: 0,
};
const noopSubscribe = () => () => {};

export function useActiveTabDocumentId(
  store: MainObjectTabStore | null,
  panelOpen: boolean,
): string | null {
  const snapshot = useSyncExternalStore(
    store ? store.subscribe : noopSubscribe,
    store ? store.snapshot : () => EMPTY_TAB_SNAPSHOT,
  );
  return activeDocumentIdFromMainObjectTabs(snapshot, panelOpen);
}

/**
 * Overrides `DocumentNavigation` inside an active main object so every Document
 * link, card, receipt, and Details row opens in the main object's Tabs panel
 * preview slot, while preserving outer navigation outside main objects (such as
 * the ordinary Documents library page).
 */
export function MainObjectDocumentNavigationProvider({
  openDocument,
  activeDocumentId = null,
  children,
}: {
  openDocument: MainObjectDocumentOpener | null;
  activeDocumentId?: string | null | undefined;
  children: ReactNode;
}) {
  const outerNavigation = useContext(DocumentNavigation);
  const navigateDocument = useCallback(
    (id: string) => {
      openDocument?.(id);
    },
    [openDocument],
  );
  const effectiveNavigation = openDocument ? navigateDocument : outerNavigation;
  return createElement(
    MainObjectDocumentOpenerContext.Provider,
    { value: openDocument },
    createElement(
      ActiveMainObjectDocumentContext.Provider,
      { value: openDocument ? activeDocumentId : null },
      createElement(
        DocumentNavigation.Provider,
        { value: effectiveNavigation },
        children,
      ),
    ),
  );
}
