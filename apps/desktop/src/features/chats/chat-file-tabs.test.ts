import { expect, test, vi } from "vitest";
import { createChatFileTabs, openFileLineTarget } from "./chat-file-tabs";

test("each Chat keeps its open files while the person moves between conversations", () => {
  const tabs = createChatFileTabs();
  const main = tabs.forChat("chat-a");
  const other = tabs.forChat("chat-b");
  const otherChanged = vi.fn();
  const stop = other.subscribe(otherChanged);
  const diff = { kind: "diff", path: "src/main.ts", title: "main.ts" } as const;
  expect(main.snapshot()).toEqual({
    open: [],
    active: null,
    selectionVersion: 0,
    messageFiles: [],
  });
  const key = main.open(diff);
  main.open(diff);
  expect(main.snapshot()).toEqual({
    open: [{ key, ...diff }],
    active: key,
    selectionVersion: 2,
    messageFiles: [],
  });
  expect(other.snapshot()).toEqual({
    open: [],
    active: null,
    selectionVersion: 0,
    messageFiles: [],
  });
  expect(otherChanged).not.toHaveBeenCalled();

  main.select(null);
  expect(tabs.forChat("chat-a").snapshot()).toEqual({
    open: [{ key, ...diff }],
    active: null,
    selectionVersion: 2,
    messageFiles: [],
  });
  main.select(key);
  main.close(key);
  expect(main.snapshot()).toEqual({
    open: [],
    active: null,
    selectionVersion: 2,
    messageFiles: [],
  });
  stop();
});

test("openFileLineTarget reuses the diff tab across line jumps and increments jumpId even when already active", () => {
  const tabs = createChatFileTabs().forChat("chat-a");
  const changed = vi.fn();
  const stop = tabs.subscribe(changed);
  const opener = { tagName: "BUTTON" } as unknown as HTMLElement;
  const openedWith: Parameters<Parameters<typeof openFileLineTarget>[2]>[] = [];
  const open = (
    target: Parameters<Parameters<typeof openFileLineTarget>[2]>[0],
    el?: HTMLElement,
  ) => {
    openedWith.push([target, el]);
    tabs.open(target);
  };

  openFileLineTarget("src/auth/tokens.ts", 42, open, opener);
  expect(openedWith[0]).toEqual([
    { kind: "diff", title: "tokens.ts", path: "src/auth/tokens.ts", line: 42 },
    opener,
  ]);
  const firstKey = tabs.snapshot().active;
  expect(tabs.snapshot().open).toEqual([
    {
      key: firstKey,
      kind: "diff",
      title: "tokens.ts",
      path: "src/auth/tokens.ts",
      line: 42,
      jumpId: 1,
    },
  ]);

  openFileLineTarget("src/auth/tokens.ts", 88, open, opener);
  expect(tabs.snapshot().active).toBe(firstKey);
  expect(tabs.snapshot().open).toEqual([
    {
      key: firstKey,
      kind: "diff",
      title: "tokens.ts",
      path: "src/auth/tokens.ts",
      line: 88,
      jumpId: 2,
    },
  ]);

  openFileLineTarget("src/auth/tokens.ts", 88, open, opener);
  expect(tabs.snapshot().open).toEqual([
    {
      key: firstKey,
      kind: "diff",
      title: "tokens.ts",
      path: "src/auth/tokens.ts",
      line: 88,
      jumpId: 3,
    },
  ]);
  expect(changed).toHaveBeenCalledTimes(3);

  tabs.open({ kind: "diff", title: "tokens.ts", path: "src/auth/tokens.ts" });
  expect(tabs.snapshot().open).toEqual([
    {
      key: firstKey,
      kind: "diff",
      title: "tokens.ts",
      path: "src/auth/tokens.ts",
    },
  ]);
  expect(changed).toHaveBeenCalledTimes(4);
  tabs.open({ kind: "diff", title: "tokens.ts", path: "src/auth/tokens.ts" });
  expect(changed).toHaveBeenCalledTimes(5);
  expect(tabs.snapshot().selectionVersion).toBe(5);

  stop();
});

test("selectionVersion increments on every open(file) call even when already active", () => {
  const tabs = createChatFileTabs().forChat("chat-a");
  const changed = vi.fn();
  const stop = tabs.subscribe(changed);
  const outputFile = {
    kind: "output",
    id: "rep-1",
    title: "Plan",
    output: { command: "plan", text: "# Plan", wrap: false },
  } as const;

  const key = tabs.open(outputFile);
  expect(tabs.snapshot().active).toBe(key);
  expect(tabs.snapshot().selectionVersion).toBe(1);

  tabs.open(outputFile);
  expect(tabs.snapshot().active).toBe(key);
  expect(tabs.snapshot().selectionVersion).toBe(2);
  expect(changed).toHaveBeenCalledTimes(2);

  stop();
});

test("closeOthers and closeToRight preserve messageFiles only when the active tab stays in the message", () => {
  const tabs = createChatFileTabs().forChat("chat-a");
  const msgA = { kind: "diff", path: "src/a.ts", title: "a.ts" } as const;
  const msgB = { kind: "diff", path: "src/b.ts", title: "b.ts" } as const;
  const other = {
    kind: "diff",
    path: "src/other.ts",
    title: "other.ts",
  } as const;
  const messageFiles = [msgA, msgB];

  const keyOther = tabs.open(other);
  const keyA = tabs.open(msgA, messageFiles);
  const keyB = tabs.open(msgB, messageFiles);
  expect(tabs.snapshot().active).toBe(keyB);
  expect(tabs.snapshot().messageFiles).toEqual(messageFiles);

  // Closing tabs to the right of msgA switches active to msgA (still in messageFiles).
  tabs.closeToRight(keyA);
  expect(tabs.snapshot().open.map((tab) => tab.key)).toEqual([keyOther, keyA]);
  expect(tabs.snapshot().active).toBe(keyA);
  expect(tabs.snapshot().messageFiles).toEqual(messageFiles);

  // Keeping only `other` switches active outside messageFiles, clearing messageFiles.
  tabs.closeOthers(keyOther);
  expect(tabs.snapshot().open.map((tab) => tab.key)).toEqual([keyOther]);
  expect(tabs.snapshot().active).toBe(keyOther);
  expect(tabs.snapshot().messageFiles).toEqual([]);

  // Re-opening msgA with messageFiles then closing all to right of Main (`null`) clears both.
  tabs.open(msgA, messageFiles);
  expect(tabs.snapshot().messageFiles).toEqual(messageFiles);
  tabs.closeToRight(null);
  expect(tabs.snapshot().open).toEqual([]);
  expect(tabs.snapshot().active).toBeNull();
  expect(tabs.snapshot().messageFiles).toEqual([]);
});
