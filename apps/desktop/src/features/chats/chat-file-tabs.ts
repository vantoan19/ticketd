import type { PreviewTarget } from "@/features/attachments/use-attachment-preview";
import type { ChatAttachment } from "./client";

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
);

export type OpenChatFile = (
  target: ChatFileTarget,
  opener?: HTMLElement,
  messageFiles?: readonly ChatFileTarget[],
) => void;

export function openFileLineTarget(
  path: string,
  line: number,
  open: OpenChatFile,
  opener?: HTMLElement,
) {
  const title = path.split(/[/\\]/).at(-1) || path;
  open({ kind: "diff", title, path, line }, opener);
}

export type ChatFileTab = ChatFileTarget & { key: string };

export type InspectMode = "changes" | "preview" | "ticket" | "tasklog";

export function modeOfTab(
  tab: ChatFileTab | null,
): Exclude<InspectMode, "ticket"> | null {
  if (!tab) return null;
  if (tab.kind === "diff") return "changes";
  if (tab.kind === "background-task" || tab.kind === "output") return "tasklog";
  return "preview";
}

export function focusChatFilePreview(panel: HTMLElement | null) {
  const reader = panel?.querySelector<HTMLElement>(".attachment-preview-stage");
  (reader ?? panel)?.focus({ preventScroll: true });
}

type Snapshot = {
  open: readonly ChatFileTab[];
  active: string | null;
  selectionVersion: number;
  messageFiles: readonly ChatFileTarget[];
};
const EMPTY: Snapshot = {
  open: [],
  active: null,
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
  }
}

function createTabStore() {
  let state = EMPTY;
  let nextJump = 0;
  const listeners = new Set<() => void>();
  function publish(next: Snapshot) {
    state = next;
    for (const notify of listeners) notify();
  }
  function reopen(
    open: readonly ChatFileTab[],
    active: string,
    messageFiles: readonly ChatFileTarget[],
  ) {
    publish({
      open,
      active,
      selectionVersion: state.selectionVersion + 1,
      messageFiles,
    });
    return active;
  }
  function messageFilesFor(active: string | null) {
    if (!active) return EMPTY.messageFiles;
    if (active === state.active) return state.messageFiles;
    return state.messageFiles.some(
      (candidate) => chatFileKey(candidate) === active,
    )
      ? state.messageFiles
      : EMPTY.messageFiles;
  }
  return {
    snapshot: () => state,
    subscribe(notify: () => void) {
      listeners.add(notify);
      return () => {
        listeners.delete(notify);
      };
    },
    open(file: ChatFileTarget, messageFiles = state.messageFiles) {
      const key = chatFileKey(file);
      const files = messageFiles.some(
        (candidate) => chatFileKey(candidate) === key,
      )
        ? messageFiles
        : EMPTY.messageFiles;
      const existing = state.open.find((tab) => tab.key === key);
      if (file.kind === "diff") {
        const jumpId = file.line !== undefined ? ++nextJump : undefined;
        const nextTab: ChatFileTab = {
          ...file,
          key,
          ...(jumpId !== undefined && { jumpId }),
        };
        if (!existing) return reopen([...state.open, nextTab], key, files);
        const existingLine =
          existing.kind === "diff" ? existing.line : undefined;
        if (
          file.line === undefined &&
          existingLine === undefined &&
          state.active === key
        ) {
          return reopen(state.open, key, files);
        }
        const open = state.open.map((tab) => {
          if (tab.key !== key || tab.kind !== "diff") return tab;
          if (file.line === undefined) {
            const { line: _line, jumpId: _jumpId, ...rest } = tab;
            void _line;
            void _jumpId;
            return { ...rest, title: file.title };
          }
          return {
            ...tab,
            title: file.title,
            line: file.line,
            ...(jumpId !== undefined && { jumpId }),
          };
        });
        return reopen(open, key, files);
      }
      if (state.active === key) return reopen(state.open, key, files);
      const open = existing ? state.open : [...state.open, { ...file, key }];
      return reopen(open, key, files);
    },
    select(key: string | null) {
      if (
        state.active !== key &&
        (key === null || state.open.some((tab) => tab.key === key))
      )
        publish({
          ...state,
          active: key,
          ...(key === null && { messageFiles: [] }),
        });
    },
    close(key: string) {
      const open = state.open.filter((tab) => tab.key !== key);
      if (open.length !== state.open.length)
        publish({
          open,
          active: state.active === key ? null : state.active,
          selectionVersion: state.selectionVersion,
          messageFiles:
            state.active === key ? EMPTY.messageFiles : state.messageFiles,
        });
    },
    /** Keeps only `key` (every file tab when `key` is null: the Main Chat tab's menu). */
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
        messageFiles: messageFilesFor(active),
      });
    },
    /** Closes the tabs after `key` (every file tab when `key` is null). */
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
        messageFiles: messageFilesFor(active),
      });
    },
  };
}

export type ChatFileTabStore = ReturnType<typeof createTabStore>;

/** Tab state belongs to one window session and stays with the Chat ID. */
export function createChatFileTabs() {
  const chats = new Map<string, ChatFileTabStore>();
  return {
    forChat(id: string) {
      const existing = chats.get(id);
      if (existing) return existing;
      const tabs = createTabStore();
      chats.set(id, tabs);
      return tabs;
    },
  };
}
