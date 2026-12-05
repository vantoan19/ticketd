import { expect, test } from "vitest";
import { isQuiet, kindWord } from "./background-tasks";
import { isPersistent, KIND_WORDS } from "./background-task-words";
import { KIND_WORDS as TREE_WORDS } from "./activity-tree";

// The Rust rule (BackgroundTaskKind::holds_monitoring): only a monitor or long-running
// task is quiet; an `other` task is finite like a shell.
test("one kind rule: only monitor and daemon are quiet, and every view agrees", () => {
  for (const kind of ["command", "mcp_task", "workflow", "other"] as const) {
    expect(isQuiet({ kind }), kind).toBe(false);
    expect(isPersistent({ kind }), kind).toBe(false);
  }
  for (const kind of ["monitor", "daemon"] as const) {
    expect(isQuiet({ kind }), kind).toBe(true);
  }
  expect(TREE_WORDS).toBe(KIND_WORDS);
  expect(kindWord("other")).toBe(KIND_WORDS.other);
});
