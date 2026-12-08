// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import {
  addReviewComment,
  clearReviewComments,
  formatDiffReviewMessage,
  removeReviewComment,
  useDiffReviewComments,
} from "./diff-review-drafts";

afterEach(() => {
  clearReviewComments("chat-1");
  clearReviewComments("chat-2");
  cleanup();
});

test("tracks per-chat diff review comments through useSyncExternalStore and isolates chats", () => {
  const { result: chat1 } = renderHook(() => useDiffReviewComments("chat-1"));
  const { result: chat2 } = renderHook(() => useDiffReviewComments("chat-2"));
  const { result: none } = renderHook(() => useDiffReviewComments(undefined));

  expect(chat1.current).toEqual([]);
  expect(chat2.current).toEqual([]);
  expect(none.current).toEqual([]);

  act(() => {
    addReviewComment("chat-1", {
      path: "src/storage.rs",
      line: 43,
      side: "new",
      lineText: "conn.execute_batch(sql).unwrap();",
      body: "Propagate the SQLite error instead of unwrap.",
    });
    addReviewComment("chat-2", {
      path: "src/main.rs",
      line: 10,
      side: "old",
      lineText: "let old = true;",
      body: "Keep fallback comment.",
    });
  });

  expect(chat1.current).toHaveLength(1);
  expect(chat1.current[0]).toMatchObject({
    path: "src/storage.rs",
    line: 43,
    side: "new",
    lineText: "conn.execute_batch(sql).unwrap();",
    body: "Propagate the SQLite error instead of unwrap.",
  });
  expect(chat2.current).toHaveLength(1);
  expect(chat2.current[0]?.path).toBe("src/main.rs");

  // Ignores blank comments.
  act(() => {
    addReviewComment("chat-1", {
      path: "src/storage.rs",
      line: 44,
      side: "new",
      lineText: "ok()",
      body: "   \n  ",
    });
  });
  expect(chat1.current).toHaveLength(1);

  const idToRemove = chat1.current[0]!.id;
  act(() => {
    removeReviewComment("chat-1", idToRemove);
  });
  expect(chat1.current).toEqual([]);
  expect(chat2.current).toHaveLength(1);

  act(() => {
    clearReviewComments("chat-2");
  });
  expect(chat2.current).toEqual([]);
});

test("survives hook unmount and remount across file or mode switches", () => {
  const first = renderHook(() => useDiffReviewComments("chat-1"));
  act(() => {
    addReviewComment("chat-1", {
      path: "src/storage.rs",
      line: 12,
      side: "new",
      lineText: "pragma_wal();",
      body: "Verify busy timeout first.",
    });
  });
  first.unmount();

  const second = renderHook(() => useDiffReviewComments("chat-1"));
  expect(second.result.current).toHaveLength(1);
  expect(second.result.current[0]?.body).toBe("Verify busy timeout first.");
});

test("formats batched diff review comments grouped by path as readable file:line Markdown bullets", () => {
  expect(formatDiffReviewMessage([])).toBe("");

  const formatted = formatDiffReviewMessage([
    {
      id: "1",
      path: "src/storage.rs",
      line: 43,
      side: "new",
      lineText: "conn.execute_batch(sql).unwrap();",
      body: "Avoid unwrap here.",
    },
    {
      id: "2",
      path: "src/workspace.rs",
      line: 18,
      side: "old",
      lineText: "old_fn();",
      body: "Explain why old_fn is removed.\nUpdate caller docs too.",
    },
    {
      id: "3",
      path: "src/storage.rs",
      line: 12,
      side: "new",
      lineText: "let timeout = 0;",
      body: "Set non-zero timeout.",
    },
  ]);

  expect(formatted).toBe(
    [
      "Review comments:",
      "",
      "`src/storage.rs`",
      "- `src/storage.rs:12`: Set non-zero timeout.",
      "- `src/storage.rs:43`: Avoid unwrap here.",
      "",
      "`src/workspace.rs`",
      "- `src/workspace.rs:18` (removed): Explain why old_fn is removed.",
      "  Update caller docs too.",
    ].join("\n"),
  );
});
