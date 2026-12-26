// @vitest-environment jsdom
import { afterEach, describe, expect, test, vi } from "vitest";
import {
  TABS_PANEL_OPEN_STORAGE_KEY,
  mainObjectKey,
  mainObjectTabsStorageKey,
  readTabsPanelOpen,
} from "./tabs-storage";
import {
  clearPersistedOwnerTabs,
  countPersistedBrowserTabs,
  createOwnerTabsRegistry,
  parseTabTarget,
  retitled,
  tabKey,
  type TabTarget,
} from "./owner-tabs";
import { closedChats } from "./closed-chats";

afterEach(() => {
  localStorage.clear();
});

const chat = (id: string) => ({ kind: "chat" as const, id });
const ticket = (id: string) => ({ kind: "ticket" as const, id });
const plan = (id: string) => ({ kind: "plan" as const, id });

const diffA: TabTarget = {
  kind: "diff",
  path: "/repo/src/a.ts",
  title: "a.ts",
};
const diffB: TabTarget = {
  kind: "diff",
  path: "/repo/src/b.ts",
  title: "b.ts",
};
const sentC: TabTarget = {
  kind: "sent",
  title: "spec.md",
  file: { id: "sent-1", name: "spec.md", media_type: "text/markdown" },
};
const fileOf = (name: string): TabTarget => ({
  kind: "file",
  title: name,
  path: `/r/${name}`,
});

describe("opening, keeping and closing tabs", () => {
  test("a new store is empty; the next clicked reference replaces the one italic preview tab", () => {
    const store = createOwnerTabsRegistry().forOwner(chat("c1"));
    expect(store.snapshot()).toEqual({
      open: [],
      active: null,
      panelOpen: false,
      selectionVersion: 0,
      messageFiles: [],
      restoring: [],
    });

    store.open(diffA);
    expect(store.snapshot().panelOpen).toBe(true);
    expect(store.snapshot().open).toEqual([
      { ...diffA, key: tabKey(diffA), preview: true },
    ]);

    store.open(diffB);
    expect(store.snapshot().open).toEqual([
      { ...diffB, key: tabKey(diffB), preview: true },
    ]);
    expect(store.snapshot().active).toBe(tabKey(diffB));
  });

  test("keeping a preview tab protects it, and the next reference opens beside it", () => {
    const store = createOwnerTabsRegistry().forOwner(ticket("T-1"));
    store.open(diffA);
    store.keep(tabKey(diffA));
    store.open(diffB);
    expect(
      store.snapshot().open.map((tab) => [tab.title, tab.preview]),
    ).toEqual([
      ["a.ts", false],
      ["b.ts", true],
    ]);

    // `keep` on open turns an existing preview into a kept tab.
    store.open(diffB, { keep: true });
    expect(store.snapshot().open.map((tab) => tab.preview)).toEqual([
      false,
      false,
    ]);
  });

  test("a new preview tab opens right after the active tab", () => {
    const store = createOwnerTabsRegistry().forOwner(chat("c1"));
    const a = store.open(fileOf("a.ts"));
    store.keep(a);
    const b = store.open(fileOf("b.ts"));
    store.keep(b);
    store.open(fileOf("a.ts"));
    store.open(fileOf("d.ts"));
    expect(store.snapshot().open.map((tab) => tab.title)).toEqual([
      "a.ts",
      "d.ts",
      "b.ts",
    ]);
  });

  test("a Terminal is never a preview, and open returns the key that select and close use", () => {
    const store = createOwnerTabsRegistry().forOwner(ticket("T-1"));
    const key = store.open({
      kind: "terminal",
      title: "zsh",
      terminalId: "term-1",
    });
    expect(store.snapshot().open[0]?.preview).toBe(false);
    store.select(null);
    expect(store.snapshot().active).toBeNull();
    store.select(key);
    expect(store.snapshot().active).toBe(key);
    store.close(key);
    expect(store.snapshot().open).toEqual([]);
  });

  test("closing the active tab selects its neighbour; closeOthers and closeToRight trim the list", () => {
    const store = createOwnerTabsRegistry().forOwner(chat("c1"));
    const [a, b, c, d] = ["a", "b", "c", "d"].map((name) =>
      store.open(fileOf(name), { keep: true }),
    ) as [string, string, string, string];

    store.select(b);
    store.close(b);
    expect(store.snapshot().active).toBe(c);

    store.closeToRight(c);
    expect(store.snapshot().open.map((tab) => tab.key)).toEqual([a, c]);

    store.closeOthers(a);
    expect(store.snapshot().open.map((tab) => tab.key)).toEqual([a]);
    expect(store.snapshot().active).toBe(a);

    store.closeOthers(null);
    expect(store.snapshot().open).toEqual([]);
    expect(d).toBeTruthy();
  });

  test("update replaces one tab, and an updater that returns the same tab changes nothing", () => {
    const store = createOwnerTabsRegistry().forOwner(chat("c1"));
    const key = store.open(diffA, { keep: true });
    const listener = vi.fn();
    store.subscribe(listener);

    store.update(key, retitled("a.ts"));
    expect(listener).not.toHaveBeenCalled();

    store.update(key, retitled("renamed.ts"));
    expect(listener).toHaveBeenCalledTimes(1);
    expect(store.snapshot().open[0]?.title).toBe("renamed.ts");
  });

  test("opening with message files lets the inspector step through the sibling files", () => {
    const store = createOwnerTabsRegistry().forOwner(chat("c1"));
    store.open(diffA, { messageFiles: [diffA, diffB] });
    expect(store.snapshot().messageFiles).toEqual([diffA, diffB]);
    store.select(null);
    expect(store.snapshot().messageFiles).toEqual([]);
  });

  test("opening a tab opens the shared panel for ticket and Plan owners; panel state is its own per owner", () => {
    const registry = createOwnerTabsRegistry();
    expect(registry.panelSnapshot().open).toBe(false);
    registry.forOwner(plan("p1")).open(diffA);
    expect(registry.panelSnapshot().open).toBe(true);

    const store = registry.forOwner(chat("c1"));
    store.setPanelOpen(true);
    store.togglePanel();
    expect(store.snapshot().panelOpen).toBe(false);
  });
});

describe("saved tabs", () => {
  test("persist independently per owner (chat, ticket, plan) and survive a restart", () => {
    const first = createOwnerTabsRegistry();
    const c1 = first.forOwner(chat("c1"));
    const c2 = first.forOwner(chat("c2"));
    const t = first.forOwner(ticket("T-1"));
    c1.open(diffA, { keep: true });
    c1.open(diffB);
    c2.open(sentC);
    c2.setPanelOpen(false);
    t.open({
      kind: "browser",
      title: "Docs",
      browserId: "b1",
      url: "https://x.dev",
    });
    first.forOwner(plan("p1")).open({
      kind: "record",
      title: "T-9",
      recordKind: "ticket",
      id: "T-9",
    });

    const reloaded = createOwnerTabsRegistry();
    expect(reloaded.forOwner(chat("c1")).snapshot()).toMatchObject({
      panelOpen: true,
      active: tabKey(diffB),
      open: [
        { key: tabKey(diffA), preview: false },
        { key: tabKey(diffB), preview: true },
      ],
    });
    expect(reloaded.forOwner(chat("c2")).snapshot()).toMatchObject({
      panelOpen: false,
      active: tabKey(sentC),
    });
    expect(reloaded.forOwner(ticket("T-1")).snapshot().open).toHaveLength(1);
    expect(reloaded.forOwner(plan("p1")).snapshot().open).toHaveLength(1);
    expect(reloaded.forOwner(ticket("T-2")).snapshot().open).toEqual([]);
  });

  test("closing the last tab of a ticket removes its saved record; the shared panel flag persists on its own", () => {
    const registry = createOwnerTabsRegistry();
    const store = registry.forOwner(ticket("T-1"));
    const key = store.open(diffA);
    const saved = mainObjectTabsStorageKey(mainObjectKey("ticket", "T-1"));
    expect(localStorage.getItem(saved)).not.toBeNull();
    expect(readTabsPanelOpen()).toBe(true);

    store.close(key);
    expect(localStorage.getItem(saved)).toBeNull();
    registry.setPanelOpen(false);
    expect(localStorage.getItem(TABS_PANEL_OPEN_STORAGE_KEY)).toBeNull();
  });

  test("a saved Terminal keeps its last PTY as a reattach hint but never as the live one", () => {
    const store = createOwnerTabsRegistry().forOwner(chat("c1"));
    store.open(
      {
        kind: "terminal",
        title: "npm run dev",
        terminalId: "term-1",
        liveTerminalId: "live-pty-99",
        cwd: "/work",
        hiddenFromAgents: true,
      },
      { keep: true },
    );

    const [tab] = createOwnerTabsRegistry()
      .forOwner(chat("c1"))
      .snapshot().open;
    expect(tab).toMatchObject({
      kind: "terminal",
      lastTerminalId: "live-pty-99",
      cwd: "/work",
      hiddenFromAgents: true,
    });
    expect(tab).not.toHaveProperty("liveTerminalId");
  });

  test("recovers cleanly from corrupt JSON and drops invalid entries and bad optional fields", () => {
    localStorage.setItem(
      "ticketd.tabs-panel.object.v1:chat:broken",
      "{corrupt",
    );
    localStorage.setItem(
      "ticketd.tabs-panel.object.v1:chat:partial",
      JSON.stringify({
        v: 1,
        open: true,
        active: "missing",
        tabs: [
          { key: "bad", preview: true, target: { kind: "diff" } },
          { preview: true, target: { kind: "terminal", title: "x" } },
          {
            preview: true,
            target: {
              kind: "record",
              recordKind: "bogus",
              id: "1",
              title: "x",
            },
          },
          {
            key: tabKey(diffA),
            preview: true,
            target: { ...diffA, line: "3" },
          },
        ],
      }),
    );

    const registry = createOwnerTabsRegistry();
    expect(registry.forOwner(chat("broken")).snapshot().open).toEqual([]);
    const partial = registry.forOwner(chat("partial")).snapshot();
    expect(partial.panelOpen).toBe(true);
    expect(partial.active).toBe(tabKey(diffA));
    expect(partial.open).toHaveLength(1);
    expect(partial.open[0]).not.toHaveProperty("line", "3");
  });

  test("parses every tab kind and rejects unknown or malformed ones", () => {
    const valid: TabTarget[] = [
      {
        kind: "attachment",
        title: "notes.md",
        target: { uri: "ticketd://attachment/ws/att-9" },
      },
      sentC,
      { kind: "image", title: "pic.png", path: "pic.png" },
      diffA,
      {
        kind: "output",
        title: "Build",
        id: "o1",
        output: { command: "npm run build", text: "ok", wrap: true },
      },
      { kind: "background-task", title: "dev server", taskId: "task-1" },
      { kind: "document", title: "Notes", id: "doc-1" },
      fileOf("a.ts"),
      {
        kind: "record",
        title: "T-UB774",
        recordKind: "ticket",
        id: "uuid-1",
        reference: "T-UB774",
      },
      { kind: "terminal", title: "zsh", terminalId: "term-1", cwd: "/work" },
      {
        kind: "browser",
        title: "Docs",
        browserId: "b-1",
        url: "https://x.dev",
      },
    ];
    for (const target of valid) expect(parseTabTarget(target)).toEqual(target);

    expect(parseTabTarget({ kind: "unknown", title: "x" })).toBeNull();
    expect(
      parseTabTarget({ kind: "terminal", title: "x", terminalId: "" }),
    ).toBeNull();
    expect(parseTabTarget({ kind: "file", title: "x", path: 4 })).toBeNull();
    expect(
      parseTabTarget({
        kind: "attachment",
        title: "x",
        target: { id: "att-1", initial: { nope: true } },
      }),
    ).toEqual({ kind: "attachment", title: "x", target: { id: "att-1" } });
  });
});

describe("saved state from earlier versions", () => {
  test("a Terminal saved under the old tabId/folder names loads under the current ones", () => {
    localStorage.setItem(
      "ticketd.tabs-panel.object.v1:chat:legacy",
      JSON.stringify({
        v: 1,
        open: true,
        active: null,
        tabs: [
          {
            key: "old",
            preview: false,
            target: {
              kind: "terminal",
              tabId: "term-old",
              title: "npm run dev",
              folderOverride: "/work",
              folder: "/work/app",
              shellName: "zsh",
              hiddenFromAgents: true,
            },
          },
        ],
      }),
    );

    const [tab] = createOwnerTabsRegistry()
      .forOwner(chat("legacy"))
      .snapshot().open;
    expect(tab).toMatchObject({
      kind: "terminal",
      terminalId: "term-old",
      folderOverride: "/work",
      cwd: "/work/app",
      shellName: "zsh",
      hiddenFromAgents: true,
      preview: false,
    });
    expect(tab).not.toHaveProperty("tabId");
    expect(tab).not.toHaveProperty("folder");
  });

  test("the separate Terminal list migrates into the tab list: merged by id, missing tabs appended, old key removed on the next save", () => {
    localStorage.setItem(
      "ticketd.tabs-panel.object.v1:ticket:T-1",
      JSON.stringify({
        v: 1,
        open: true,
        active: null,
        tabs: [
          {
            key: "x",
            preview: false,
            target: { kind: "terminal", title: "zsh", terminalId: "term-a" },
          },
          { key: "y", preview: true, target: { ...diffA } },
        ],
      }),
    );
    localStorage.setItem(
      "ticketd.tabs-panel.terminals.v1:ticket:T-1",
      JSON.stringify({
        v: 1,
        owner: ticket("T-1"),
        tabs: [
          {
            owner: ticket("T-1"),
            tabId: "term-b",
            order: 1,
            folder: "/repo/b",
            title: "cargo watch",
            lastTerminalId: "dead-b",
            hiddenFromAgents: true,
          },
          {
            owner: ticket("T-1"),
            tabId: "term-a",
            order: 0,
            folder: "/repo/a",
            title: "npm run dev",
            lastTerminalId: "dead-a",
          },
        ],
      }),
    );

    const store = createOwnerTabsRegistry().forOwner(ticket("T-1"));
    const terminals = store
      .snapshot()
      .open.filter((tab) => tab.kind === "terminal");
    expect(terminals).toMatchObject([
      // An existing tab keeps its own title; the saved folder and last PTY fill in.
      {
        terminalId: "term-a",
        title: "zsh",
        cwd: "/repo/a",
        lastTerminalId: "dead-a",
      },
      {
        terminalId: "term-b",
        title: "cargo watch",
        cwd: "/repo/b",
        lastTerminalId: "dead-b",
        hiddenFromAgents: true,
        preview: false,
      },
    ]);
    expect(store.snapshot().open).toHaveLength(3);
    expect(store.snapshot().restoring).toEqual(["term-a", "term-b"]);

    // Hand-off to whoever respawns: once, in tab order.
    expect(store.claimRestore().map((saved) => saved.tabId)).toEqual([
      "term-a",
      "term-b",
    ]);
    expect(store.claimRestore()).toEqual([]);

    // Not rewritten until something changes, then the old list is gone.
    expect(
      localStorage.getItem("ticketd.tabs-panel.terminals.v1:ticket:T-1"),
    ).not.toBeNull();
    store.keep(tabKey(diffA));
    expect(
      localStorage.getItem("ticketd.tabs-panel.terminals.v1:ticket:T-1"),
    ).toBeNull();
    const reloaded = createOwnerTabsRegistry().forOwner(ticket("T-1"));
    expect(reloaded.snapshot().open).toHaveLength(3);
  });

  test("Terminals found only in the old list are restorable without any tab list at all", () => {
    localStorage.setItem(
      "ticketd.tabs-panel.terminals.v1:chat:c9",
      JSON.stringify({
        v: 1,
        tabs: [{ tabId: "term-z", order: 0, folder: "/z", title: "zsh" }],
      }),
    );
    const store = createOwnerTabsRegistry().forOwner(chat("c9"));
    expect(store.snapshot().open).toMatchObject([
      { kind: "terminal", terminalId: "term-z", cwd: "/z" },
    ]);
    expect(store.snapshot().panelOpen).toBe(false);
  });
});

describe("restoring Terminals after a relaunch", () => {
  function savedTerminal() {
    localStorage.setItem(
      "ticketd.tabs-panel.object.v1:chat:c1",
      JSON.stringify({
        v: 1,
        open: false,
        active: null,
        tabs: [
          {
            key: "k",
            preview: false,
            target: {
              kind: "terminal",
              title: "zsh",
              terminalId: "term-1",
              cwd: "/work",
              lastTerminalId: "dead",
            },
          },
        ],
      }),
    );
    return createOwnerTabsRegistry().forOwner(chat("c1"));
  }

  test("restoreTerminals attaches the respawned shell without opening the panel, and settleRestore ends the wait", () => {
    const store = savedTerminal();
    expect(store.snapshot().restoring).toEqual(["term-1"]);
    store.claimRestore();

    store.restoreTerminals([
      {
        tabId: "term-1",
        liveTerminalId: "pty-7",
        folder: "/work/new",
        title: "zsh",
        shellName: "zsh",
      },
    ]);
    expect(store.snapshot().panelOpen).toBe(false);
    expect(store.snapshot().open[0]).toMatchObject({
      liveTerminalId: "pty-7",
      cwd: "/work/new",
    });
    store.settleRestore();
    expect(store.snapshot().restoring).toEqual([]);

    // The new PTY is what a later reload tries to reattach to.
    const [tab] = createOwnerTabsRegistry()
      .forOwner(chat("c1"))
      .snapshot().open;
    expect(tab).toMatchObject({ lastTerminalId: "pty-7" });
  });

  test("a tab dropped because its folder is gone leaves the list and the saved record", () => {
    const store = savedTerminal();
    store.restoreTerminals([], ["term-1"]);
    expect(store.snapshot().open).toEqual([]);
    expect(
      createOwnerTabsRegistry().forOwner(chat("c1")).snapshot().open,
    ).toEqual([]);
  });
});

describe("ending an owner", () => {
  test("counts saved Browser tabs and forgets every saved tab (including the old Terminal list) for only that owner", () => {
    const registry = createOwnerTabsRegistry();
    registry
      .forOwner(plan("p1"))
      .open(
        { kind: "browser", title: "A", browserId: "b1", url: "https://a.dev" },
        { keep: true },
      );
    registry
      .forOwner(plan("p1"))
      .open(
        { kind: "browser", title: "B", browserId: "b2", url: "https://b.dev" },
        { keep: true },
      );
    registry.forOwner(plan("p2")).open(diffA);
    localStorage.setItem("ticketd.tabs-panel.terminals.v1:plan:p1", "{}");

    expect(countPersistedBrowserTabs(plan("p1"))).toBe(2);
    expect(countPersistedBrowserTabs(plan("p2"))).toBe(0);

    clearPersistedOwnerTabs(plan("p1"));
    expect(countPersistedBrowserTabs(plan("p1"))).toBe(0);
    expect(
      localStorage.getItem("ticketd.tabs-panel.terminals.v1:plan:p1"),
    ).toBeNull();
    expect(
      createOwnerTabsRegistry().forOwner(plan("p2")).snapshot().open,
    ).toHaveLength(1);
  });
});

describe("a board's Chat tabs", () => {
  const board = { kind: "board" as const, id: "b1" };
  const talk = (chatId: string): TabTarget => ({
    kind: "chat",
    chatId,
    title: chatId,
  });

  test("each board keeps its own tabs and panel across a restart", () => {
    const registry = createOwnerTabsRegistry();
    registry.forOwner(board).open(talk("c1"), { keep: true });
    registry.forOwner(board).setPanelOpen(false);

    const again = createOwnerTabsRegistry();
    expect(again.forOwner(board).snapshot()).toMatchObject({
      panelOpen: false,
      open: [{ kind: "chat", chatId: "c1", preview: false }],
    });
    expect(again.forOwner({ kind: "board", id: "b2" }).snapshot().open).toEqual(
      [],
    );
  });

  test("closed Chats are remembered until reopened; an unsent New Chat is not", () => {
    const store = createOwnerTabsRegistry().forOwner(board);
    store.open(talk("c1"), { keep: true });
    store.open(talk("c2"), { keep: true });
    store.open(talk("new:x"), { keep: true });
    store.closeOthers(null);
    expect(closedChats("b1")).toEqual(["c1", "c2"]);
    store.open(talk("c1"), { keep: true });
    expect(closedChats("b1")).toEqual(["c2"]);
  });

  test("a New Chat becomes its Chat in place", () => {
    const store = createOwnerTabsRegistry().forOwner(board);
    const fresh = store.open(talk("new:x"), { keep: true });
    store.open(talk("c2"), { keep: true });
    store.replace(fresh, talk("c9"));
    expect(store.snapshot().open.map((tab) => tab.title)).toEqual(["c9", "c2"]);
    expect(store.snapshot().active).toBe(tabKey(talk("c2")));
  });
});
