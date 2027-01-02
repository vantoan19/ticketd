import { describe, expect, it } from "vitest";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import type { SendHandover } from "@/features/chats/handover/commands";

const client = () =>
  createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
const message = (changes: Partial<SendHandover> = {}): SendHandover => ({
  request_id: "r1",
  chat_id: "c1",
  to: { agent_id: "mock-reviewer" },
  timing: "after_turn",
  text: "Check the retry.",
  attachments: [],
  links: [],
  left_out: [],
  edits: [],
  ...changes,
});
const chatOf = async (host: ReturnType<typeof client>) =>
  (await host.openChat("c1")).chat;

describe("a handoff through the mock client", () => {
  it("sends once, and what went with it can be read afterwards", async () => {
    const host = client();
    const id = await host.sendHandover!(message());
    await expect(host.sendHandover!(message())).resolves.toBe(id);
    await host.checkHandover!("c1");

    const { chat, items } = await host.openChat("c1");
    expect(chat.handover).toBeUndefined();
    expect(items.map((item) => item.kind)).toEqual(["handover", "user"]);
    const sent = await host.handoverSent!(id);
    expect(sent.sections.map((part) => part.label)).toContain("Your request");
  });

  it("waits for the Turn, and for a click after the person's own Stop", async () => {
    const host = client();
    await host.send("c1", "Make the retry safe.", []);
    await host.queue("c1", "Publish the branch.", []);
    const id = await host.sendHandover!(message());
    await host.send("c1", "Then the refunds.", []);
    expect((await chatOf(host)).handover).toMatchObject({
      phase: "waiting",
      behind: [expect.any(String)],
    });

    await host.stop("c1");
    expect((await chatOf(host)).handover?.waits?.why).toBe("stopped");

    await host.startHandover!(id);
    await host.checkHandover!("c1");
    const chat = await chatOf(host);
    expect(chat.held?.map((item) => item.text)).toEqual([
      "Publish the branch.",
    ]);
    expect(chat.queue.map((item) => item.text)).toEqual(["Then the refunds."]);
  });

  it("gives back the message and its choices, and puts a restart back", async () => {
    const host = client();
    await host.scheduleContinue!("c1", "2099-01-01T00:00:00Z");
    const restartAt = (await chatOf(host)).continue_at!;
    await expect(host.sendHandover!(message())).rejects.toMatchObject({
      code: "restart_scheduled",
      restartAt,
    });
    const id = await host.sendHandover!(
      message({
        request_id: "r2",
        cancel_restart: restartAt,
        edits: [{ action: "remove", id: "message:answer" }],
      }),
    );
    await expect(host.takeBackHandover!(id)).resolves.toMatchObject({
      text: "Check the retry.",
      edits: [{ action: "remove", id: "message:answer" }],
    });
    expect(await chatOf(host)).toMatchObject({ continue_at: restartAt });
  });
});
