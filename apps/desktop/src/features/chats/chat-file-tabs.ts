import { createContext } from "react";
import { z } from "zod";
import type { PreviewTarget } from "@/features/attachments/use-attachment-preview";
import type { ChatAttachment } from "@/features/chats/client";
import type { RestoredTerminalSyncEntry } from "@/features/tabs/main-object-tabs";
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
} from "@/features/tabs/tab-targets";
import {
  readMainObjectTabs,
  writeMainObjectTabs,
} from "@/features/tabs/tabs-storage";

export const ActiveChatTabContext = createContext<string | null>(null);

export type ChatOutput = { command: string; text: string; wrap: boolean };

export type ChatFileTarget = { title: string } & (
  | { kind: "attachment"; target: PreviewTarget }
  | { kind: "sent"; file: ChatAttachment }
  | { kind: "image"; path: string; src?: string }
  | {
      kind: "diff";
      path: string;
      toolId?: string;
      line?: number;
      jumpId?: number;
    }
  | { kind: "output"; id: string; output: ChatOutput; toolId?: string }
  | { kind: "background-task"; taskId: string }
  | { kind: "document"; id: string }
  | RecordTabFields
  | TerminalTabTarget
  | BrowserTabTarget
);

export type ChatRecordTab = Extract<ChatFileTab, { kind: "record" }>;
export type ChatTerminalTab = Extract<ChatFileTab, { kind: "terminal" }>;
export type ChatBrowserTab = Extract<ChatFileTab, { kind: "browser" }>;

/** Creates a fresh kept Browser tab target for a Chat. */
export const createChatBrowserTarget = createBrowserTarget;

/** Creates a fresh kept terminal tab target for a Chat. */
export const createChatTerminalTarget = createTerminalTarget;

export type OpenChatFile = (
  file: ChatFileTarget,
  opener?: HTMLElement,
  messageFiles?: readonly ChatFileTarget[],
  options?: { keep?: boolean },
) => void;

/** A file tab is titled with the file name; the full path lives in its tooltip. */
export function fileTabTitle(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).pop() ?? path;
}

export function openFileLineTarget(
  path: string,
  line: number | undefined,
  open: OpenChatFile | undefined,
  opener?: HTMLElement,
) {
  if (!open) return;
  const title = fileTabTitle(path);
  open(
    { kind: "diff", title, path, ...(line !== undefined && { line }) },
    opener,
  );
}

export type ChatFileTab = ChatFileTarget & {
  key: string;
  preview: boolean;
};

export type InspectMode = "changes" | "preview" | "ticket" | "tasklog";

export function modeOfTab(tab: ChatFileTarget | undefined): InspectMode {
  if (!tab) return "changes";
  if (tab.kind === "background-task") return "tasklog";
  return tab.kind === "diff" ? "changes" : "preview";
}

/** Focuses a file preview region when present, or falls back to the panel itself. */
export function focusChatFilePreview(panel: HTMLElement | null) {
  const reader = panel?.querySelector<HTMLElement>(".attachment-preview-stage");
  (reader ?? panel)?.focus({ preventScroll: true });
}

export type Snapshot = {
  open: readonly ChatFileTab[];
  active: string | null;
  panelOpen: boolean;
  selectionVersion: number;
  messageFiles: readonly ChatFileTarget[];
};

const EMPTY: Snapshot = {
  open: [],
  active: null,
  panelOpen: false,
  selectionVersion: 0,
  messageFiles: [],
};

export function chatFileKey(file: ChatFileTarget) {
  return encodeURIComponent(fileIdentity(file));
}

function fileIdentity(file: ChatFileTarget) {
  switch (file.kind) {
    case "attachment":
      return JSON.stringify([
        file.kind,
        "uri" in file.target ? file.target.uri : file.target.id,
      ]);
    case "sent":
      return JSON.stringify([file.kind, file.file.id]);
    case "image":
      return JSON.stringify([file.kind, file.path]);
    case "diff":
      return JSON.stringify([file.kind, file.path, file.toolId]);
    case "output":
      return JSON.stringify([file.kind, file.id]);
    case "background-task":
      return JSON.stringify([file.kind, file.taskId]);
    case "document":
      return JSON.stringify([file.kind, file.id]);
    case "record":
      return JSON.stringify([file.kind, file.recordKind, file.id]);
    case "terminal":
      return JSON.stringify([file.kind, file.terminalId]);
    case "browser":
      return JSON.stringify([file.kind, file.browserId]);
  }
}

function stripTabFields(tab: ChatFileTab): ChatFileTarget {
  const target: Record<string, unknown> = { ...tab };
  delete target.key;
  delete target.preview;
  // Terminal tabs reopen as fresh shells after app relaunch rather than reattaching dead PTY IDs.
  if (tab.kind === "terminal") {
    delete target.liveTerminalId;
  }
  return target as ChatFileTarget;
}

const sentTabSchema = z.object({
  kind: z.literal("sent"),
  title: z.string(),
  file: z.object({ id: z.string(), name: z.string(), media_type: z.string() }),
});

const imageTabSchema = z.object({
  kind: z.literal("image"),
  title: z.string(),
  path: z.string(),
  src: z.string().optional().catch(undefined),
});

const diffTabSchema = z.object({
  kind: z.literal("diff"),
  title: z.string(),
  path: z.string(),
  toolId: z.string().optional().catch(undefined),
  line: finiteNumber,
  jumpId: finiteNumber,
});

const outputTabSchema = z.object({
  kind: z.literal("output"),
  title: z.string(),
  id: z.string(),
  output: z.object({
    command: z.string(),
    text: z.string(),
    wrap: z.boolean(),
  }),
  toolId: z.string().optional().catch(undefined),
});

const backgroundTaskTabSchema = z.object({
  kind: z.literal("background-task"),
  title: z.string(),
  taskId: z.string(),
});

const documentTabSchema = z.object({
  kind: z.literal("document"),
  title: z.string(),
  id: z.string().min(1),
});

const chatFileTargetSchema = z.discriminatedUnion("kind", [
  attachmentTabSchema,
  sentTabSchema,
  imageTabSchema,
  diffTabSchema,
  outputTabSchema,
  backgroundTaskTabSchema,
  documentTabSchema,
  recordTabSchema,
  terminalTabSchema,
  browserTabSchema,
]);

/**
 * Terminal tabs saved before the Chat and main-object stores shared one
 * vocabulary named the stable identity `tabId` and the folder `folder`. The
 * old live PTY `terminalId` was never persisted, so a saved `tabId` means the
 * old shape.
 */
function upgradeLegacyTerminal(raw: unknown): unknown {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return raw;
  const candidate = raw as Record<string, unknown>;
  if (candidate.kind !== "terminal" || !("tabId" in candidate)) return raw;
  const { tabId, folder, ...rest } = candidate;
  delete rest.terminalId;
  return { ...rest, terminalId: tabId, cwd: folder };
}

function parseChatFileTarget(raw: unknown): ChatFileTarget | null {
  return parsePersistedTab<ChatFileTarget>(
    chatFileTargetSchema as z.ZodType<ChatFileTarget>,
    upgradeLegacyTerminal(raw),
  );
}

function hydrateChatState(
  objectKey: string,
  storage: Storage | undefined,
): Snapshot {
  const restored = readMainObjectTabs(
    objectKey,
    parseChatFileTarget,
    chatFileKey,
    storage,
  );
  if (!restored) return EMPTY;
  return {
    open: restored.tabs.map((entry) => ({
      ...entry.target,
      key: entry.key,
      preview: entry.preview,
    })),
    active: restored.active,
    panelOpen: restored.open,
    selectionVersion: 0,
    messageFiles: [],
  };
}

function createTabStore(objectKey: string, storage?: Storage) {
  let state = hydrateChatState(objectKey, storage);
  let nextJump = 0;
  for (const tab of state.open) {
    if (tab.kind === "diff" && tab.jumpId && tab.jumpId > nextJump) {
      nextJump = tab.jumpId;
    }
  }
  const messageFilesByKey = new Map<string, readonly ChatFileTarget[]>();
  const listeners = new Set<() => void>();

  function persist(next: Snapshot) {
    writeMainObjectTabs(
      objectKey,
      {
        open: next.panelOpen,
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

  function publish(next: Snapshot) {
    state = next;
    persist(next);
    for (const notify of listeners) notify();
  }

  function messageFilesFor(active: string | null) {
    return active ? (messageFilesByKey.get(active) ?? EMPTY.messageFiles) : [];
  }

  function reopen(
    open: readonly ChatFileTab[],
    active: string | null,
    messageFiles: readonly ChatFileTarget[],
    panelOpen = true,
  ) {
    publish({
      open,
      active,
      panelOpen,
      selectionVersion: state.selectionVersion + 1,
      messageFiles,
    });
  }

  return {
    snapshot: () => state,
    subscribe: (notify: () => void) => {
      listeners.add(notify);
      return () => {
        listeners.delete(notify);
      };
    },
    open(
      file: ChatFileTarget,
      messageFiles = state.messageFiles,
      options?: { keep?: boolean },
    ) {
      const key = chatFileKey(file);
      const files = messageFiles.length > 0 ? messageFiles : [file];
      messageFilesByKey.set(key, files);
      const targetFile: ChatFileTarget =
        file.kind === "diff" && file.line !== undefined
          ? { ...file, jumpId: ++nextJump }
          : file;
      const existingIndex = state.open.findIndex((tab) => tab.key === key);
      if (existingIndex >= 0) {
        const existing = state.open[existingIndex]!;
        const updatedTab: ChatFileTab = {
          ...targetFile,
          key,
          preview: options?.keep ? false : existing.preview,
        };
        const open = state.open.map((tab, index) =>
          index === existingIndex ? updatedTab : tab,
        );
        return reopen(open, key, files, true);
      }

      const preview = file.kind === "terminal" ? false : !options?.keep;
      const nextTab: ChatFileTab = { ...targetFile, key, preview };
      if (!preview) {
        return reopen([...state.open, nextTab], key, files, true);
      }
      const previewIndex = state.open.findIndex((tab) => tab.preview);
      if (previewIndex >= 0) {
        const open = state.open.map((tab, index) =>
          index === previewIndex ? nextTab : tab,
        );
        return reopen(open, key, files, true);
      }
      const activeIndex = state.open.findIndex(
        (tab) => tab.key === state.active,
      );
      const next =
        activeIndex < 0
          ? [...state.open, nextTab]
          : [
              ...state.open.slice(0, activeIndex + 1),
              nextTab,
              ...state.open.slice(activeIndex + 1),
            ];
      return reopen(next, key, files, true);
    },
    keep(key: string) {
      const target = state.open.find((tab) => tab.key === key);
      if (!target || !target.preview) return;
      const open = state.open.map((tab) =>
        tab.key === key ? { ...tab, preview: false } : tab,
      );
      publish({ ...state, open });
    },
    updateTitle(key: string, title: string) {
      const target = state.open.find((tab) => tab.key === key);
      if (!target || target.title === title) return;
      const open = state.open.map((tab) =>
        tab.key === key ? { ...tab, title } : tab,
      );
      publish({ ...state, open });
    },
    updateTerminal(
      key: string,
      patch: {
        title?: string | undefined;
        liveTerminalId?: string | undefined;
        cwd?: string | undefined;
        shellName?: string | undefined;
        hiddenFromAgents?: boolean | undefined;
      },
    ) {
      const index = state.open.findIndex(
        (tab) => tab.key === key && tab.kind === "terminal",
      );
      if (index === -1) return;
      const current = state.open[index] as ChatTerminalTab;
      const next: ChatTerminalTab = {
        ...current,
        ...(patch.title !== undefined && { title: patch.title }),
        ...(patch.liveTerminalId !== undefined && {
          liveTerminalId: patch.liveTerminalId,
        }),
        ...(patch.cwd !== undefined && { cwd: patch.cwd }),
        ...(patch.shellName !== undefined && { shellName: patch.shellName }),
        ...(patch.hiddenFromAgents !== undefined && {
          hiddenFromAgents: patch.hiddenFromAgents,
        }),
      };
      if (
        next.title === current.title &&
        next.liveTerminalId === current.liveTerminalId &&
        next.cwd === current.cwd &&
        next.shellName === current.shellName &&
        next.hiddenFromAgents === current.hiddenFromAgents
      ) {
        return;
      }
      const open = state.open.map((tab, i) => (i === index ? next : tab));
      publish({ ...state, open });
    },
    updateBrowser(
      key: string,
      patch: {
        title?: string | undefined;
        url?: string | undefined;
      },
    ) {
      const index = state.open.findIndex(
        (tab) => tab.key === key && tab.kind === "browser",
      );
      if (index === -1) return;
      const current = state.open[index] as ChatBrowserTab;
      const nextUrl = patch.url ?? current.url;
      const nextTitle =
        patch.title?.trim() ||
        (patch.url !== undefined
          ? formatBrowserTabTitle(patch.url)
          : current.title);
      if (nextUrl === current.url && nextTitle === current.title) {
        return;
      }
      const next: ChatBrowserTab = {
        ...current,
        url: nextUrl,
        title: nextTitle,
      };
      const open = state.open.map((tab, i) => (i === index ? next : tab));
      publish({ ...state, open });
    },
    /**
     * Syncs relaunch-restored terminal shells into this Chat's tab list
     * without forcing the Tabs panel open when it was closed.
     */
    restoreTerminals(
      entries: readonly RestoredTerminalSyncEntry[],
      droppedTabIds: readonly string[] = [],
    ) {
      const dropped = new Set(droppedTabIds);
      const byId = new Map(entries.map((entry) => [entry.tabId, entry]));
      const seen = new Set<string>();
      let changed = false;

      const updated: ChatFileTab[] = [];
      for (const tab of state.open) {
        if (tab.kind === "terminal") {
          if (dropped.has(tab.terminalId)) {
            changed = true;
            continue;
          }
          const match = byId.get(tab.terminalId);
          if (match) {
            seen.add(match.tabId);
            const nextTab: ChatTerminalTab = {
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
        const target: Extract<ChatFileTarget, { kind: "terminal" }> = {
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
        updated.push({
          ...target,
          key: chatFileKey(target),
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
        ...state,
        open: updated,
        active,
        messageFiles: messageFilesFor(active),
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
    },
    setPanelOpen(panelOpen: boolean) {
      if (state.panelOpen === panelOpen) return;
      publish({ ...state, panelOpen });
    },
    togglePanel() {
      publish({ ...state, panelOpen: !state.panelOpen });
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
        panelOpen: state.panelOpen,
        selectionVersion: state.selectionVersion,
        messageFiles: messageFilesFor(active),
      });
    },
    /** Keeps only `key` (or closes every file tab when `key` is null). */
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
        panelOpen: state.panelOpen,
        selectionVersion: state.selectionVersion,
        messageFiles: messageFilesFor(active),
      });
    },
    /** Closes tabs after `key` (or every file tab when `key` is null). */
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
        panelOpen: state.panelOpen,
        selectionVersion: state.selectionVersion,
        messageFiles: messageFilesFor(active),
      });
    },
  };
}

export type ChatFileTabStore = ReturnType<typeof createTabStore>;

/** Device-local tab state per Chat ID (never synced). */
export function createChatFileTabs(options?: { storage?: Storage }) {
  const byChat = new Map<string, ChatFileTabStore>();
  return {
    forChat(chatId: string) {
      let store = byChat.get(chatId);
      if (!store) {
        store = createTabStore(`chat:${chatId}`, options?.storage);
        byChat.set(chatId, store);
      }
      return store;
    },
  };
}
