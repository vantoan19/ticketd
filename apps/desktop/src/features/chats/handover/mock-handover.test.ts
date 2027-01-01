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
});
