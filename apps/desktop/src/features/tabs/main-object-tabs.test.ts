// @vitest-environment jsdom
import { afterEach, describe, expect, test } from "vitest";
import {
  TABS_PANEL_OPEN_STORAGE_KEY,
  TABS_PANEL_WIDTH_STORAGE_KEY,
  createMainObjectTabsRegistry,
  mainObjectKey,
  mainObjectTabKey,
  mainObjectTabsStorageKey,
  parseMainObjectTabTarget,
  readTabsPanelOpen,
  writeTabsPanelOpen,
} from "@/features/tabs";

afterEach(() => {
  localStorage.clear();
});

describe("main-object-tabs registry & device-local persistence", () => {
  test("persists independent tabs per owner (chat, ticket, plan) across restart", () => {
    const first = createMainObjectTabsRegistry();
    const chatStore = first.forObject("chat", "chat-1");
    const ticketStore = first.forObject("ticket", "T-UB412");
    const planStore = first.forObject("plan", "plan-1");

    // Linked records (Chat <-> Ticket <-> Plan) each keep independent tab lists.
    const chatFileKey = chatStore.open({
      kind: "file",
      title: "router.ts",
      path: "/repo/shared/src/router.ts",
    });
    chatStore.keep(chatFileKey);
    chatStore.open({
      kind: "terminal",
      title: "zsh",
      terminalId: "term-chat-1",
      cwd: "/repo/shared",
    });

    const ticketAtt1 = ticketStore.open({
      kind: "attachment",
      title: "spec.md",
      target: { id: "att-1" },
    });
    // Opening a second attachment replaces the italic preview tab.
    const ticketAtt2 = ticketStore.open({
      kind: "attachment",
      title: "trace.log",
      target: { id: "att-2" },
    });
    expect(ticketStore.snapshot().open.map((t) => t.title)).toEqual([
      "trace.log",
    ]);
    expect(ticketStore.snapshot().open[0]?.preview).toBe(true);
    expect(ticketAtt1).not.toBe(ticketAtt2);

    // Double-click keep promotes it; next open adds a new italic preview tab beside it.
    ticketStore.keep(ticketAtt2);
    ticketStore.open({
      kind: "attachment",
      title: "patch.diff",
      target: { id: "att-3" },
    });
    expect(
      ticketStore.snapshot().open.map((t) => ({
        title: t.title,
        preview: t.preview,
      })),
    ).toEqual([
      { title: "trace.log", preview: false },
      { title: "patch.diff", preview: true },
    ]);

    planStore.open(
      {
        kind: "record",
        recordKind: "document",
        id: "doc-spec",
        title: "Tabs Spec",
      },
      { keep: true },
    );
    planStore.open({
      kind: "browser",
      browserId: "br-1",
      title: "localhost:5173",
      url: "http://localhost:5173",
    });
    first.setPanelWidth(610);

    // Simulate app restart with a fresh registry backed by the same localStorage.
    const restarted = createMainObjectTabsRegistry();
    expect(restarted.panelSnapshot()).toEqual({ open: true, width: 610 });

    const reloadedChat = restarted.forObject("chat", "chat-1").snapshot();
    expect(reloadedChat.open.map((t) => t.title)).toEqual(["router.ts", "zsh"]);
    expect(reloadedChat.open[0]?.preview).toBe(false);
    expect(reloadedChat.open[1]?.preview).toBe(false);

    const reloadedTicket = restarted.forObject("ticket", "T-UB412").snapshot();
    expect(
      reloadedTicket.open.map((t) => ({
        title: t.title,
        preview: t.preview,
      })),
    ).toEqual([
      { title: "trace.log", preview: false },
      { title: "patch.diff", preview: true },
    ]);
    expect(reloadedTicket.active).toBe(reloadedTicket.open[1]?.key);

    const reloadedPlan = restarted.forObject("plan", "plan-1").snapshot();
    expect(reloadedPlan.open.map((t) => t.kind)).toEqual(["record", "browser"]);
    expect(reloadedPlan.active).toBe(reloadedPlan.open[1]?.key);
  });

  test("a new preview tab opens right after the active tab", () => {
    const store = createMainObjectTabsRegistry().forObject("chat", "chat-1");
    const a = store.open({ kind: "file", title: "a.ts", path: "/r/a.ts" });
    store.keep(a);
    const b = store.open({ kind: "file", title: "b.ts", path: "/r/b.ts" });
    store.keep(b);
    store.open({ kind: "file", title: "a.ts", path: "/r/a.ts" });
    store.open({ kind: "file", title: "d.ts", path: "/r/d.ts" });
    expect(store.snapshot().open.map((tab) => tab.title)).toEqual([
      "a.ts",
      "d.ts",
      "b.ts",
    ]);
  });

  test("records sharing the same folder keep completely independent tabs", () => {
    const registry = createMainObjectTabsRegistry();
    const ticketA = registry.forObject("ticket", "T-101");
    const ticketB = registry.forObject("ticket", "T-102");

    ticketA.open({
      kind: "file",
      title: "app.ts",
      path: "/shared/repo/app.ts",
    });
    ticketB.open({
      kind: "file",
      title: "index.ts",
      path: "/shared/repo/index.ts",
    });

    expect(ticketA.snapshot().open.map((t) => t.title)).toEqual(["app.ts"]);
    expect(ticketB.snapshot().open.map((t) => t.title)).toEqual(["index.ts"]);

    // Closing panel on ordinary page does not wipe any owner's saved tabs.
    registry.setPanelOpen(false);
    expect(readTabsPanelOpen()).toBe(false);
    expect(localStorage.getItem(TABS_PANEL_OPEN_STORAGE_KEY)).toBeNull();
    expect(
      localStorage.getItem(
        mainObjectTabsStorageKey(mainObjectKey("ticket", "T-101")),
      ),
    ).not.toBeNull();
    expect(
      localStorage.getItem(
        mainObjectTabsStorageKey(mainObjectKey("ticket", "T-102")),
      ),
    ).not.toBeNull();
  });

  test("parses all extensible tab target kinds and discards corrupt entries", () => {
    expect(
      parseMainObjectTabTarget({
        kind: "attachment",
        title: "notes.md",
        target: { uri: "ticketd://attachment/ws/att-9" },
      }),
    ).toEqual({
      kind: "attachment",
      title: "notes.md",
      target: { uri: "ticketd://attachment/ws/att-9" },
    });

    expect(
      parseMainObjectTabTarget({
        kind: "record",
        recordKind: "ticket",
        id: "uuid-1",
        reference: "T-UB774",
        title: "T-UB774",
      }),
    ).toEqual({
      kind: "record",
      recordKind: "ticket",
      id: "uuid-1",
      reference: "T-UB774",
      title: "T-UB774",
    });

    expect(
      parseMainObjectTabTarget({
        kind: "terminal",
        terminalId: "term-1",
        title: "npm run dev",
        cwd: "/work/app",
        hiddenFromAgents: true,
      }),
    ).toEqual({
      kind: "terminal",
      terminalId: "term-1",
      title: "npm run dev",
      cwd: "/work/app",
      hiddenFromAgents: true,
    });

    expect(
      parseMainObjectTabTarget({
        kind: "browser",
        browserId: "b-1",
        title: "Docs",
        url: "https://example.com",
      }),
    ).toEqual({
      kind: "browser",
      browserId: "b-1",
      title: "Docs",
      url: "https://example.com",
    });

    expect(
      parseMainObjectTabTarget({ kind: "unknown", title: "x" }),
    ).toBeNull();
    expect(
      parseMainObjectTabTarget({
        kind: "record",
        recordKind: "bogus",
        id: "1",
        title: "x",
      }),
    ).toBeNull();
    expect(
      parseMainObjectTabTarget({
        kind: "attachment",
        title: "x",
        target: { id: "att-1", initial: { nope: true } },
      }),
    ).toEqual({
      kind: "attachment",
      title: "x",
      target: { id: "att-1" },
    });
    expect(
      parseMainObjectTabTarget({
        kind: "terminal",
        title: "x",
        terminalId: "",
      }),
    ).toBeNull();
    expect(
      parseMainObjectTabTarget({ kind: "file", title: "x", path: 4 }),
    ).toBeNull();
    expect(
      mainObjectTabKey({ kind: "file", title: "a.ts", path: "/a.ts" }),
    ).toBeTruthy();

    writeTabsPanelOpen(true);
    expect(readTabsPanelOpen()).toBe(true);
    expect(localStorage.getItem(TABS_PANEL_WIDTH_STORAGE_KEY)).toBeNull();
  });
});
