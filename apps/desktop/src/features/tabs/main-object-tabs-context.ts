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
  createMainObjectTabsRegistry,
  type MainObjectKind,
  type MainObjectOwner,
  type MainObjectPanelSnapshot,
  type MainObjectTab,
  type MainObjectTabStore,
  type MainObjectTabTarget,
  type MainObjectTabsRegistry,
} from "./main-object-tabs";
import type { RecordTabTarget } from "./record-tab-navigation";
import { DEFAULT_TABS_PANEL_WIDTH } from "./tabs-storage";

export type MainObjectTabStageProps = {
  owner: MainObjectOwner;
  tab: MainObjectTab;
  active: boolean;
  store: MainObjectTabStore;
};

export type MainObjectNewTabSlotProps = {
  owner: MainObjectOwner;
  store?: MainObjectTabStore | undefined;
  openPanel: () => void;
};

export type MainObjectTabStageRenderer = (
  props: MainObjectTabStageProps,
) => ReactNode;

export type MainObjectNewTabControlRenderer = (
  props: MainObjectNewTabSlotProps,
) => ReactNode;

export type MainObjectTabIconResolver = (tab: MainObjectTab) => ReactNode;

export type MainObjectTabContextMenuRenderer = (props: {
  owner: MainObjectOwner;
  tab: MainObjectTab;
  store: MainObjectTabStore;
}) => ReactNode;

export type MainObjectTabLeadingContextMenuResolver = (props: {
  owner: MainObjectOwner;
  tab: MainObjectTab;
  store: MainObjectTabStore;
}) => (() => ReactNode) | undefined;

export type MainObjectTabTooltipInfo = {
  content: string;
  always?: boolean | undefined;
};

export type MainObjectTabTooltipResolver = (
  tab: MainObjectTab,
) => MainObjectTabTooltipInfo | undefined;

export type MainObjectRecordTabContext = {
  projects: Project[];
  plans: Plan[];
  onPromoteRecord: (target: RecordTabTarget) => void;
};
/**
 * Pluggable extension slots on `MainObjectTabsProvider` so downstream slices
 * (T-UB772 record tabs, T-UB775/T-UB776 Terminal, T-UB767 Browser) attach
 * without modifying Chat, Ticket, or Plan shells.
 */
export type MainObjectTabsExtensions = {
  renderNewTabControl?: MainObjectNewTabControlRenderer | undefined;
  stageRenderers?:
    | Partial<Record<MainObjectTabTarget["kind"], MainObjectTabStageRenderer>>
    | undefined;
  recordContext?: MainObjectRecordTabContext | undefined;
  tabIcon?: MainObjectTabIconResolver | undefined;
  tabTooltip?: MainObjectTabTooltipResolver | undefined;
  tabLeadingContextMenu?: MainObjectTabLeadingContextMenuResolver | undefined;
  tabContextMenu?: MainObjectTabContextMenuRenderer | undefined;
  onTabsClosed?:
    | ((props: {
        owner: MainObjectOwner;
        tabs: readonly MainObjectTab[];
        store: MainObjectTabStore;
      }) => void)
    | undefined;
  onOpenTerminal?:
    | ((props: {
        owner: MainObjectOwner;
        store: MainObjectTabStore;
        folderOverride?: string | undefined;
      }) => void)
    | undefined;
  onRestoreOwner?:
    | ((props: { owner: MainObjectOwner; store: MainObjectTabStore }) => void)
    | undefined;
  hasRunningTerminal?: ((owner: MainObjectOwner) => boolean) | undefined;
  emptyState?: ReactNode | undefined;
};

export type MainObjectTabsContextValue = {
  registry: MainObjectTabsRegistry;
  extensions: MainObjectTabsExtensions;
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
  const [fallbackRegistry] = useState(() => createMainObjectTabsRegistry());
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
): MainObjectTabStore {
  const { registry } = useMainObjectTabs();
  return useMemo(() => registry.forObject(kind, id), [registry, kind, id]);
}

export type MainObjectAttachmentOpener = (
  attachment: Attachment,
  options?: { keep?: boolean },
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
