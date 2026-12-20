import { z } from "zod";
import type { PreviewTarget } from "@/features/attachments/use-attachment-preview";
import { clearMainObjectViewMemory } from "./record-tab-navigation";
import {
  attachmentTabSchema,
  browserTabSchema,
  createBrowserTarget,
  createTerminalTarget,
  finiteNumber,
  formatBrowserTabTitle,
  parsePersistedTab,
  recordTabSchema,
  terminalTabSchema,
  type BrowserTabTarget,
  type RecordTabFields,
  type TerminalTabTarget,
} from "./tab-targets";
import {
  MIN_TABS_PANEL_WIDTH,
  mainObjectKey,
  readMainObjectTabs,
  readTabsPanelOpen,
  readTabsPanelWidth,
  writeMainObjectTabs,
  writeTabsPanelOpen,
  writeTabsPanelWidth,
  type MainObjectKind,
} from "./tabs-storage";

export type { MainObjectKind } from "./tabs-storage";
export { formatBrowserTabTitle };

export type MainObjectOwner = {
  kind: MainObjectKind;
  id: string;
  label?: string | undefined;
};

export type MainObjectRecordKind = "ticket" | "plan" | "document";

/**
 * Extensible union of tab targets owned by a main object (Chat, Ticket, Plan).
 * File & attachment previews land in T-UB763 / T-UB774; `record` (T-UB772),
 * `terminal` (T-UB775/T-UB776), and `browser` (T-UB767) plug directly into the
 * same persisted per-object tab store.
 */
export type MainObjectTabTarget = { title: string } & (
  | { kind: "attachment"; target: PreviewTarget }
  | {
      kind: "file";
      path: string;
      line?: number | undefined;
      jumpId?: number | undefined;
    }
  | RecordTabFields
  | TerminalTabTarget
  | BrowserTabTarget
);

export type MainObjectTerminalTab = Extract<
  MainObjectTab,
  { kind: "terminal" }
>;
export type MainObjectBrowserTab = Extract<MainObjectTab, { kind: "browser" }>;

/** Creates a fresh kept terminal tab target for a Ticket or Plan main object. */
export const createMainObjectTerminalTarget = createTerminalTarget;

/** Creates a fresh kept Browser tab target for a Ticket or Plan main object. */
export const createMainObjectBrowserTarget = createBrowserTarget;

export type RestoredTerminalSyncEntry = {
  tabId: string;
  liveTerminalId: string;
  folder: string;
  title: string;
  shellName?: string | undefined;
  hiddenFromAgents?: boolean | undefined;
};

export type MainObjectTab = MainObjectTabTarget & {
  key: string;
  preview: boolean;
};

export type MainObjectTabSnapshot = {
  open: readonly MainObjectTab[];
  active: string | null;
  selectionVersion: number;
};

export type MainObjectPanelSnapshot = {
  open: boolean;
  width: number;
};

const EMPTY_TABS: MainObjectTabSnapshot = {
  open: [],
  active: null,
  selectionVersion: 0,
};

/** A new preview tab opens right after the active tab, not at the end. */
function insertAfterActive(
  open: readonly MainObjectTab[],
  active: string | null,
  tab: MainObjectTab,
): MainObjectTab[] {
  const index = open.findIndex((item) => item.key === active);
  if (index < 0) return [...open, tab];
  return [...open.slice(0, index + 1), tab, ...open.slice(index + 1)];
}

function targetIdentity(target: MainObjectTabTarget): string {
  switch (target.kind) {
    case "attachment":
      return JSON.stringify([
        target.kind,
        "uri" in target.target ? target.target.uri : target.target.id,
      ]);
    case "file":
      return JSON.stringify([target.kind, target.path]);
    case "record":
      return JSON.stringify([target.kind, target.recordKind, target.id]);
    case "terminal":
      return JSON.stringify([target.kind, target.terminalId]);
    case "browser":
      return JSON.stringify([target.kind, target.browserId]);
  }
}

export function mainObjectTabKey(target: MainObjectTabTarget): string {
  return encodeURIComponent(targetIdentity(target));
}

function stripTabFields(tab: MainObjectTab): MainObjectTabTarget {
  const copy: Record<string, unknown> = { ...tab };
  delete copy.key;
  delete copy.preview;
  // Live PTY IDs do not survive app quit; fresh shells restore via terminal-restore.ts.
  if (tab.kind === "terminal") {
    delete copy.liveTerminalId;
  }
  return copy as MainObjectTabTarget;
}

const fileTabSchema = z.object({
  kind: z.literal("file"),
  title: z.string(),
  path: z.string().min(1),
  line: finiteNumber,
  jumpId: finiteNumber,
});

const mainObjectTabTargetSchema = z.discriminatedUnion("kind", [
  attachmentTabSchema,
  fileTabSchema,
  recordTabSchema,
  terminalTabSchema,
  browserTabSchema,
]);

/** Parses one persisted tab; unknown kinds and invalid entries return `null`. */
export function parseMainObjectTabTarget(
  raw: unknown,
): MainObjectTabTarget | null {
  return parsePersistedTab<MainObjectTabTarget>(
    mainObjectTabTargetSchema as z.ZodType<MainObjectTabTarget>,
    raw,
  );
}

function hydrateTabs(
  objectKey: string,
  storage: Storage | undefined,
): MainObjectTabSnapshot {
  const restored = readMainObjectTabs(
    objectKey,
    parseMainObjectTabTarget,
    mainObjectTabKey,
    storage,
  );
  if (!restored) return EMPTY_TABS;
  return {
    open: restored.tabs.map((entry) => ({
      ...entry.target,
      key: entry.key,
      preview: entry.preview,
    })),
    active: restored.active,
    selectionVersion: 0,
  };
}

function createObjectTabStore(
  objectKey: string,
  onOpenPanel: () => void,
  storage?: Storage,
) {
  let state = hydrateTabs(objectKey, storage);
  let nextJump = 0;
  for (const tab of state.open) {
    if (tab.kind === "file" && tab.jumpId && tab.jumpId > nextJump) {
      nextJump = tab.jumpId;
    }
  }
  const listeners = new Set<() => void>();

  function persist(next: MainObjectTabSnapshot) {
    writeMainObjectTabs(
      objectKey,
      {
        open: next.open.length > 0,
        active: next.active,
        tabs: next.open.map((tab) => ({
          key: tab.key,
          preview: tab.preview,
          target: stripTabFields(tab),
        })),
      },
      storage,
    );
  }

  function publish(next: MainObjectTabSnapshot) {
    state = next;
    persist(next);
    for (const listener of listeners) listener();
  }

  return {
    objectKey,
    snapshot: () => state,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    open(target: MainObjectTabTarget, options?: { keep?: boolean }) {
      const key = mainObjectTabKey(target);
      const nextTarget: MainObjectTabTarget =
        target.kind === "file" && target.line !== undefined
          ? { ...target, jumpId: ++nextJump }
          : target;
      const existingIndex = state.open.findIndex((tab) => tab.key === key);
      if (existingIndex >= 0) {
        const existing = state.open[existingIndex]!;
        const updated: MainObjectTab = {
          ...nextTarget,
          key,
          preview: options?.keep ? false : existing.preview,
        };
        const open = state.open.map((tab, index) =>
          index === existingIndex ? updated : tab,
        );
        publish({
          open,
          active: key,
          selectionVersion: state.selectionVersion + 1,
        });
        onOpenPanel();
        return key;
      }

      const preview = target.kind === "terminal" ? false : !options?.keep;
      const nextTab: MainObjectTab = { ...nextTarget, key, preview };
      if (!preview) {
        publish({
          open: [...state.open, nextTab],
          active: key,
          selectionVersion: state.selectionVersion + 1,
        });
        onOpenPanel();
        return key;
      }
      const previewIndex = state.open.findIndex((tab) => tab.preview);
      const open =
        previewIndex >= 0
          ? state.open.map((tab, index) =>
              index === previewIndex ? nextTab : tab,
            )
          : insertAfterActive(state.open, state.active, nextTab);
      publish({
        open,
        active: key,
        selectionVersion: state.selectionVersion + 1,
      });
      onOpenPanel();
      return key;
    },
    keep(key: string) {
      const target = state.open.find((tab) => tab.key === key);
      if (!target || !target.preview) return;
      publish({
        ...state,
        open: state.open.map((tab) =>
          tab.key === key ? { ...tab, preview: false } : tab,
        ),
      });
    },
    select(key: string | null) {
      if (key === null) {
        if (state.active === null) return;
        publish({
          ...state,
          active: null,
          selectionVersion: state.selectionVersion + 1,
        });
        return;
      }
      if (!state.open.some((tab) => tab.key === key)) return;
      publish({
        ...state,
        active: key,
        selectionVersion: state.selectionVersion + 1,
      });
      onOpenPanel();
    },
    update(key: string, updater: (tab: MainObjectTab) => MainObjectTab) {
      const index = state.open.findIndex((tab) => tab.key === key);
      if (index === -1) return;
      const current = state.open[index]!;
      const next = updater(current);
      if (next === current) return;
      publish({
        ...state,
        open: state.open.map((tab, i) => (i === index ? next : tab)),
      });
    },
    /**
     * Applies relaunch-restored terminal shells to existing tabs or appends
     * missing restored tabs without forcing the Tabs panel open.
     */
    restoreTerminals(
      entries: readonly RestoredTerminalSyncEntry[],
      droppedTabIds: readonly string[] = [],
    ) {
      const dropped = new Set(droppedTabIds);
      const byId = new Map(entries.map((entry) => [entry.tabId, entry]));
      const seen = new Set<string>();
      let changed = false;

      const updated: MainObjectTab[] = [];
      for (const tab of state.open) {
        if (tab.kind === "terminal") {
          if (dropped.has(tab.terminalId)) {
            changed = true;
            continue;
          }
          const match = byId.get(tab.terminalId);
          if (match) {
            seen.add(match.tabId);
            const nextTab: MainObjectTerminalTab = {
              ...tab,
              liveTerminalId: match.liveTerminalId,
              cwd: match.folder,
              title: match.title,
              ...(match.shellName !== undefined && {
                shellName: match.shellName,
              }),
              ...(match.hiddenFromAgents !== undefined && {
                hiddenFromAgents: match.hiddenFromAgents,
              }),
            };
            if (
              nextTab.liveTerminalId !== tab.liveTerminalId ||
              nextTab.cwd !== tab.cwd ||
              nextTab.title !== tab.title ||
              nextTab.shellName !== tab.shellName ||
              nextTab.hiddenFromAgents !== tab.hiddenFromAgents
            ) {
              changed = true;
            }
            updated.push(nextTab);
            continue;
          }
        }
        updated.push(tab);
      }

      for (const entry of entries) {
        if (seen.has(entry.tabId)) continue;
        const target = createMainObjectTerminalTarget({
          terminalId: entry.tabId,
          liveTerminalId: entry.liveTerminalId,
          cwd: entry.folder,
          title: entry.title,
          shellName: entry.shellName,
          hiddenFromAgents: entry.hiddenFromAgents,
        });
        updated.push({
          ...target,
          key: mainObjectTabKey(target),
          preview: false,
        });
        changed = true;
      }

      if (!changed) return;
      const active =
        state.active && updated.some((tab) => tab.key === state.active)
          ? state.active
          : (updated[0]?.key ?? null);
      publish({
        open: updated,
        active,
        selectionVersion: state.selectionVersion,
      });
    },
    close(key: string) {
      const index = state.open.findIndex((tab) => tab.key === key);
      if (index === -1) return;
      const open = state.open.filter((tab) => tab.key !== key);
      const active =
        state.active === key
          ? (open[index]?.key ?? open[index - 1]?.key ?? null)
          : state.active;
      publish({
        open,
        active,
        selectionVersion: state.selectionVersion,
      });
    },
    closeOthers(key: string | null) {
      const open = state.open.filter((tab) => tab.key === key);
      if (open.length === state.open.length) return;
      const active =
        state.active && open.some((tab) => tab.key === state.active)
          ? state.active
          : (open[0]?.key ?? null);
      publish({
        open,
        active,
        selectionVersion: state.selectionVersion,
      });
    },
    closeToRight(key: string | null) {
      const at =
        key === null ? -1 : state.open.findIndex((tab) => tab.key === key);
      if (key !== null && at === -1) return;
      const open = state.open.slice(0, at + 1);
      if (open.length === state.open.length) return;
      const active =
        state.active && open.some((tab) => tab.key === state.active)
          ? state.active
          : key;
      publish({
        open,
        active,
        selectionVersion: state.selectionVersion,
      });
    },
  };
}

export type MainObjectTabStore = ReturnType<typeof createObjectTabStore>;

/**
 * Device-local registry of per-main-object tab stores (`chat:<id>`,
 * `ticket:<ref>`, `plan:<id>`) plus shared panel open/closed state and width
 * across main objects. Never synced across devices; ADR 0039 window history
 * and Places remain strictly session-only outside this registry.
 */
export function createMainObjectTabsRegistry(options?: { storage?: Storage }) {
  const storage = options?.storage;
  const stores = new Map<string, MainObjectTabStore>();
  const panelListeners = new Set<() => void>();
  let panelState: MainObjectPanelSnapshot = {
    open: readTabsPanelOpen(storage),
    width: readTabsPanelWidth(storage),
  };

  function publishPanel(next: MainObjectPanelSnapshot) {
    if (panelState.open === next.open && panelState.width === next.width) {
      return;
    }
    panelState = next;
    writeTabsPanelOpen(next.open, storage);
    writeTabsPanelWidth(next.width, storage);
    for (const listener of panelListeners) listener();
  }

  function setPanelOpen(open: boolean) {
    if (panelState.open === open) return;
    publishPanel({ ...panelState, open });
  }

  function togglePanel() {
    setPanelOpen(!panelState.open);
  }

  function setPanelWidth(width: number) {
    if (!Number.isFinite(width) || width <= 0) return;
    const clamped = Math.max(MIN_TABS_PANEL_WIDTH, Math.round(width));
    if (panelState.width === clamped) return;
    publishPanel({ ...panelState, width: clamped });
  }

  function forObject(kind: MainObjectKind, id: string): MainObjectTabStore {
    const key = mainObjectKey(kind, id);
    let store = stores.get(key);
    if (!store) {
      store = createObjectTabStore(key, () => setPanelOpen(true), storage);
      stores.set(key, store);
    }
    return store;
  }

  return {
    panelSnapshot: () => panelState,
    subscribePanel: (listener: () => void) => {
      panelListeners.add(listener);
      return () => {
        panelListeners.delete(listener);
      };
    },
    setPanelOpen,
    togglePanel,
    setPanelWidth,
    forObject,
    reset() {
      stores.clear();
      clearMainObjectViewMemory();
    },
  };
}

export type MainObjectTabsRegistry = ReturnType<
  typeof createMainObjectTabsRegistry
>;
