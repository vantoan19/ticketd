import { beforeEach, describe, expect, it, vi } from "vitest";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import { writeMainObjectTabs } from "@/features/tabs/tabs-storage";
import {
  TERMINAL_TABS_STORAGE_PREFIX,
  clearPersistedOwnerTabs,
  clearPersistedTerminalTabs,
  countPersistedBrowserTabs,
  ownerStorageKey,
  readPersistedTerminalTabs,
  removePersistedTerminalTab,
  restoreOwnerTerminals,
  upsertPersistedTerminalTab,
  writePersistedTerminalTabs,
  type TerminalRestoreClient,
} from "./terminal-restore";

function memoryStorage(): Storage {
  const data = new Map<string, string>();
  return {
    get length() {
      return data.size;
    },
    clear() {
      data.clear();
    },
    getItem(key: string) {
      return data.get(key) ?? null;
    },
    key(index: number) {
      return [...data.keys()][index] ?? null;
    },
    removeItem(key: string) {
      data.delete(key);
    },
    setItem(key: string, value: string) {
      data.set(key, value);
    },
  };
}

function makeTerminalInfo(
  overrides: Partial<TerminalInfo> & { id: string; owner: MainObjectOwner },
): TerminalInfo {
  return {
    folder: "/Users/alex/Projects/app",
    shell_name: "zsh",
    title: "zsh",
    status: { kind: "running" },
    hidden_from_agents: false,
    order: 1,
    ...overrides,
  };
}

describe("terminal-restore", () => {
  let storage: Storage;

  beforeEach(() => {
    storage = memoryStorage();
  });

  it("persists per-owner terminal tabs locally in order and keeps closed tabs closed", () => {
    const chatOwner: MainObjectOwner = { kind: "chat", id: "chat-1" };
    const ticketOwner: MainObjectOwner = { kind: "ticket", id: "T-UB412" };

    upsertPersistedTerminalTab(
      {
        owner: chatOwner,
        tabId: "tab-second",
        order: 2,
        folder: "/repo/frontend",
        title: "npm run dev",
      },
      storage,
    );
    upsertPersistedTerminalTab(
      {
        owner: chatOwner,
        tabId: "tab-first",
        order: 1,
        folder: "/repo/backend",
        title: "cargo watch",
      },
      storage,
    );
    upsertPersistedTerminalTab(
      {
        owner: ticketOwner,
        tabId: "tab-ticket",
        order: 0,
        folder: "/repo/ticket",
        title: "zsh",
      },
      storage,
    );

    expect(
      readPersistedTerminalTabs(chatOwner, storage).map((t) => [
        t.tabId,
        t.order,
        t.folder,
      ]),
    ).toEqual([
      ["tab-first", 1, "/repo/backend"],
      ["tab-second", 2, "/repo/frontend"],
    ]);

    // Closing tab-first removes it; closing tab-second deletes the storage key cleanly.
    removePersistedTerminalTab(chatOwner, "tab-first", storage);
    expect(readPersistedTerminalTabs(chatOwner, storage)).toHaveLength(1);
    expect(readPersistedTerminalTabs(chatOwner, storage)[0]?.tabId).toBe(
      "tab-second",
    );

    removePersistedTerminalTab(chatOwner, "tab-second", storage);
    expect(readPersistedTerminalTabs(chatOwner, storage)).toEqual([]);
    expect(
      storage.getItem(`${TERMINAL_TABS_STORAGE_PREFIX}chat:chat-1`),
    ).toBeNull();

    // Other owners remain untouched.
    expect(readPersistedTerminalTabs(ticketOwner, storage)).toHaveLength(1);
  });

  it("ignores corrupt storage payloads without throwing", () => {
    const owner: MainObjectOwner = { kind: "plan", id: "plan-9" };
    storage.setItem(`${TERMINAL_TABS_STORAGE_PREFIX}plan:plan-9`, "{bad json");
    expect(readPersistedTerminalTabs(owner, storage)).toEqual([]);
  });

  it("spawns fresh shells in saved folders on relaunch preserving order and tabId without replaying commands", async () => {
    const owner: MainObjectOwner = { kind: "chat", id: "chat-relaunch" };
    writePersistedTerminalTabs(
      owner,
      [
        {
          owner,
          tabId: "term-b",
          order: 20,
          folder: "/Users/alex/Projects/web",
          title: "npm run dev",
          lastTerminalId: "dead-pty-b",
          hiddenFromAgents: true,
        },
        {
          owner,
          tabId: "term-a",
          order: 10,
          folder: "/Users/alex/Projects/api",
          title: "cargo test --watch",
          lastTerminalId: "dead-pty-a",
        },
      ],
      storage,
    );

    const spawnCalls: Array<{
      owner: MainObjectOwner;
      folderOverride: string | null;
      cols: number;
      rows: number;
    }> = [];
    const setHidden = vi.fn(async (id: string, hidden: boolean) =>
      makeTerminalInfo({
        id,
        owner,
        folder: "/Users/alex/Projects/web",
        shell_name: "zsh",
        title: "zsh",
        hidden_from_agents: hidden,
      }),
    );
    let nextId = 1;
    const client: TerminalRestoreClient = {
      // Empty backend registry simulates a fresh app relaunch.
      list: vi.fn(async () => []),
      spawn: vi.fn(async (request) => {
        spawnCalls.push({
          owner: request.owner,
          folderOverride: request.folderOverride,
          cols: request.cols,
          rows: request.rows,
        });
        const id = `fresh-pty-${nextId++}`;
        return makeTerminalInfo({
          id,
          owner: request.owner,
          folder: request.folderOverride ?? "/Users/alex",
          shell_name: "zsh",
          title: "zsh",
        });
      }),
      setHidden,
    };

    const result = await restoreOwnerTerminals(owner, {
      client,
      storage,
      cols: 120,
      rows: 32,
    });

    // Spawned strictly in persisted order, each in its saved folder, with no command replay.
    expect(spawnCalls).toEqual([
      {
        owner,
        folderOverride: "/Users/alex/Projects/api",
        cols: 120,
        rows: 32,
      },
      {
        owner,
        folderOverride: "/Users/alex/Projects/web",
        cols: 120,
        rows: 32,
      },
    ]);
    expect(result.restored).toHaveLength(2);
    expect(result.restored[0]).toMatchObject({
      owner,
      tabId: "term-a",
      order: 10,
      folder: "/Users/alex/Projects/api",
      title: "zsh",
      restoredFresh: true,
      fellBackFolder: false,
    });
    expect(result.restored[0]?.terminal.id).toBe("fresh-pty-1");
    expect(result.restored[1]).toMatchObject({
      owner,
      tabId: "term-b",
      order: 20,
      folder: "/Users/alex/Projects/web",
      title: "zsh",
      restoredFresh: true,
      fellBackFolder: false,
    });
    expect(result.restored[1]?.terminal.id).toBe("fresh-pty-2");
    expect(setHidden).toHaveBeenCalledWith("fresh-pty-2", true);

    // Storage is updated with the fresh terminal IDs and fresh shell titles.
    const persistedAfter = readPersistedTerminalTabs(owner, storage);
    expect(
      persistedAfter.map((t) => [t.tabId, t.lastTerminalId, t.title]),
    ).toEqual([
      ["term-a", "fresh-pty-1", "zsh"],
      ["term-b", "fresh-pty-2", "zsh"],
    ]);

    // A second restore while those fresh PTYs are already live does NOT spawn duplicates.
    vi.mocked(client.list).mockResolvedValue([
      result.restored[0]!.terminal,
      result.restored[1]!.terminal,
    ]);
    const reattach = await restoreOwnerTerminals(owner, { client, storage });
    expect(client.spawn).toHaveBeenCalledTimes(2);
    expect(reattach.restored.every((tab) => tab.restoredFresh === false)).toBe(
      true,
    );
  });

  it("falls back gracefully when a saved folder was deleted on disk", async () => {
    const owner: MainObjectOwner = { kind: "ticket", id: "T-UB765" };
    writePersistedTerminalTabs(
      owner,
      [
        {
          owner,
          tabId: "term-deleted-dir",
          order: 1,
          folder: "/Users/alex/deleted-worktree",
          title: "zsh",
        },
      ],
      storage,
    );

    const spawn = vi.fn(
      async (request: {
        owner: MainObjectOwner;
        folderOverride: string | null;
        cols: number;
        rows: number;
      }) => {
        if (request.folderOverride === "/Users/alex/deleted-worktree") {
          throw new BridgeFailure("not_a_folder", "Folder missing");
        }
        return makeTerminalInfo({
          id: "fallback-pty-1",
          owner: request.owner,
          folder: "/Users/alex",
          shell_name: "zsh",
          title: "zsh",
        });
      },
    );

    const result = await restoreOwnerTerminals(owner, {
      client: { list: vi.fn(async () => []), spawn },
      storage,
    });

    expect(spawn).toHaveBeenCalledTimes(2);
    expect(spawn).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({
        folderOverride: "/Users/alex/deleted-worktree",
      }),
    );
    expect(spawn).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ folderOverride: null }),
    );
    expect(result.failed).toEqual([]);
    expect(result.restored[0]).toMatchObject({
      tabId: "term-deleted-dir",
      folder: "/Users/alex",
      restoredFresh: true,
      fellBackFolder: true,
    });
    expect(readPersistedTerminalTabs(owner, storage)[0]?.folder).toBe(
      "/Users/alex",
    );
  });

  it("purges stale entries when owner is inactive and isolates other owners", async () => {
    const archivedPlan: MainObjectOwner = { kind: "plan", id: "plan-archived" };
    const activePlan: MainObjectOwner = { kind: "plan", id: "plan-active" };

    writePersistedTerminalTabs(
      archivedPlan,
      [
        {
          owner: archivedPlan,
          tabId: "stale-tab",
          order: 1,
          folder: "/repo/plan",
          title: "zsh",
        },
      ],
      storage,
    );
    writePersistedTerminalTabs(
      activePlan,
      [
        {
          owner: activePlan,
          tabId: "live-tab",
          order: 1,
          folder: "/repo/plan",
          title: "zsh",
        },
      ],
      storage,
    );

    const spawn = vi.fn();
    const list = vi.fn(async () => []);

    const result = await restoreOwnerTerminals(archivedPlan, {
      client: { list, spawn },
      storage,
      isOwnerActive: async () => false,
    });

    expect(spawn).not.toHaveBeenCalled();
    expect(result.restored).toEqual([]);
    expect(result.dropped).toHaveLength(1);
    expect(readPersistedTerminalTabs(archivedPlan, storage)).toEqual([]);
    expect(readPersistedTerminalTabs(activePlan, storage)).toHaveLength(1);
  });

  it("drops permanently unrecoverable stale entries without crashing other tabs", async () => {
    const owner: MainObjectOwner = { kind: "chat", id: "chat-partial" };
    writePersistedTerminalTabs(
      owner,
      [
        {
          owner,
          tabId: "bad-tab",
          order: 1,
          folder: "/gone/one",
          title: "zsh",
        },
        {
          owner,
          tabId: "good-tab",
          order: 2,
          folder: "/valid/two",
          title: "zsh",
        },
      ],
      storage,
    );

    const spawn = vi.fn(
      async (request: {
        owner: MainObjectOwner;
        folderOverride: string | null;
      }) => {
        if (
          request.folderOverride === "/gone/one" ||
          request.folderOverride === null
        ) {
          throw new BridgeFailure("not_a_folder", "No folder available");
        }
        return makeTerminalInfo({
          id: "pty-good",
          owner: request.owner,
          folder: "/valid/two",
        });
      },
    );

    const result = await restoreOwnerTerminals(owner, {
      client: { list: vi.fn(async () => []), spawn },
      storage,
    });

    expect(result.dropped.map((t) => t.tabId)).toEqual(["bad-tab"]);
    expect(result.failed.map((f) => f.tab.tabId)).toEqual(["bad-tab"]);
    expect(result.restored.map((t) => t.tabId)).toEqual(["good-tab"]);
    expect(
      readPersistedTerminalTabs(owner, storage).map((t) => t.tabId),
    ).toEqual(["good-tab"]);
  });

  it("counts persisted Browser tabs and clears all persisted tabs for only the target owner", () => {
    const ownerA: MainObjectOwner = { kind: "chat", id: "chat-a" };
    const ownerB: MainObjectOwner = { kind: "chat", id: "chat-b" };

    writePersistedTerminalTabs(
      ownerA,
      [{ owner: ownerA, tabId: "t-a", order: 1, folder: "/a", title: "zsh" }],
      storage,
    );
    writeMainObjectTabs(
      ownerStorageKey(ownerA),
      {
        open: true,
        active: "b1",
        tabs: [
          {
            key: "b1",
            preview: false,
            target: { kind: "browser", url: "http://localhost:5173" },
          },
          {
            key: "b2",
            preview: false,
            target: { kind: "browser", url: "https://vite.dev" },
          },
          {
            key: "f1",
            preview: true,
            target: { kind: "diff", path: "src/app.ts" },
          },
        ],
      },
      storage,
    );
    writePersistedTerminalTabs(
      ownerB,
      [{ owner: ownerB, tabId: "t-b", order: 1, folder: "/b", title: "zsh" }],
      storage,
    );
    writeMainObjectTabs(
      ownerStorageKey(ownerB),
      {
        open: true,
        active: "b3",
        tabs: [
          {
            key: "b3",
            preview: false,
            target: { kind: "browser", url: "http://localhost:3000" },
          },
        ],
      },
      storage,
    );

    expect(countPersistedBrowserTabs(ownerA, storage)).toBe(2);
    expect(countPersistedBrowserTabs(ownerB, storage)).toBe(1);

    clearPersistedOwnerTabs(ownerA, storage);

    expect(readPersistedTerminalTabs(ownerA, storage)).toEqual([]);
    expect(countPersistedBrowserTabs(ownerA, storage)).toBe(0);
    // Owner B is untouched.
    expect(readPersistedTerminalTabs(ownerB, storage)).toHaveLength(1);
    expect(countPersistedBrowserTabs(ownerB, storage)).toBe(1);

    clearPersistedTerminalTabs(ownerB, storage);
    expect(readPersistedTerminalTabs(ownerB, storage)).toEqual([]);
  });
});
