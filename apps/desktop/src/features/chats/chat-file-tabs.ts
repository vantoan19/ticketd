import type { PreviewTarget } from "@/features/attachments/use-attachment-preview";
import type { ChatAttachment } from "./client";

export type ChatOutput = { command: string; text: string; wrap: boolean };

export type ChatFileTarget = { title: string } & (
  | { kind: "attachment"; target: PreviewTarget }
  | { kind: "sent"; file: ChatAttachment }
  | { kind: "image"; path: string; src?: string }
  | { kind: "diff"; path: string; toolId?: string }
  | { kind: "output"; id: string; output: ChatOutput; toolId?: string }
  | { kind: "background-task"; taskId: string }
);

export type OpenChatFile = (
  target: ChatFileTarget,
  opener?: HTMLElement,
) => void;
export type ChatFileTab = ChatFileTarget & { key: string };

export function focusChatFilePreview(panel: HTMLElement | null) {
  const reader = panel?.querySelector<HTMLElement>(".attachment-preview-stage");
  (reader ?? panel)?.focus({ preventScroll: true });
}

type Snapshot = { open: readonly ChatFileTab[]; active: string | null };
const EMPTY: Snapshot = { open: [], active: null };

function keyFor(file: ChatFileTarget) {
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
  const listeners = new Set<() => void>();
  function publish(next: Snapshot) {
    state = next;
    for (const notify of listeners) notify();
  }
  return {
    snapshot: () => state,
    subscribe(notify: () => void) {
      listeners.add(notify);
      return () => {
        listeners.delete(notify);
      };
    },
    open(file: ChatFileTarget) {
      const key = encodeURIComponent(keyFor(file));
      if (state.active === key) return key;
      const open = state.open.some((tab) => tab.key === key)
        ? state.open
        : [...state.open, { ...file, key }];
      publish({ open, active: key });
      return key;
    },
    select(key: string | null) {
      if (
        state.active !== key &&
        (key === null || state.open.some((tab) => tab.key === key))
      )
        publish({ ...state, active: key });
    },
    close(key: string) {
      const open = state.open.filter((tab) => tab.key !== key);
      if (open.length !== state.open.length)
        publish({ open, active: state.active === key ? null : state.active });
    },
    /** Keeps only `key` (every file tab when `key` is null: the Main Chat tab's menu). */
    closeOthers(key: string | null) {
      const open = state.open.filter((tab) => tab.key === key);
      if (open.length === state.open.length) return;
      publish({
        open,
        active:
          state.active && open.some((tab) => tab.key === state.active)
            ? state.active
            : (open[0]?.key ?? null),
      });
    },
    /** Closes the tabs after `key` (every file tab when `key` is null). */
    closeToRight(key: string | null) {
      const at =
        key === null ? -1 : state.open.findIndex((tab) => tab.key === key);
      if (key !== null && at === -1) return;
      const open = state.open.slice(0, at + 1);
      if (open.length === state.open.length) return;
      publish({
        open,
        active:
          state.active && open.some((tab) => tab.key === state.active)
            ? state.active
            : key,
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
