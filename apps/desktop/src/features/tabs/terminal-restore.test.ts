import { describe, expect, it, vi } from "vitest";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import type { SavedTerminal } from "./owner-tabs";
import {
  restoreOwnerTerminals,
  type TerminalRestoreClient,
} from "./terminal-restore";

function terminalInfo(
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

const owner: MainObjectOwner = { kind: "chat", id: "chat-relaunch" };

describe("restoreOwnerTerminals", () => {
  it("spawns fresh shells in the saved folders in order, hides the one saved hidden, and reattaches instead of duplicating on a second restore", async () => {
    const saved: SavedTerminal[] = [
      {
        tabId: "term-a",
        folder: "/Users/alex/Projects/api",
        title: "npm run dev",
        lastTerminalId: "dead-pty-1",
      },
      {
        tabId: "term-b",
        folder: "/Users/alex/Projects/web",
        title: "cargo watch",
        hiddenFromAgents: true,
      },
    ];
    let nextId = 1;
    const setHidden = vi.fn(async (id: string) =>
      terminalInfo({ id, owner, hidden_from_agents: true }),
    );
    const client: TerminalRestoreClient = {
      // An empty backend registry simulates a fresh app relaunch.
      list: vi.fn(async () => []),
      spawn: vi.fn(async (request) =>
        terminalInfo({
          id: `fresh-pty-${nextId++}`,
          owner: request.owner,
          folder: request.folderOverride ?? "/Users/alex",
        }),
      ),
      setHidden,
    };

    const result = await restoreOwnerTerminals(owner, {
      saved,
      client,
      cols: 120,
      rows: 32,
    });

    expect(client.spawn).toHaveBeenNthCalledWith(1, {
      owner,
      folderOverride: "/Users/alex/Projects/api",
      cols: 120,
      rows: 32,
    });
    expect(client.spawn).toHaveBeenNthCalledWith(2, {
      owner,
      folderOverride: "/Users/alex/Projects/web",
      cols: 120,
      rows: 32,
    });
    expect(
      result.restored.map((tab) => [tab.tabId, tab.restoredFresh]),
    ).toEqual([
      ["term-a", true],
      ["term-b", true],
    ]);
    // The title comes from the fresh shell, never from the dead command.
    expect(result.restored[0]?.title).toBe("zsh");
    expect(setHidden).toHaveBeenCalledWith("fresh-pty-2", true);

    // Both shells are alive now: restoring again reattaches and spawns nothing.
    vi.mocked(client.list).mockResolvedValue(
      result.restored.map((tab) => tab.terminal),
    );
    const again = await restoreOwnerTerminals(owner, {
      saved: [
        { ...saved[0]!, lastTerminalId: "fresh-pty-1" },
        { ...saved[1]!, lastTerminalId: "fresh-pty-2" },
      ],
      client,
    });
    expect(client.spawn).toHaveBeenCalledTimes(2);
    expect(again.restored.every((tab) => !tab.restoredFresh)).toBe(true);
  });

  it("falls back to the owner's folder when the saved folder was deleted", async () => {
    const spawn = vi.fn(
      async (request: {
        owner: MainObjectOwner;
        folderOverride: string | null;
      }) => {
        if (request.folderOverride === "/Users/alex/deleted-worktree") {
          throw new BridgeFailure("not_a_folder", "Folder missing");
        }
        return terminalInfo({
          id: "fallback-pty-1",
          owner: request.owner,
          folder: "/Users/alex",
        });
      },
    );

    const result = await restoreOwnerTerminals(owner, {
      saved: [
        {
          tabId: "term-deleted-dir",
          folder: "/Users/alex/deleted-worktree",
          title: "zsh",
        },
      ],
      client: { list: vi.fn(async () => []), spawn },
    });

    expect(spawn).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ folderOverride: null }),
    );
    expect(result.failed).toEqual([]);
    expect(result.restored[0]).toMatchObject({
      tabId: "term-deleted-dir",
      folder: "/Users/alex",
      fellBackFolder: true,
    });
  });

  it("drops a tab whose owner is gone while the other tabs still restore, and keeps a tab that failed for a passing reason", async () => {
    const spawn = vi.fn(
      async (request: {
        owner: MainObjectOwner;
        folderOverride: string | null;
      }) => {
        if (request.folderOverride === "/gone") {
          throw new BridgeFailure("not_found", "Owner removed");
        }
        if (request.folderOverride === "/flaky") {
          throw new BridgeFailure("failed", "Try again later");
        }
        return terminalInfo({ id: "ok-pty", owner: request.owner });
      },
    );

    const result = await restoreOwnerTerminals(owner, {
      saved: [
        { tabId: "gone", folder: "/gone", title: "zsh" },
        { tabId: "flaky", folder: "/flaky", title: "zsh" },
        { tabId: "fine", folder: "/fine", title: "zsh" },
      ],
      client: { list: vi.fn(async () => []), spawn },
    });

    expect(result.restored.map((tab) => tab.tabId)).toEqual(["fine"]);
    expect(result.dropped.map((tab) => tab.tabId)).toEqual(["gone"]);
    expect(result.failed.map((failure) => failure.tab.tabId)).toEqual([
      "gone",
      "flaky",
    ]);
  });
});
