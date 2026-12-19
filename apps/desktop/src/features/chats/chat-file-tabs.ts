import { createContext } from "react";
import type { PreviewTarget } from "@/features/attachments/use-attachment-preview";
import type { ChatAttachment } from "@/features/chats/client";
import {
  formatBrowserTabTitle,
  type RestoredTerminalSyncEntry,
} from "@/features/tabs/main-object-tabs";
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
  | {
      kind: "record";
      recordKind: "ticket" | "plan" | "document";
      id: string;
      reference?: string | undefined;
    }
  | {
      kind: "terminal";
      tabId: string;
      terminalId?: string;
      folderOverride?: string;
      folder?: string;
      shellName?: string;
      hiddenFromAgents?: boolean;
    }
  | {
      kind: "browser";
      browserId: string;
      url: string;
    }
);

export type ChatRecordTab = Extract<ChatFileTab, { kind: "record" }>;
export type ChatTerminalTab = Extract<ChatFileTab, { kind: "terminal" }>;
export type ChatBrowserTab = Extract<ChatFileTab, { kind: "browser" }>;

let nextFallbackTerminalTabId = 0;

/** Creates a fresh kept Browser tab target for a Chat. */
export function createChatBrowserTarget(options?: {
  browserId?: string | undefined;
  url?: string | undefined;
  title?: string | undefined;
}): Extract<ChatFileTarget, { kind: "browser" }> {
  const browserId =
    options?.browserId ??
    (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? crypto.randomUUID()
      : `browser-${Date.now()}-${++nextFallbackTerminalTabId}`);
  const url = options?.url?.trim() ?? "";
  return {
    kind: "browser",
    browserId,
    url,
    title: options?.title?.trim() || formatBrowserTabTitle(url),
  };
}

/** Creates a fresh kept terminal tab target for a Chat. */
export function createChatTerminalTarget(options?: {
  folderOverride?: string | undefined;
  folder?: string | undefined;
  terminalId?: string | undefined;
  title?: string | undefined;
  shellName?: string | undefined;
  hiddenFromAgents?: boolean | undefined;
}): Extract<ChatFileTarget, { kind: "terminal" }> {
  const tabId =
    typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? crypto.randomUUID()
      : `term-${Date.now()}-${++nextFallbackTerminalTabId}`;
  return {
    kind: "terminal",
    tabId,
    title: options?.title ?? options?.shellName ?? "Terminal",
    ...(options?.terminalId && { terminalId: options.terminalId }),
    ...(options?.folderOverride && { folderOverride: options.folderOverride }),
    ...(options?.folder && { folder: options.folder }),
    ...(options?.shellName && { shellName: options.shellName }),
    ...(options?.hiddenFromAgents !== undefined && {
      hiddenFromAgents: options.hiddenFromAgents,
    }),
  };
}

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
      return JSON.stringify([file.kind, file.tabId]);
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
    delete target.terminalId;
  }
  return target as ChatFileTarget;
}

function parsePreviewTarget(raw: unknown): PreviewTarget | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const candidate = raw as Record<string, unknown>;
  if (typeof candidate.uri === "string" && candidate.uri.length > 0) {
    return { uri: candidate.uri };
  }
  if (typeof candidate.id === "string" && candidate.id.length > 0) {
    if (candidate.initial && typeof candidate.initial === "object") {
      return {
        id: candidate.id,
        initial: candidate.initial as NonNullable<
          Extract<PreviewTarget, { id: string }>["initial"]
        >,
      };
    }
    return { id: candidate.id };
  }
  return null;
}

function parseChatFileTarget(raw: unknown): ChatFileTarget | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const candidate = raw as Record<string, unknown>;
  if (
    typeof candidate.title !== "string" ||
    typeof candidate.kind !== "string"
  ) {
    return null;
  }
  const title = candidate.title;
  switch (candidate.kind) {
    case "attachment": {
      const target = parsePreviewTarget(candidate.target);
      return target ? { kind: "attachment", title, target } : null;
    }
    case "sent": {
      const file = candidate.file;
      if (!file || typeof file !== "object" || Array.isArray(file)) return null;
      const sent = file as Record<string, unknown>;
      if (
        typeof sent.id !== "string" ||
        typeof sent.name !== "string" ||
        typeof sent.media_type !== "string"
      ) {
        return null;
      }
      return {
        kind: "sent",
        title,
        file: {
          id: sent.id,
          name: sent.name,
          media_type: sent.media_type,
        },
      };
    }
    case "image": {
      if (typeof candidate.path !== "string") return null;
      return {
        kind: "image",
        title,
        path: candidate.path,
        ...(typeof candidate.src === "string" && { src: candidate.src }),
      };
    }
    case "diff": {
      if (typeof candidate.path !== "string") return null;
      return {
        kind: "diff",
        title,
        path: candidate.path,
        ...(typeof candidate.toolId === "string" && {
          toolId: candidate.toolId,
        }),
        ...(typeof candidate.line === "number" &&
          Number.isFinite(candidate.line) && { line: candidate.line }),
        ...(typeof candidate.jumpId === "number" &&
          Number.isFinite(candidate.jumpId) && { jumpId: candidate.jumpId }),
      };
    }
    case "output": {
      const output = candidate.output;
      if (
        typeof candidate.id !== "string" ||
        !output ||
        typeof output !== "object" ||
        Array.isArray(output)
      ) {
        return null;
      }
      const out = output as Record<string, unknown>;
      if (
        typeof out.command !== "string" ||
        typeof out.text !== "string" ||
        typeof out.wrap !== "boolean"
      ) {
        return null;
      }
      return {
        kind: "output",
        title,
        id: candidate.id,
        output: { command: out.command, text: out.text, wrap: out.wrap },
        ...(typeof candidate.toolId === "string" && {
          toolId: candidate.toolId,
        }),
      };
    }
    case "background-task": {
      if (typeof candidate.taskId !== "string") return null;
      return { kind: "background-task", title, taskId: candidate.taskId };
    }
    case "document": {
      if (typeof candidate.id !== "string" || candidate.id.length === 0) {
        return null;
      }
      return { kind: "document", title, id: candidate.id };
    }
    case "record": {
      if (
        (candidate.recordKind !== "ticket" &&
          candidate.recordKind !== "plan" &&
          candidate.recordKind !== "document") ||
        typeof candidate.id !== "string" ||
        candidate.id.length === 0
      ) {
        return null;
      }
      return {
        kind: "record",
        recordKind: candidate.recordKind,
        id: candidate.id,
        title,
        ...(typeof candidate.reference === "string" && {
          reference: candidate.reference,
        }),
      };
    }
    case "terminal": {
      if (typeof candidate.tabId !== "string" || candidate.tabId.length === 0) {
        return null;
      }
      return {
        kind: "terminal",
        tabId: candidate.tabId,
        title,
        ...(typeof candidate.folderOverride === "string" && {
          folderOverride: candidate.folderOverride,
        }),
        ...(typeof candidate.folder === "string" && {
          folder: candidate.folder,
        }),
        ...(typeof candidate.shellName === "string" && {
          shellName: candidate.shellName,
        }),
        ...(typeof candidate.hiddenFromAgents === "boolean" && {
          hiddenFromAgents: candidate.hiddenFromAgents,
        }),
      };
    }
    case "browser": {
      if (
        typeof candidate.browserId !== "string" ||
        candidate.browserId.length === 0 ||
        typeof candidate.url !== "string"
      ) {
        return null;
      }
      return {
        kind: "browser",
        browserId: candidate.browserId,
        url: candidate.url,
        title,
      };
    }
    default:
      return null;
  }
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
        terminalId?: string | undefined;
        folder?: string | undefined;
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
        ...(patch.terminalId !== undefined && { terminalId: patch.terminalId }),
        ...(patch.folder !== undefined && { folder: patch.folder }),
        ...(patch.shellName !== undefined && { shellName: patch.shellName }),
        ...(patch.hiddenFromAgents !== undefined && {
          hiddenFromAgents: patch.hiddenFromAgents,
        }),
      };
      if (
        next.title === current.title &&
        next.terminalId === current.terminalId &&
        next.folder === current.folder &&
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
          if (dropped.has(tab.tabId)) {
            changed = true;
            continue;
          }
          const match = byId.get(tab.tabId);
          if (match) {
            seen.add(match.tabId);
            const nextTab: ChatTerminalTab = {
              ...tab,
              terminalId: match.liveTerminalId,
              folder: match.folder,
              title: match.title,
              ...(match.shellName !== undefined && {
                shellName: match.shellName,
              }),
              ...(match.hiddenFromAgents !== undefined && {
                hiddenFromAgents: match.hiddenFromAgents,
              }),
            };
            if (
              nextTab.terminalId !== tab.terminalId ||
              nextTab.folder !== tab.folder ||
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
          tabId: entry.tabId,
          terminalId: entry.liveTerminalId,
          folder: entry.folder,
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
