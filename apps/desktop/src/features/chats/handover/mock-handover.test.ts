import { describe, expect, it } from "vitest";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";

describe("a handoff through the mock client", () => {
  it("is reviewed, refuses to send what was not read, and then changes hands", async () => {
    const client = createMockChatClient({
      chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
    });
    const choices = await client.handoverChoices!("c1");
    const reviewer = choices.agents.find((choice) => !choice.blocker)!;

    const id = await client.beginHandover!({
      request_id: "r1",
      chat_id: "c1",
      to: { agent_id: reviewer.to.agent!.id },
      timing: "now",
    });
    const review = await client.handoverReview!(id);
    const send = {
      request_id: "r2",
      handover_id: id,
      text: "Check the retry.",
      draft_revision: review.draft_revision,
      left_out: [],
      access: [],
    };

    await expect(
      client.continueHandover!({ ...send, seen: [] }),
    ).resolves.toMatchObject({ outcome: "changed" });
    await expect(
      client.continueHandover!({ ...send, seen: review.parts }),
    ).resolves.toEqual({ outcome: "sent" });
    await client.checkHandover!("c1");

    const { chat, items } = await client.openChat("c1");
    expect(chat.handover).toBeUndefined();
    expect(items.map((item) => item.kind)).toEqual(["handover", "user"]);

    // A reply the new Agent may not have waits for the person, without its text.
    const [reply] = chat.waiting_replies!;
    expect(reply).not.toHaveProperty("answer");
    await expect(
      client.readWaitingReply!("c1", reply!.advice_id),
    ).resolves.toContain("retry");
    expect((await client.openChat("c1")).chat.waiting_replies).toBeUndefined();

    // What was written for the earlier Agent waits until the person sends it.
    const [waiting] = chat.held!;
    await client.sendHeld!({
      chat_id: "c1",
      message_id: waiting!.id,
      command_id: "r3",
    });
    const after = await client.openChat("c1");
    expect(after.chat.held).toBeUndefined();
    expect(after.items.at(-1)).toMatchObject({ text: waiting!.text });
  });

  it("asks before it cancels a scheduled restart, and cancel puts it back", async () => {
    const client = createMockChatClient({
      chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
    });
    await client.scheduleContinue!("c1", "2099-01-01T00:00:00Z");
    const { restart_at } = await client.handoverChoices!("c1");
    const ask = {
      request_id: "r1",
      chat_id: "c1",
      to: { agent_id: "mock-reviewer" },
      timing: "now" as const,
    };

    await expect(client.beginHandover!(ask)).rejects.toMatchObject({
      code: "restart_scheduled",
      restartAt: restart_at,
    });
    const id = await client.beginHandover!({
      ...ask,
      cancel_restart: restart_at!,
    });
    expect((await client.openChat("c1")).chat.continue_at).toBeNull();
    await client.cancelHandover!(id);

    expect((await client.openChat("c1")).chat.continue_at).toBe(restart_at);
  });

  it("says that Continue would be refused once the work it owes has ended", async () => {
    const client = createMockChatClient({
      chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
    });
    const id = await client.beginHandover!({
      request_id: "r1",
      chat_id: "c1",
      to: { agent_id: "mock-reviewer" },
      timing: "now",
    });
    client.endHandoverWork("c1", "The to-do was taken back.");
    const review = await client.handoverReview!(id);
    expect(review.blocker).toEqual({
      code: "assignment_over",
      sentence: "The to-do was taken back.",
    });
    await expect(
      client.continueHandover!({
        request_id: "r2",
        handover_id: id,
        text: "Check the retry.",
        draft_revision: review.draft_revision,
        left_out: [],
        access: [],
        seen: review.parts,
      }),
    ).rejects.toThrow("The to-do was taken back.");
  });
});
