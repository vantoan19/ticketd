import { describe, expect, it } from "vitest";
import {
  backgroundTaskKindSchema,
  backgroundTaskStateSchema,
  chatSnapshotSchema,
  chatStateSchema,
  rankSchema,
} from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  antigravityTasks,
  backgroundTaskFixtures,
  claudeTasks,
  codexTasks,
} from "@/features/chats/background-task-fixtures";

describe("the background task view-model contract", () => {
  it("reads a Chat from a host that sends no background tasks as before", () => {
    const chat = chatStateSchema.parse({
      id: "c1",
      title: "A Chat",
      harness: { id: "codex", name: "Codex" },
      folder: {
        path: "~/code",
        name: "code",
        managed: false,
        missing: false,
        shared_with: [],
      },
      retention: "active",
      activity: "idle",
      steering: { available: true },
      links: [],
      queue: [],
      queue_paused: false,
      unseen: false,
      muted: false,
      has_composer: true,
    });
    expect(chat.background_tasks).toEqual([]);
  });

  it("ranks Monitoring between Failed and Done", () => {
    expect(rankSchema.options).toEqual([
      "approval",
      "question",
      "blocked",
      "working",
      "failed",
      "monitoring",
      "done",
      "idle",
    ]);
  });

  it("covers every kind and state across the fixtures, as the host sends them", () => {
    const all = Object.values(backgroundTaskFixtures()).flatMap(
      ({ chat }) => chatStateSchema.parse(chat.chat).background_tasks,
    );
    expect(new Set(all.map((task) => task.kind))).toEqual(
      new Set(backgroundTaskKindSchema.options),
    );
    expect(new Set(all.map((task) => task.state))).toEqual(
      new Set(backgroundTaskStateSchema.options),
    );
    expect(all.some((task) => task.owner)).toBe(true);
    expect(all.some((task) => !task.owner)).toBe(true);
    for (const { chat } of Object.values(backgroundTaskFixtures()))
      expect(() =>
        chatSnapshotSchema.parse({ chat: chat.chat, items: [], cursor: 0 }),
      ).not.toThrow();
  });

  it("offers Stop only on a running task of a harness that can stop one", () => {
    const stoppable = (fixture: ReturnType<typeof claudeTasks>) =>
      fixture.chat.chat.background_tasks
        .filter((task) => task.stoppable)
        .map((task) => [task.state, task.output_source]);
    expect(stoppable(claudeTasks()).length).toBeGreaterThan(0);
    expect(
      stoppable(claudeTasks()).every(
        ([s, o]) => s === "running" && o === "file",
      ),
    ).toBe(true);
    expect(
      stoppable(codexTasks()).every(([s, o]) => s === "running" && o === "rpc"),
    ).toBe(true);
    expect(stoppable(antigravityTasks())).toEqual([]);
  });

  it("shows Monitoring while only finite tasks run, and not for a monitor or daemon alone", async () => {
    const claude = claudeTasks();
    const client = createMockChatClient({ chats: [claude.chat] });
    expect((await client.listChats("active"))[0]?.status).toMatchObject({
      rank: "monitoring",
    });
    const quiet = claudeTasks();
    quiet.chat.chat.background_tasks = quiet.chat.chat.background_tasks.filter(
      (task) => task.kind === "monitor" || task.kind === "daemon",
    );
    const other = createMockChatClient({ chats: [quiet.chat] });
    expect((await other.listChats("active"))[0]?.status.rank).not.toBe(
      "monitoring",
    );
  });

  it("stops one task in the mock, refuses a task that cannot stop, and reads the log from an offset", async () => {
    const fixture = claudeTasks();
    const client = createMockChatClient({ chats: [fixture.chat] });
    for (const [key, text] of Object.entries(fixture.outputs))
      client.taskOutputs.set(key, text);
    const id = fixture.chat.chat.id;

    const first = await client.backgroundTaskOutput(id, "bt-run");
    expect(first).toMatchObject({ offset: 0, complete: false });
    const rest = await client.backgroundTaskOutput(
      id,
      "bt-run",
      first.next_offset,
    );
    expect(rest).toMatchObject({ text: "", complete: false });
    expect((await client.backgroundTaskOutput(id, "bt-done")).complete).toBe(
      true,
    );

    await client.stopBackgroundTask(id, "bt-run");
    const stopped = (await client.openChat(id)).chat.background_tasks.find(
      (task) => task.id === "bt-run",
    );
    expect(stopped).toMatchObject({
      state: "stopped",
      stopped_by: "person",
      stoppable: false,
    });
    await expect(client.stopBackgroundTask(id, "bt-run")).rejects.toMatchObject(
      { code: "stale" },
    );

    const ag = antigravityTasks();
    const agClient = createMockChatClient({ chats: [ag.chat] });
    await expect(
      agClient.stopBackgroundTask(ag.chat.chat.id, "bt-ag-run"),
    ).rejects.toMatchObject({ code: "failed" });
  });
});
