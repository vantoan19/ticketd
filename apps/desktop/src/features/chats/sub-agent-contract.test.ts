import { describe, expect, it } from "vitest";
import {
  chatSnapshotSchema,
  chatStateSchema,
  subAgentCapabilitiesSchema,
  transcriptItemSchema,
} from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  antigravityChat,
  codexChat,
  failedChat,
  subAgentFixtures,
} from "@/features/chats/sub-agent-fixtures";

describe("the sub-agent view-model contract", () => {
  it("reads data from a host that sends no sub-agents exactly as before", () => {
    const item = transcriptItemSchema.parse({
      id: "i1",
      at: "2026-11-27T10:00:00Z",
      turn_id: "t1",
      kind: "response",
      text: "Hello",
      state: "complete",
    });
    expect(item.owner).toBeUndefined();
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
    expect(chat.sub_agents).toEqual([]);
  });

  it("fills a sub-agent's defaults: one run, a full-featured harness", () => {
    const chat = chatStateSchema.parse({
      ...subAgentFixtures().running.chat,
      sub_agents: [
        {
          id: "sa-1",
          title: "Find limiter bypasses",
          status: "running",
          started_at: "2026-11-27T10:00:00Z",
        },
      ],
    });
    expect(chat.sub_agents[0]).toMatchObject({
      runs: 1,
      capabilities: {
        brief: true,
        text: true,
        end: true,
        stop: false,
        direct_message: false,
      },
    });
  });

  it("retains a live direct-input grant and child ownership on person-sent messages", () => {
    expect(
      subAgentCapabilitiesSchema.parse({ direct_message: true }).direct_message,
    ).toBe(true);
    expect(
      transcriptItemSchema.parse({
        id: "message-1",
        at: "2026-11-27T10:00:00Z",
        kind: "user",
        text: "Check again",
        owner: "sa-1",
        turn_id: "sa-1:run-2",
        delivery: "delivered",
      }),
    ).toMatchObject({ owner: "sa-1", turn_id: "sa-1:run-2" });
  });

  it("every fixture state is valid contract data and opens in the mock client", async () => {
    const all = [
      ...Object.values(subAgentFixtures()),
      failedChat(),
      codexChat(),
      antigravityChat(),
    ];
    for (const { chat, items } of all) {
      const client = createMockChatClient({
        chats: [{ chat, items: items ?? [] }],
      });
      const snapshot = await client.openChat(chat.id);
      expect(chatSnapshotSchema.parse(snapshot).items).toHaveLength(
        items?.length ?? 0,
      );
      // Each sub-agent's own items are owned by it, and every row names a record.
      const ids = new Set(snapshot.chat.sub_agents.map((one) => one.id));
      for (const item of snapshot.items) {
        if (item.kind === "sub_agent") expect(ids).toContain(item.sub_agent);
        if (item.owner) expect(ids).toContain(item.owner);
      }
    }
  });

  it("a nested sub-agent's row sits in its parent's run, not the main turn", () => {
    const { items } = codexChat();
    const nested = items?.find(
      (item) => item.kind === "sub_agent" && item.sub_agent === "sa-pay-tests",
    );
    expect(nested).toMatchObject({
      owner: "sa-refunds",
      turn_id: "sa-refunds:run-1",
    });
    // The parent's run is a turn the parent owns, so the row's run exists.
    expect(items).toContainEqual(
      expect.objectContaining({
        kind: "turn",
        owner: "sa-refunds",
        turn_id: "sa-refunds:run-1",
      }),
    );
  });

  it("a resumed main turn is a running main turn, even while a sub-agent runs", () => {
    const { resumed } = subAgentFixtures();
    expect(
      resumed.items?.some(
        (item) =>
          item.kind === "turn" && item.outcome === "active" && !item.owner,
      ),
    ).toBe(true);
    expect(resumed.chat.activity).toBe("working");
    expect(resumed.chat.turn_running).not.toBe(false);
  });

  it("the replied fixture counts as working while sub-agents run with no main turn", async () => {
    const { replied, finished } = subAgentFixtures();
    expect(replied.chat).toMatchObject({
      activity: "working",
      turn_running: false,
    });
    expect(finished.chat.activity).toBe("idle");
    const client = createMockChatClient({ chats: [replied] });
    expect((await client.overview()).working).toBe(1);
  });

  it("parses linked_tickets on sub-agents and unlinks/re-links via setSubAgentTicketLink", async () => {
    const base = subAgentFixtures().running;
    const chat = chatStateSchema.parse({
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
                {
                  id: "t-2",
                  reference: "T-UB470",
                  title: "Old trashed ticket",
                  status: "Todo",
                  trashed: true,
                },
              ],
            }
          : agent,
      ),
    });
    expect(chat.sub_agents[0]?.linked_tickets).toEqual([
      {
        id: "t-1",
        reference: "T-UB471",
        title: "Add OAuth PKCE callback",
        status: "In progress",
        trashed: false,
      },
      {
        id: "t-2",
        reference: "T-UB470",
        title: "Old trashed ticket",
        status: "Todo",
        trashed: true,
      },
    ]);

    const client = createMockChatClient({
      chats: [{ chat, items: base.items ?? [] }],
    });
    const first = chat.sub_agents[0]!;
    await client.setSubAgentTicketLink(
      chat.id,
      first.native_id ?? first.id,
      "t-1",
      false,
    );
    const afterUnlink = await client.openChat(chat.id);
    expect(afterUnlink.chat.sub_agents[0]?.linked_tickets).toEqual([
      {
        id: "t-2",
        reference: "T-UB470",
        title: "Old trashed ticket",
        status: "Todo",
        trashed: true,
      },
    ]);

    await client.setSubAgentTicketLink(
      chat.id,
      first.native_id ?? first.id,
      "t-1",
      true,
    );
    const afterUndo = await client.openChat(chat.id);
    expect(
      afterUndo.chat.sub_agents[0]?.linked_tickets?.map((t) => t.id),
    ).toEqual(["t-2", "t-1"]);
  });
});
