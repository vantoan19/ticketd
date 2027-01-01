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

  // One case per way the mock once answered yes where the host says no.
  const HELD = "A handoff is waiting in this Chat. Finish or cancel it first.";
  const held = async (timing: "now" | "after_turn" | "stop" = "now") => {
    const client = createMockChatClient({
      chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
    });
    const id = await client.beginHandover!({
      request_id: "r1",
      chat_id: "c1",
      to: { agent_id: "mock-reviewer" },
      timing,
    });
    return { client, id };
  };
  const working = async () => {
    const client = createMockChatClient({
      chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
    });
    await client.send("c1", "Make the retry safe.", []);
    return client;
  };
  const chatOf = async (client: ReturnType<typeof createMockChatClient>) =>
    (await client.openChat("c1")).chat;
  const continuing = async (
    client: ReturnType<typeof createMockChatClient>,
    id: string,
  ) => {
    const review = await client.handoverReview!(id);
    return {
      request_id: "r2",
      handover_id: id,
      text: "Check the retry.",
      draft_revision: review.draft_revision,
      left_out: [] as string[],
      access: [] as { id: string; version: string }[],
      seen: review.parts,
    };
  };

  it("queues what is sent while held, and sends nothing from the Queue", async () => {
    const { client } = await held();
    await client.send("c1", "And the tests.", []);

    const chat = await chatOf(client);
    expect(chat.queue.map((message) => message.text)).toEqual([
      "And the tests.",
    ]);
    expect(chat.activity).toBe("idle");
    await expect(client.resumeQueue("c1")).rejects.toThrow(HELD);
    await expect(client.sendQueuedNow("c1", chat.queue[0]!.id)).rejects.toThrow(
      HELD,
    );
  });

  it("cannot be cancelled once it may have been sent", async () => {
    const { client, id } = await held();
    await client.continueHandover!(await continuing(client, id));

    await expect(client.cancelHandover!(id)).rejects.toThrow(
      "The handoff may already have been sent and cannot be cancelled.",
    );
  });

  it("does not take a running Turn's place, and pauses the Queue", async () => {
    const busy = await working();
    await expect(
      busy.beginHandover!({
        request_id: "r1",
        chat_id: "c1",
        to: { agent_id: "mock-reviewer" },
        timing: "now",
      }),
    ).rejects.toThrow(
      "Something is still running in this Chat. Hand off after this Turn.",
    );

    const { client } = await held();
    expect((await chatOf(client)).queue_paused).toBe(true);
  });

  it("refuses at Continue what the host refuses", async () => {
    const { client, id } = await held();
    const send = await continuing(client, id);
    const refused = (change: Partial<typeof send>, message: string) =>
      expect(client.continueHandover!({ ...send, ...change })).rejects.toThrow(
        message,
      );

    await refused({ text: "  " }, "Write what should happen next.");
    for (const text of ["/clear", " !ls"])
      await refused(
        { text },
        "A handoff cannot start with a command. Write what should happen next.",
      );
    await refused(
      { left_out: ["guide"] },
      '"How this works" cannot be left out.',
    );
    await expect(
      client.continueHandover!({
        ...send,
        access: [{ id: "records", version: "2" }],
      }),
    ).resolves.toEqual({ outcome: "changed", changed: ["records"] });
  });

  it("answers a repeated Continue again and sends once", async () => {
    const { client, id } = await held();
    const send = await continuing(client, id);
    await client.continueHandover!(send);
    await client.checkHandover!("c1");

    await expect(client.continueHandover!(send)).resolves.toEqual({
      outcome: "sent",
    });
    await client.checkHandover!("c1");
    const { items } = await client.openChat("c1");
    expect(items.filter((item) => item.kind === "user")).toHaveLength(1);
  });

  it("reaches the review by itself once the work is stopped", async () => {
    for (const stop of ["timing", "work", "chat"] as const) {
      const client = await working();
      await client.beginHandover!({
        request_id: "r1",
        chat_id: "c1",
        to: { agent_id: "mock-reviewer" },
        timing: stop === "timing" ? "stop" : "after_turn",
      });
      if (stop === "work") await client.stopHandoverWork!("c1", "all");
      if (stop === "chat") await client.stop("c1");

      const chat = await chatOf(client);
      expect(chat.handover).toMatchObject({
        phase: "review",
        running: false,
        outstanding: [],
      });
      expect(chat.activity).toBe("interrupted");
    }
  });

  it("offers Harnesses, names the new Agent and versions an edited brief", async () => {
    const { client, id } = await held();
    const { harnesses } = await client.handoverChoices!("c1");
    expect(harnesses.map((choice) => Boolean(choice.needs))).toEqual([
      false,
      true,
    ]);

    const send = await continuing(client, id);
    const brief = await client.handoverBrief!(id);
    await client.editHandoverBrief!(id, [
      { id: brief.sections[0]!.id, action: "text", text: "Only the retry." },
    ]);
    await expect(client.continueHandover!(send)).resolves.toEqual({
      outcome: "changed",
      changed: ["excerpts"],
    });

    await client.continueHandover!(await continuing(client, id));
    await client.checkHandover!("c1");
    expect((await chatOf(client)).agent_name).toBe("Reviewer");
  });
});
