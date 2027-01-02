import {
  createContext,
  useContext,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import type { Attachment } from "@/lib/api/attachments";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import {
  createOwnerTabsRegistry,
  type MainObjectKind,
  type MainObjectOwner,
  type MainObjectPanelSnapshot,
  type OwnerTab,
  type OwnerTabs,
  type TabTarget,
  type OwnerTabsRegistry,
} from "./owner-tabs";
import type { OwnerTabsRuntimeOptions } from "./owner-tabs-runtime";
import type { RecordTabTarget } from "./record-tab-navigation";
import { DEFAULT_TABS_PANEL_WIDTH } from "./tabs-storage";

export type MainObjectTabStageProps = {
  owner: MainObjectOwner;
  tab: OwnerTab;
  active: boolean;
  store: OwnerTabs;
};

export type MainObjectNewTabSlotProps = {
  owner: MainObjectOwner;
  store?: OwnerTabs | undefined;
  openPanel: () => void;
};

export type MainObjectTabStageRenderer = (
  props: MainObjectTabStageProps,
) => ReactNode;

export type MainObjectNewTabControlRenderer = (
  props: MainObjectNewTabSlotProps,
) => ReactNode;

export type MainObjectRecordTabContext = {
  projects: Project[];
  plans: Plan[];
  onPromoteRecord: (target: RecordTabTarget) => void;
};

/**
 * Pluggable extension slots on `MainObjectTabsProvider`. Terminal and Browser
 * tabs are built in (`useOwnerTabsRuntime`); these let a host add or replace
 * the stage of any tab kind and the new-tab control.
 */
export type MainObjectTabsExtensions = {
  renderNewTabControl?: MainObjectNewTabControlRenderer | undefined;
  stageRenderers?:
    Partial<Record<TabTarget["kind"], MainObjectTabStageRenderer>> | undefined;
  recordContext?: MainObjectRecordTabContext | undefined;
  hasRunningTerminal?: ((owner: MainObjectOwner) => boolean) | undefined;
  emptyState?: ReactNode | undefined;
};

export type MainObjectTabsContextValue = {
  registry: OwnerTabsRegistry;
  extensions: MainObjectTabsExtensions;
  runtime?: OwnerTabsRuntimeOptions | undefined;
};

export const EMPTY_EXTENSIONS: MainObjectTabsExtensions = {};

export const MainObjectTabsContext =
  createContext<MainObjectTabsContextValue | null>(null);

const FALLBACK_PANEL: MainObjectPanelSnapshot = {
  open: false,
  width: DEFAULT_TABS_PANEL_WIDTH,
};
const noopSubscribe = () => () => {};

export function useOptionalMainObjectTabs(): MainObjectTabsContextValue | null {
  return useContext(MainObjectTabsContext);
}

/**
 * Returns the nearest `MainObjectTabsProvider` registry, or creates a local
 * device-backed fallback when a main object is rendered standalone in tests.
 */
export function useMainObjectTabs(): MainObjectTabsContextValue {
  const ctx = useContext(MainObjectTabsContext);
  const [fallbackRegistry] = useState(() => createOwnerTabsRegistry());
  return useMemo(
    () => ctx ?? { registry: fallbackRegistry, extensions: EMPTY_EXTENSIONS },
    [ctx, fallbackRegistry],
  );
}

/** Subscribes to the shared Tabs panel open/closed state and preferred width. */
export function useMainObjectPanelState(
  context: MainObjectTabsContextValue | null,
): MainObjectPanelSnapshot {
  return useSyncExternalStore(
    context ? context.registry.subscribePanel : noopSubscribe,
    context ? context.registry.panelSnapshot : () => FALLBACK_PANEL,
  );
}

/** Returns the persisted per-main-object tab store for `(kind, id)`. */
export function useMainObjectTabStore(
  kind: MainObjectKind,
  id: string,
): OwnerTabs {
  const { registry } = useMainObjectTabs();
  return useMemo(() => registry.forOwner({ kind, id }), [registry, kind, id]);
}

export type MainObjectAttachmentOpener = (
  attachment: Attachment,
  /** `compare` shows it against its version before. */
  options?: { keep?: boolean; compare?: boolean },
) => void;

/**
 * Provided by Ticket and Plan main objects so clicking an attachment in
 * TicketFiles or PlanFiles opens a read-only File preview tab in that main
 * object's Tabs panel rather than a modal lightbox.
 */
export const MainObjectAttachmentOpenerContext =
  createContext<MainObjectAttachmentOpener | null>(null);

export function useMainObjectAttachmentOpener(): MainObjectAttachmentOpener | null {
  return useContext(MainObjectAttachmentOpenerContext);
}
