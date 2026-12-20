// @vitest-environment jsdom
import { afterEach, describe, expect, test } from "vitest";
import {
  chatFileKey,
  createChatFileTabs,
  fileTabTitle,
  type ChatFileTarget,
} from "@/features/chats/chat-file-tabs";

afterEach(() => {
  localStorage.clear();
});

const diffA: ChatFileTarget = {
  kind: "diff",
  path: "/repo/src/a.ts",
  title: "src/a.ts",
};
const diffB: ChatFileTarget = {
  kind: "diff",
  path: "/repo/src/b.ts",
  title: "src/b.ts",
};
const sentC: ChatFileTarget = {
  kind: "sent",
  title: "spec.md",
  file: {
    id: "sent-1",
    name: "spec.md",
    media_type: "text/markdown",
  },
};

describe("createChatFileTabs single preview tab & device persistence", () => {
  test("starts closed with no tabs and opens single italic preview tab replaced by next click", () => {
    const store = createChatFileTabs().forChat("c1");
    expect(store.snapshot()).toEqual({
      open: [],
      active: null,
      panelOpen: false,
      selectionVersion: 0,
      messageFiles: [],
    });

    store.open(diffA);
    expect(store.snapshot().panelOpen).toBe(true);
    expect(store.snapshot().open).toEqual([
      { ...diffA, key: chatFileKey(diffA), preview: true },
    ]);
    expect(store.snapshot().active).toBe(chatFileKey(diffA));

    // Clicking another reference replaces the preview tab in place
    store.open(diffB);
    expect(store.snapshot().open).toEqual([
      { ...diffB, key: chatFileKey(diffB), preview: true },
    ]);
    expect(store.snapshot().active).toBe(chatFileKey(diffB));
  });

  test("keeping a preview tab protects it so next reference opens beside it", () => {
    const store = createChatFileTabs().forChat("c1");
    store.open(diffA);
    store.keep(chatFileKey(diffA));
    expect(store.snapshot().open).toEqual([
      { ...diffA, key: chatFileKey(diffA), preview: false },
    ]);

    store.open(diffB);
    expect(store.snapshot().open).toEqual([
      { ...diffA, key: chatFileKey(diffA), preview: false },
      { ...diffB, key: chatFileKey(diffB), preview: true },
    ]);
    expect(store.snapshot().active).toBe(chatFileKey(diffB));

    // Replacing preview tab updates only B's slot
    store.open(sentC);
    expect(store.snapshot().open).toEqual([
      { ...diffA, key: chatFileKey(diffA), preview: false },
      { ...sentC, key: chatFileKey(sentC), preview: true },
    ]);
    expect(store.snapshot().active).toBe(chatFileKey(sentC));

    // Re-opening an already-open kept tab focuses it without disturbing the preview tab
    store.open(diffA);
    expect(store.snapshot().open).toEqual([
      { ...diffA, key: chatFileKey(diffA), preview: false },
      { ...sentC, key: chatFileKey(sentC), preview: true },
    ]);
    expect(store.snapshot().active).toBe(chatFileKey(diffA));
  });

  test("closing Tabs panel preserves open tabs; closing last tab keeps panel open showing empty state", () => {
    const store = createChatFileTabs().forChat("c1");
    store.open(diffA);
    store.keep(chatFileKey(diffA));
    store.open(diffB);

    store.setPanelOpen(false);
    expect(store.snapshot().panelOpen).toBe(false);
    expect(store.snapshot().open).toHaveLength(2);
    expect(store.snapshot().active).toBe(chatFileKey(diffB));

    store.togglePanel();
    expect(store.snapshot().panelOpen).toBe(true);
    expect(store.snapshot().active).toBe(chatFileKey(diffB));

    store.close(chatFileKey(diffB));
    expect(store.snapshot().active).toBe(chatFileKey(diffA));
    store.close(chatFileKey(diffA));
    expect(store.snapshot().open).toEqual([]);
    expect(store.snapshot().active).toBeNull();
    expect(store.snapshot().panelOpen).toBe(true);
  });

  test("closeOthers and closeToRight manage tab lists cleanly", () => {
    const store = createChatFileTabs().forChat("c1");
    store.open(diffA, undefined, { keep: true });
    store.open(diffB, undefined, { keep: true });
    store.open(sentC, undefined, { keep: true });

    store.closeToRight(chatFileKey(diffB));
    expect(store.snapshot().open.map((tab) => tab.key)).toEqual([
      chatFileKey(diffA),
      chatFileKey(diffB),
    ]);
    expect(store.snapshot().active).toBe(chatFileKey(diffB));

    store.closeOthers(chatFileKey(diffA));
    expect(store.snapshot().open.map((tab) => tab.key)).toEqual([
      chatFileKey(diffA),
    ]);
    expect(store.snapshot().active).toBe(chatFileKey(diffA));
  });

  test("persists per-Chat state across reload and keeps Chats isolated", () => {
    const firstRun = createChatFileTabs();
    const c1 = firstRun.forChat("c1");
    const c2 = firstRun.forChat("c2");
    c1.open(diffA, undefined, { keep: true });
    c1.open(diffB);
    c2.open(sentC);
    c2.setPanelOpen(false);

    // Simulate fresh app reload (new store instance reading localStorage)
    const reloaded = createChatFileTabs();
    expect(reloaded.forChat("c1").snapshot()).toMatchObject({
      panelOpen: true,
      active: chatFileKey(diffB),
      open: [
        { key: chatFileKey(diffA), preview: false },
        { key: chatFileKey(diffB), preview: true },
      ],
    });
    expect(reloaded.forChat("c2").snapshot()).toMatchObject({
      panelOpen: false,
      active: chatFileKey(sentC),
      open: [{ key: chatFileKey(sentC), preview: true }],
    });
  });

  test("recovers cleanly when persisted Chat tab JSON is corrupted", () => {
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
          { key: chatFileKey(diffA), preview: true, target: diffA },
        ],
      }),
    );

    const store = createChatFileTabs();
    expect(store.forChat("broken").snapshot()).toEqual({
      open: [],
      active: null,
      panelOpen: false,
      selectionVersion: 0,
      messageFiles: [],
    });
    expect(store.forChat("partial").snapshot()).toMatchObject({
      panelOpen: true,
      active: chatFileKey(diffA),
      open: [{ key: chatFileKey(diffA), preview: true, ...diffA }],
    });
  });

  test("loads terminal tabs saved under the old tabId/folder names", () => {
    const legacy = {
      kind: "terminal",
      tabId: "term-old",
      title: "npm run dev",
      folderOverride: "/work",
      folder: "/work/app",
      shellName: "zsh",
      hiddenFromAgents: true,
    };
    localStorage.setItem(
      "ticketd.tabs-panel.object.v1:chat:legacy",
      JSON.stringify({
        v: 1,
        open: true,
        active: null,
        tabs: [{ key: "old", preview: false, target: legacy }],
      }),
    );

    const [tab] = createChatFileTabs().forChat("legacy").snapshot().open;
    expect(tab).toMatchObject({
      kind: "terminal",
      terminalId: "term-old",
      title: "npm run dev",
      folderOverride: "/work",
      cwd: "/work/app",
      shellName: "zsh",
      hiddenFromAgents: true,
      preview: false,
    });
    expect(tab).not.toHaveProperty("tabId");
    expect(tab).not.toHaveProperty("folder");
  });

  test("drops persisted tabs with invalid fields and ignores bad optional ones", () => {
    localStorage.setItem(
      "ticketd.tabs-panel.object.v1:chat:invalid",
      JSON.stringify({
        v: 1,
        open: true,
        active: null,
        tabs: [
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
            preview: true,
            target: { kind: "diff", path: "/a.ts", title: "a", line: "3" },
          },
        ],
      }),
    );

    const { open } = createChatFileTabs().forChat("invalid").snapshot();
    expect(open).toHaveLength(1);
    expect(open[0]).toMatchObject({ kind: "diff", path: "/a.ts" });
    expect(open[0]).not.toHaveProperty("line", "3");
  });
});

test("file tabs are titled with the file name, not the path", () => {
  expect(fileTabTitle("src/auth/cache.ts")).toBe("cache.ts");
  expect(fileTabTitle("C:\\repo\\a.ts")).toBe("a.ts");
  expect(fileTabTitle("README")).toBe("README");
});
