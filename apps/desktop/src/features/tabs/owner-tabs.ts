import { g, type GuardLike } from "@/lib/wire-guard";
import {
  githubPullRequestSchema,
  type GithubPullRequestKey,
} from "@/lib/api/github-pull-requests";
import type { PreviewTarget } from "@/features/attachments/use-attachment-preview";
import type { ChatAttachment, LocalFilePreview } from "@/features/chats/client";
import { clearMainObjectViewMemory } from "./record-tab-navigation";
import {
  attachmentTabSchema,
  browserTabSchema,
  finiteNumber,
  parsePersistedTab,
  recordTabSchema,
  terminalTabSchema,
  type BrowserTabTarget,
  type RecordTabFields,
  type TerminalTabTarget,
} from "./tab-targets";
import { isNewChat, rememberClosedChats } from "./closed-chats";
import {
  MIN_TABS_PANEL_WIDTH,
  mainObjectKey,
  mainObjectTabsStorageKey,
  readMainObjectTabs,
  readTabsPanelOpen,
  readTabsPanelWidth,
  resolveStorage,
  writeMainObjectTabs,
  writeTabsPanelOpen,
  writeTabsPanelWidth,
  type MainObjectKind,
} from "./tabs-storage";

export type { MainObjectKind } from "./tabs-storage";

/**
 * Owner tabs: the one device-local store of open tabs for a main object (a
 * Chat, ticket, or Plan). Chat-only kinds (diff, image, sent file, output,
 * background task) are more kinds of the same target, so every owner shares
 * the same verbs, persistence, and migration.
 */

export type MainObjectOwner = {
  kind: MainObjectKind;
  id: string;
  label?: string | undefined;
};

export type ChatOutput = { command: string; text: string; wrap: boolean };

export type ScreenshotPair = { stepId: string; before: string; after: string };

export type TabTarget = { title: string } &
  /** `compare` changes each time the comparison is asked for. */
  (
    | { kind: "attachment"; target: PreviewTarget; compare?: number }
    | {
        kind: "pull-request";
        request: GithubPullRequestKey;
        evidenceId?: string;
      }
    | { kind: "sent"; file: ChatAttachment }
    | { kind: "image"; path: string; src?: string }
    | {
        kind: "pictures";
        pictureId: string;
        jumpId?: number;
        pair?: ScreenshotPair;
      }
    | {
        kind: "diff";
        path: string;
        toolId?: string;
        line?: number;
        jumpId?: number;
      }
    | {
        kind: "turn-changes";
        toolId?: string;
        comparison?: string;
        evidenceId?: string;
        proposalId?: string;
        scope: string;
        path?: string;
        jumpId?: number;
      }
    | { kind: "output"; id: string; output: ChatOutput; toolId?: string }
    | { kind: "background-task"; taskId: string }
    | { kind: "document"; id: string }
    /** A Chat beside a board; `chatId` starts with `new:` until the first message makes the Chat. */
    | { kind: "chat"; chatId: string }
    /** A Design this Chat was asked for and has not saved yet. */
    | { kind: "new-design"; chatId: string }
    | {
        kind: "file";
        [releaseFileTab]?: () => void;
        [pickedFileTab]?: {
          view: LocalFilePreview;
          recording_url: string | null;
          external_id?: string | undefined;
        };
        path: string;
        line?: number | undefined;
        jumpId?: number | undefined;
      }
    | RecordTabFields
    | TerminalTabTarget
    | BrowserTabTarget
  );

export type MainObjectRecordKind = RecordTabFields["recordKind"];

export const pickedFileTab = Symbol("pickedFileTab");
export const releaseFileTab = Symbol("releaseFileTab");

export type OwnerTab = TabTarget & { key: string; preview: boolean };
export type TerminalOwnerTab = Extract<OwnerTab, { kind: "terminal" }>;
export type BrowserOwnerTab = Extract<OwnerTab, { kind: "browser" }>;

export type OwnerTabsSnapshot = {
  open: readonly OwnerTab[];
  active: string | null;
  /** This owner's own panel flag; ticket and Plan panels follow the registry's shared flag. */
  panelOpen: boolean;
  selectionVersion: number;
  /** Sibling files of the active tab's chat message, for previous/next (never persisted). */
  messageFiles: readonly TabTarget[];
  /** Terminal ids from a previous session still waiting for their shell to be respawned. */
  restoring: readonly string[];
};

export type MainObjectPanelSnapshot = { open: boolean; width: number };

/** A saved Terminal tab that needs a shell again after a relaunch. */
export type SavedTerminal = {
  tabId: string;
  folder: string;
  title: string;
  lastTerminalId?: string | undefined;
  hiddenFromAgents?: boolean | undefined;
};

export type RestoredTerminalSyncEntry = {
  tabId: string;
  liveTerminalId: string;
  folder: string;
  title: string;
  shellName?: string | undefined;
  hiddenFromAgents?: boolean | undefined;
};

const TERMINAL_TABS_STORAGE_PREFIX = "ticketd.tabs-panel.terminals.v1:";

const EMPTY: OwnerTabsSnapshot = {
  open: [],
  active: null,
  panelOpen: false,
  selectionVersion: 0,
  messageFiles: [],
  restoring: [],
};

function targetIdentity(target: TabTarget): string {
  switch (target.kind) {
    case "attachment":
      return JSON.stringify([
        target.kind,
        "uri" in target.target ? target.target.uri : target.target.id,
      ]);
    case "sent":
      return JSON.stringify([target.kind, target.file.id]);
    case "image":
    case "file":
      return JSON.stringify([target.kind, target.path]);
    case "diff":
      return JSON.stringify([target.kind, target.path, target.toolId]);
    case "turn-changes":
      return JSON.stringify([target.kind, target.scope]);
    case "pull-request":
      return JSON.stringify([
        target.kind,
        target.request.repository,
        target.request.number,
      ]);
    case "pictures":
      return JSON.stringify([target.kind]);
    case "output":
    case "document":
      return JSON.stringify([target.kind, target.id]);
    case "chat":
    case "new-design":
      return JSON.stringify([target.kind, target.chatId]);
    case "background-task":
      return JSON.stringify([target.kind, target.taskId]);
    case "record":
      return JSON.stringify([target.kind, target.recordKind, target.id]);
    case "terminal":
      return JSON.stringify([target.kind, target.terminalId]);
    case "browser":
      return JSON.stringify([target.kind, target.browserId]);
  }
}

/** The stable key of a target: opening the same thing twice finds the same tab. */
export function tabKey(target: TabTarget): string {
  return encodeURIComponent(targetIdentity(target));
}

const sentTabSchema = g.object({
  kind: g.literal("sent"),
  title: g.string(),
  file: g.object({ id: g.string(), name: g.string(), media_type: g.string() }),
});

const imageTabSchema = g.object({
  kind: g.literal("image"),
  title: g.string(),
  path: g.string(),
  src: g.string().optional().catch(undefined),
});

const diffTabSchema = g.object({
  kind: g.literal("diff"),
  title: g.string(),
  path: g.string(),
  toolId: g.string().optional().catch(undefined),
  line: finiteNumber,
  jumpId: finiteNumber,
});

const turnChangesTabSchema = g.object({
  kind: g.literal("turn-changes"),
  title: g.string(),
  toolId: g.string().min(1).optional(),
  comparison: g.string().min(1).optional(),
  evidenceId: g.string().min(1).optional(),
  proposalId: g.string().min(1).optional(),
  scope: g.string().min(1),
  path: g.string().optional().catch(undefined),
  jumpId: finiteNumber,
});

const outputTabSchema = g.object({
  kind: g.literal("output"),
  title: g.string(),
  id: g.string(),
  output: g.object({
    command: g.string(),
    text: g.string(),
    wrap: g.boolean(),
  }),
  toolId: g.string().optional().catch(undefined),
});

const backgroundTaskTabSchema = g.object({
  kind: g.literal("background-task"),
  title: g.string(),
  taskId: g.string(),
});

const documentTabSchema = g.object({
  kind: g.literal("document"),
  title: g.string(),
  id: g.string().min(1),
});

const chatTabSchema = g.object({
  kind: g.literal("chat"),
  title: g.string(),
  chatId: g.string().min(1),
});

const newDesignTabSchema = g.object({
  kind: g.literal("new-design"),
  title: g.string(),
  chatId: g.string().min(1),
});

const fileTabSchema = g.object({
  kind: g.literal("file"),
  title: g.string(),
  path: g.string().min(1),
  line: finiteNumber,
  jumpId: finiteNumber,
});

const tabTargetSchema = g.discriminatedUnion("kind", [
  attachmentTabSchema,
  g.object({
    kind: g.literal("pull-request"),
    title: g.string(),
    request: githubPullRequestSchema,
    evidenceId: g.string().min(1).optional(),
  }),
  sentTabSchema,
  imageTabSchema,
  diffTabSchema,
  turnChangesTabSchema,
  outputTabSchema,
  backgroundTaskTabSchema,
  documentTabSchema,
  chatTabSchema,
  newDesignTabSchema,
  fileTabSchema,
  recordTabSchema,
  terminalTabSchema,
  browserTabSchema,
]);

/**
 * Terminal tabs saved before the stores shared one vocabulary named the stable
 * identity `tabId` and the folder `folder`. The live PTY `terminalId` was never
 * saved, so a saved `tabId` means the old shape.
 */
function upgradeLegacyTerminal(raw: unknown): unknown {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return raw;
  const candidate = raw as Record<string, unknown>;
  if (candidate.kind !== "terminal" || !("tabId" in candidate)) return raw;
  const { tabId, folder, ...rest } = candidate;
  delete rest.terminalId;
  return { ...rest, terminalId: tabId, cwd: folder };
}

/** Parses one saved tab; unknown kinds and invalid entries return `null`. */
export function parseTabTarget(raw: unknown): TabTarget | null {
  return parsePersistedTab<TabTarget>(
    tabTargetSchema as GuardLike<TabTarget>,
    upgradeLegacyTerminal(raw),
  );
}

/** What is written to disk: no key or preview flag, and the live PTY becomes the reattach hint. */
function savedTarget(tab: OwnerTab): TabTarget {
  const target: Record<string, unknown> = { ...tab };
  delete target.key;
  delete target.preview;
  if (tab.kind === "terminal") {
    const last = tab.liveTerminalId ?? tab.lastTerminalId;
    delete target.liveTerminalId;
    if (last) target.lastTerminalId = last;
  }
  return target as TabTarget;
}

function legacyTerminalsKey(objectKey: string): string {
  return `${TERMINAL_TABS_STORAGE_PREFIX}${objectKey}`;
}

/**
 * Terminal tabs used to keep a second list (`ticketd.tabs-panel.terminals.v1:`)
 * beside the tab list. Reads it as plain saved terminals so they migrate into
 * the tab list.
 */
function readLegacyTerminals(
  objectKey: string,
  storage: Storage | null,
): SavedTerminal[] {
  if (!storage) return [];
  try {
    const raw = storage.getItem(legacyTerminalsKey(objectKey));
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    const list = (parsed as { tabs?: unknown } | null)?.tabs;
    if (!Array.isArray(list)) return [];
    const seen = new Set<string>();
    const found: (SavedTerminal & { order: number })[] = [];
    for (const item of list) {
      if (!item || typeof item !== "object" || Array.isArray(item)) continue;
      const entry = item as Record<string, unknown>;
      const tabId = typeof entry.tabId === "string" ? entry.tabId.trim() : "";
      const folder =
        typeof entry.folder === "string" ? entry.folder.trim() : "";
      const order =
        typeof entry.order === "number" && Number.isFinite(entry.order)
          ? entry.order
          : null;
      if (!tabId || !folder || order === null || seen.has(tabId)) continue;
      seen.add(tabId);
      found.push({
        tabId,
        folder,
        order,
        title: typeof entry.title === "string" ? entry.title : "",
        ...(typeof entry.lastTerminalId === "string" &&
          entry.lastTerminalId.trim() && {
            lastTerminalId: entry.lastTerminalId,
          }),
        ...(entry.hiddenFromAgents === true && { hiddenFromAgents: true }),
      });
    }
    found.sort((a, b) => a.order - b.order);
    return found;
  } catch {
    return [];
  }
}

function isRestorable(tab: OwnerTab): tab is TerminalOwnerTab {
  return tab.kind === "terminal" && !tab.liveTerminalId && Boolean(tab.cwd);
}

function hydrate(objectKey: string, storage: Storage | undefined) {
  const store = resolveStorage(storage);
  const restored = readMainObjectTabs(
    objectKey,
    parseTabTarget,
    tabKey,
    storage,
  );
  const legacy = readLegacyTerminals(objectKey, store);
  if (!restored && legacy.length === 0) return { state: EMPTY, legacy: false };

  const open: OwnerTab[] =
    restored?.tabs.map((entry) => ({
      ...entry.target,
      key: entry.key,
      preview: entry.preview,
    })) ?? [];
  for (const saved of legacy) {
    const index = open.findIndex(
      (tab) => tab.kind === "terminal" && tab.terminalId === saved.tabId,
    );
    const existing = index >= 0 ? (open[index] as TerminalOwnerTab) : null;
    const merged: TerminalTabTarget & { title: string } = {
      ...(existing ?? { kind: "terminal", terminalId: saved.tabId }),
      kind: "terminal",
      terminalId: saved.tabId,
      title: existing?.title ?? saved.title,
      cwd: saved.folder,
      ...(saved.lastTerminalId && { lastTerminalId: saved.lastTerminalId }),
      ...(saved.hiddenFromAgents && { hiddenFromAgents: true }),
    };
    const tab: OwnerTab = {
      ...merged,
      key: existing?.key ?? tabKey(merged),
      preview: false,
    };
    if (index >= 0) open[index] = tab;
    else open.push(tab);
  }
  const active =
    restored?.active && open.some((tab) => tab.key === restored.active)
      ? restored.active
      : (open[0]?.key ?? null);
  return {
    legacy: legacy.length > 0,
    state: {
      open,
      active,
      panelOpen: restored?.open ?? false,
      selectionVersion: 0,
      messageFiles: [],
      restoring: open.filter(isRestorable).map((tab) => tab.terminalId),
    } satisfies OwnerTabsSnapshot,
  };
}

/** An `update` that renames a tab (and changes nothing when the title is the same). */
export function retitled(title: string) {
  return (tab: OwnerTab): OwnerTab =>
    tab.title === title ? tab : { ...tab, title };
}

/** A new preview tab opens right after the active tab, not at the end. */
function insertAfterActive(
  open: readonly OwnerTab[],
  active: string | null,
  tab: OwnerTab,
): OwnerTab[] {
  const index = open.findIndex((item) => item.key === active);
  if (index < 0) return [...open, tab];
  return [...open.slice(0, index + 1), tab, ...open.slice(index + 1)];
}

function createOwnerTabs(
  owner: MainObjectOwner,
  onOpenPanel: () => void,
  storage?: Storage,
) {
  const objectKey = mainObjectKey(owner.kind, owner.id);
  const hydrated = hydrate(objectKey, storage);
  let state = hydrated.state;
  let legacyPending = hydrated.legacy;
  let restoreClaimed = false;
  let nextJump = 0;
  for (const tab of state.open) {
    if (
      (tab.kind === "diff" ||
        tab.kind === "file" ||
        tab.kind === "turn-changes") &&
      tab.jumpId &&
      tab.jumpId > nextJump
    ) {
      nextJump = tab.jumpId;
    }
  }
  const messageFilesByKey = new Map<string, readonly TabTarget[]>();
  const listeners = new Set<() => void>();
  // New Chats closed in these Tabs, latest last: their drafts are still held.
  let closedNew: string[] = [];
  const newChats = (tabs: readonly OwnerTab[]) =>
    tabs.flatMap((tab) =>
      tab.kind === "chat" && isNewChat(tab.chatId) ? [tab.chatId] : [],
    );

  function persist(next: OwnerTabsSnapshot) {
    const tabs = next.open.filter(
      (tab) =>
        tab.kind !== "pictures" && !(tab.kind === "file" && tab[pickedFileTab]),
    );
    writeMainObjectTabs(
      objectKey,
      {
        // A Chat and a board remember their own panel; ticket and Plan panels follow the shared flag.
        open:
          owner.kind === "chat" || owner.kind === "board"
            ? next.panelOpen
            : next.open.length > 0,
        active: tabs.some((tab) => tab.key === next.active)
          ? next.active
          : null,
        tabs: tabs.map((tab) => ({
          key: tab.key,
          preview: tab.preview,
          target: savedTarget(tab),
        })),
      },
      storage,
    );
    if (legacyPending) {
      legacyPending = false;
      try {
        resolveStorage(storage)?.removeItem(legacyTerminalsKey(objectKey));
      } catch {
        // Ignore storage failures cleanly.
      }
    }
  }

  function notify() {
    for (const listener of listeners) listener();
  }

  function publish(next: OwnerTabsSnapshot) {
    if (owner.kind === "board") {
      rememberClosedChats(owner.id, state.open, next.open, storage);
    }
    const open = newChats(next.open);
    closedNew = [...closedNew, ...newChats(state.open)].filter(
      (id) => !open.includes(id),
    );
    const retained = new Set(
      next.open.map((tab) => tab.kind === "file" && tab[releaseFileTab]),
    );
    for (const tab of state.open) {
      if (
        tab.kind === "file" &&
        tab[releaseFileTab] &&
        !retained.has(tab[releaseFileTab])
      )
        tab[releaseFileTab]();
    }
    state = next;
    persist(next);
    notify();
  }

  function messageFilesFor(active: string | null) {
    return active ? (messageFilesByKey.get(active) ?? EMPTY.messageFiles) : [];
  }

  function reopen(
    open: readonly OwnerTab[],
    active: string,
    messageFiles: readonly TabTarget[],
  ) {
    publish({
      ...state,
      open,
      active,
      panelOpen: true,
      selectionVersion: state.selectionVersion + 1,
      messageFiles,
    });
    onOpenPanel();
    return active;
  }

  /** Publishes a shortened tab list, keeping the selection version. */
  function shrink(open: readonly OwnerTab[], active: string | null) {
    publish({ ...state, open, active, messageFiles: messageFilesFor(active) });
  }

  return {
    owner,
    snapshot: () => state,
    closedNewChats: (): readonly string[] => closedNew,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    /**
     * Opens (or re-selects) a tab and makes it active. A tab opens as the
     * owner's one italic preview unless `keep` is set; Terminals are always
     * kept. Returns the tab key.
     */
    open(
      target: TabTarget,
      options?: { keep?: boolean; messageFiles?: readonly TabTarget[] },
    ): string {
      const key = tabKey(target);
      const given = options?.messageFiles ?? state.messageFiles;
      const files = given.length > 0 ? given : [target];
      messageFilesByKey.set(key, files);
      const nextTarget: TabTarget =
        ((target.kind === "diff" || target.kind === "file") &&
          target.line !== undefined) ||
        (target.kind === "turn-changes" && target.path !== undefined) ||
        target.kind === "pictures"
          ? { ...target, jumpId: ++nextJump }
          : target;
      const existingIndex = state.open.findIndex((tab) => tab.key === key);
      if (existingIndex >= 0) {
        const existing = state.open[existingIndex]!;
        const updated: OwnerTab = {
          ...nextTarget,
          key,
          preview: options?.keep ? false : existing.preview,
        };
        return reopen(
          state.open.map((tab, index) =>
            index === existingIndex ? updated : tab,
          ),
          key,
          files,
        );
      }
      const preview = target.kind === "terminal" ? false : !options?.keep;
      const nextTab: OwnerTab = { ...nextTarget, key, preview };
      if (!preview) return reopen([...state.open, nextTab], key, files);
      const previewIndex = state.open.findIndex((tab) => tab.preview);
      const open =
        previewIndex >= 0
          ? state.open.map((tab, index) =>
              index === previewIndex ? nextTab : tab,
            )
          : insertAfterActive(state.open, state.active, nextTab);
      return reopen(open, key, files);
    },
    /** Turns an italic preview tab into a kept tab. */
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
          messageFiles: EMPTY.messageFiles,
        });
        return;
      }
      if (!state.open.some((tab) => tab.key === key)) return;
      publish({
        ...state,
        active: key,
        panelOpen: true,
        selectionVersion: state.selectionVersion + 1,
        messageFiles: messageFilesFor(key),
      });
      onOpenPanel();
    },
    /** Replaces one tab with what `updater` returns; returning the same tab changes nothing. */
    update(key: string, updater: (tab: OwnerTab) => OwnerTab) {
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
    close(key: string) {
      const index = state.open.findIndex((tab) => tab.key === key);
      if (index === -1) return;
      const open = state.open.filter((tab) => tab.key !== key);
      const active =
        state.active === key
          ? (open[index]?.key ?? open[index - 1]?.key ?? null)
          : state.active;
      shrink(open, active);
    },
    /** Keeps only `key` (or closes every tab when `key` is null). */
    closeOthers(key: string | null) {
      const open = state.open.filter((tab) => tab.key === key);
      if (open.length === state.open.length) return;
      const active =
        state.active && open.some((tab) => tab.key === state.active)
          ? state.active
          : (open[0]?.key ?? null);
      shrink(open, active);
    },
    /** Closes the tabs after `key` (or every tab when `key` is null). */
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
      shrink(open, active);
    },
    setPanelOpen(panelOpen: boolean) {
      if (state.panelOpen === panelOpen) return;
      publish({ ...state, panelOpen });
    },
    togglePanel() {
      publish({ ...state, panelOpen: !state.panelOpen });
    },
    /** Puts `target` where the tab `key` is, without selecting or opening anything. */
    replace(key: string, target: TabTarget) {
      const next = tabKey(target);
      if (!state.open.some((tab) => tab.key === key)) return;
      publish({
        ...state,
        open: state.open.map((tab) =>
          tab.key === key
            ? { ...target, key: next, preview: tab.preview }
            : tab,
        ),
        active: state.active === key ? next : state.active,
      });
    },
    /**
     * Hands out the Terminal tabs saved by an earlier session, once. Whoever
     * receives them respawns the shells and reports back with
     * `restoreTerminals`, then `settleRestore`.
     */
    claimRestore(): SavedTerminal[] {
      if (restoreClaimed || state.restoring.length === 0) return [];
      restoreClaimed = true;
      return state.open.filter(isRestorable).map((tab) => ({
        tabId: tab.terminalId,
        folder: tab.cwd!,
        title: tab.title,
        ...(tab.lastTerminalId && { lastTerminalId: tab.lastTerminalId }),
        ...(tab.hiddenFromAgents && { hiddenFromAgents: true }),
      }));
    },
    /**
     * Applies respawned shells to their tabs (or appends missing ones) and
     * drops tabs whose folder is gone, without forcing the panel open.
     */
    restoreTerminals(
      entries: readonly RestoredTerminalSyncEntry[],
      droppedTabIds: readonly string[] = [],
    ) {
      const dropped = new Set(droppedTabIds);
      const byId = new Map(entries.map((entry) => [entry.tabId, entry]));
      const seen = new Set<string>();
      let changed = false;

      const updated: OwnerTab[] = [];
      for (const tab of state.open) {
        if (tab.kind === "terminal") {
          if (dropped.has(tab.terminalId)) {
            changed = true;
            continue;
          }
          const match = byId.get(tab.terminalId);
          if (match) {
            seen.add(match.tabId);
            const nextTab: TerminalOwnerTab = {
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
        const target: TabTarget = {
          kind: "terminal",
          terminalId: entry.tabId,
          liveTerminalId: entry.liveTerminalId,
          cwd: entry.folder,
          title: entry.title,
          ...(entry.shellName !== undefined && { shellName: entry.shellName }),
          ...(entry.hiddenFromAgents !== undefined && {
            hiddenFromAgents: entry.hiddenFromAgents,
          }),
        };
        updated.push({ ...target, key: tabKey(target), preview: false });
        changed = true;
      }

      if (!changed) return;
      const active =
        state.active && updated.some((tab) => tab.key === state.active)
          ? state.active
          : (updated[0]?.key ?? null);
      shrink(updated, active);
    },
    /** Ends the "waiting for shells" state once restore has finished or failed. */
    settleRestore() {
      if (state.restoring.length === 0) return;
      state = { ...state, restoring: [] };
      notify();
    },
  };
}

export type OwnerTabs = ReturnType<typeof createOwnerTabs>;

/**
 * Device-local registry of owner tab stores (`chat:<id>`, `ticket:<ref>`,
 * `plan:<id>`) plus the Tabs panel open state and width shared across owners.
 * Never synced across devices; ADR 0039 window history and Places stay
 * session-only outside this registry.
 */
export function createOwnerTabsRegistry(options?: { storage?: Storage }) {
  const storage = options?.storage;
  const stores = new Map<string, OwnerTabs>();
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

  function forOwner(owner: MainObjectOwner): OwnerTabs {
    const key = mainObjectKey(owner.kind, owner.id);
    let store = stores.get(key);
    if (!store) {
      store = createOwnerTabs(
        { kind: owner.kind, id: owner.id },
        () => setPanelOpen(true),
        storage,
      );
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
    forOwner,
    reset() {
      for (const store of stores.values()) {
        for (const tab of store.snapshot().open)
          if (tab.kind === "file") tab[releaseFileTab]?.();
      }
      stores.clear();
      clearMainObjectViewMemory();
    },
  };
}

export type OwnerTabsRegistry = ReturnType<typeof createOwnerTabsRegistry>;

/**
 * Counts saved Browser tabs for `owner` straight from storage, for the
 * confirmation shown before the owner is archived or trashed.
 */
export function countPersistedBrowserTabs(
  owner: MainObjectOwner,
  storage?: Storage,
): number {
  const store = resolveStorage(storage);
  if (!store) return 0;
  try {
    const raw = store.getItem(
      mainObjectTabsStorageKey(mainObjectKey(owner.kind, owner.id)),
    );
    if (!raw) return 0;
    const tabs = (JSON.parse(raw) as { tabs?: unknown } | null)?.tabs;
    if (!Array.isArray(tabs)) return 0;
    return tabs.filter(
      (item) =>
        (item as { target?: { kind?: unknown } } | null)?.target?.kind ===
        "browser",
    ).length;
  } catch {
    return 0;
  }
}

/**
 * Forgets every saved tab for `owner` (including the old Terminal list) so a
 * confirmed archive or move to Trash never restores tabs on relaunch.
 */
export function clearPersistedOwnerTabs(
  owner: MainObjectOwner,
  storage?: Storage,
): void {
  const store = resolveStorage(storage);
  if (!store) return;
  const objectKey = mainObjectKey(owner.kind, owner.id);
  try {
    store.removeItem(mainObjectTabsStorageKey(objectKey));
    store.removeItem(legacyTerminalsKey(objectKey));
  } catch {
    // Ignore storage failures cleanly.
  }
}
