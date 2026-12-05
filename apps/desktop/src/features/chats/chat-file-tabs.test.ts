import { expect, test, vi } from "vitest";
import { createChatFileTabs } from "./chat-file-tabs";

test("each Chat keeps its open files while the person moves between conversations", () => {
  const tabs = createChatFileTabs();
  const main = tabs.forChat("chat-a");
  const other = tabs.forChat("chat-b");
  const otherChanged = vi.fn();
  const stop = other.subscribe(otherChanged);
  const diff = { kind: "diff", path: "src/main.ts", title: "main.ts" } as const;
  expect(main.snapshot()).toEqual({ open: [], active: null });
  const key = main.open(diff);
  main.open(diff);
  expect(main.snapshot()).toEqual({ open: [{ key, ...diff }], active: key });
  expect(other.snapshot()).toEqual({ open: [], active: null });
  expect(otherChanged).not.toHaveBeenCalled();

  main.select(null);
  expect(tabs.forChat("chat-a").snapshot()).toEqual({
    open: [{ key, ...diff }],
    active: null,
  });
  main.select(key);
  main.close(key);
  expect(main.snapshot()).toEqual({ open: [], active: null });
  stop();
});
