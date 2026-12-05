import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { chatSnapshotSchema } from "@/features/chats/client";

/**
 * What the Rust host sends of a Codex Chat whose main command still runs after its turn
 * ended. `chat_view.rs` builds the file from the host's stored history of
 * `background_main.jsonl` (`background_main.stored.json`, hand-built from the shapes of live
 * codex-cli 0.172.0 captures); the Rust test rewrites it with TICKETD_UPDATE_VIEW_FIXTURES=1
 * and fails if it changes without it. This test reads it with the schemas the interface
 * parses real data with.
 */
const { chat, items } = chatSnapshotSchema.parse(
  JSON.parse(
    readFileSync(
      new URL("./codex-background-task-view.json", import.meta.url),
      "utf8",
    ),
  ),
);

describe("the host's view of a Codex background task", () => {
  it("is one running command of the main agent, with its output read over rpc and a Stop", () => {
    expect(chat.background_tasks).toHaveLength(1);
    expect(chat.background_tasks[0]).toMatchObject({
      native_id: "thr_1:exec1",
      kind: "command",
      state: "running",
      command: "sleep 60; echo ready",
      output_source: "rpc",
      stoppable: true,
    });
    expect(chat.background_tasks[0]?.owner).toBeUndefined();
    expect(chat.background_tasks[0]?.output_available).toBe(true);
  });

  it("keeps the turn finished while the task runs", () => {
    expect(chat.activity).toBe("idle");
    expect(items.filter((item) => item.kind === "turn")).toHaveLength(1);
  });
});
