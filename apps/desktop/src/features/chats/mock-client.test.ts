import { expect, test } from "vitest";
import type {
  ChatChange,
  ItemOf,
  RecordChange,
  TranscriptItem,
} from "@/features/chats/client";
import {
  chatState,
  createMockChatClient,
  HARNESS_OPTIONS,
} from "@/features/chats/mock-client";
import { claudeTasks } from "@/features/chats/background-task-fixtures";
import { subAgentPartFixtures } from "@/features/chats/sub-agent-part-fixtures";

const at = "2026-11-10T10:00:00Z";
const approval: TranscriptItem = {
  id: "req-1",
  at,
  kind: "request",
  request: "approval",
  title: "Codex wants to run",
  subject: "npm install",
  options: [{ id: "once", label: "Allow once", approval_scope: "allow_once" }],
  free_text: false,
  state: "pending",
};
const working = (over = {}) =>
  createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Limiter",
          activity: "working",
          ...over,
        }),
        items: [approval],
      },
    ],
  });

test("saving a plan in the mock requires the selected checklist to match", async () => {
  const plan: ItemOf<"plan"> = {
    id: "plan-1",
    at,
    kind: "plan",
    turn_id: "turn-1",
    state: "ended",
    explanation: "Verify the release.",
    steps: [{ text: "Read the report", status: "pending" }],
  };
  const client = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Release" }), items: [plan] }],
  });
  const title = "Release plan";
  const save = () => client.saveAsDocument("c1", plan.id, title, plan);

  for (const current of [
    { ...plan, explanation: "Verify the deploy." },
    { ...plan, steps: [{ text: "Read the report", status: "completed" }] },
    { ...plan, steps: [{ text: "Read the logs", status: "pending" }] },
  ] satisfies ItemOf<"plan">[]) {
    client.push("c1", current);
    await expect(save()).rejects.toMatchObject({
      code: "document_source_not_saved",
    });
  }
  expect(client.savedDocuments).toEqual([]);

  // The host compares the checklist it will copy. Both statuses are unchecked.
  client.push("c1", {
    ...plan,
    steps: [{ text: "Read the report", status: "in_progress" }],
  });
  await expect(save()).resolves.toBe("document-1");
  expect(client.savedDocuments).toEqual([title]);
});

test("saving a merged response in the mock requires all complete source messages to match", async () => {
  const first: ItemOf<"response"> = {
    id: "r1",
    at,
    kind: "response",
    turn_id: "turn-1",
    text: "First part.",
    state: "complete",
  };
  const second: ItemOf<"response"> = {
    id: "r2",
    at,
    kind: "response",
    turn_id: "turn-1",
    text: "Second part",
    state: "streaming",
  };
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "c1", title: "Release" }),
        items: [first, second],
      },
    ],
  });
  const save = () =>
    client.saveAsDocument("c1", first.id, "Merged notes", {
      kind: "response",
      text: "First part.\n\nSecond part.",
      sourceIds: [first.id, second.id],
    });

  await expect(save()).rejects.toMatchObject({
    code: "document_source_not_saved",
  });

  client.push("c1", { ...second, text: "Second part.", state: "complete" });
  await expect(save()).resolves.toBe("document-1");
  expect(client.savedDocuments).toEqual(["Merged notes"]);
});

test("renaming a preview Chat follows the native title rules", async () => {
  const client = working();
  for (const title of [
    " \u0085 ",
    "First\nSecond",
    "First\rSecond",
    "First\u2028Second",
    "First\u2029Second",
    "🐇".repeat(1001),
  ]) {
    await expect(client.rename("c1", title)).rejects.toMatchObject({
      code: "failed",
    });
    expect((await client.openChat("c1")).chat.title).toBe("Limiter");
  }

  const title = "🐇".repeat(1000);
  await client.rename("c1", `\u0085${title}\u0085`);
  expect((await client.openChat("c1")).chat.title).toBe(title);
});

test.each(["claude-code", "antigravity"])(
  "a fixture can create a Chat with an attachment using %s",
  async (harness_id) => {
    const client = createMockChatClient({
      harnesses: [{ id: harness_id, name: harness_id, status: "ready" }],
    });
    const { chat_id } = await client.createChat({
      command_id: "first-message",
      harness_id,
      folder: null,
      links: [],
      message: "",
      attachments: [
        { name: "notes.txt", dataUrl: "data:text/plain;base64,bm90ZXM=" },
      ],
    });
    expect((await client.openChat(chat_id)).items).toContainEqual(
      expect.objectContaining({
        kind: "user",
        attachments: [expect.objectContaining({ name: "notes.txt" })],
      }),
    );
  },
);

test("an unsupported fixture harness still refuses an attachment", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "fixture-harness", name: "Fixture Harness", status: "ready" },
    ],
  });
  await expect(
    client.createChat({
      command_id: "first-message",
      harness_id: "fixture-harness",
      folder: null,
      links: [],
      message: "",
      attachments: [
        { name: "notes.txt", dataUrl: "data:text/plain;base64,bm90ZXM=" },
      ],
    }),
  ).rejects.toThrow("can't take Chat attachments");
});

test("a request takes one answer; a second is refused as stale", async () => {
  const client = working({ activity: "waiting" });
  await client.answer("c1", "req-1", { option_id: "once" });
  await expect(
    client.answer("c1", "req-1", { option_id: "once" }),
  ).rejects.toMatchObject({ code: "stale" });
  const { items } = await client.openChat("c1");
  expect(items[0]).toMatchObject({
    state: "answered",
    outcome: 'You chose "Allow once"',
  });
});

test("Stop pauses the queue, keeps what was queued and expires the live request", async () => {
  const client = working();
  await client.queue("c1", "then add tests");
  await client.stop("c1");
  const { chat, items } = await client.openChat("c1");
  expect(chat).toMatchObject({
    activity: "interrupted",
    queue_paused: true,
    queue: [{ text: "then add tests" }],
  });
  expect(items[0]).toMatchObject({ state: "expired" });
  expect(items.at(-1)).toMatchObject({ kind: "marker", reason: "stopped" });
});

test("sending mid-turn is queued when the harness cannot be steered", async () => {
  const client = working({ steering: { available: false } });
  await client.send("c1", "also update the docs");
  const { chat, items } = await client.openChat("c1");
  expect(chat.queue).toEqual([
    { id: expect.any(String), text: "also update the docs" },
  ]);
  expect(items.some((item) => item.kind === "user")).toBe(false);
});

test("with only sub-agents running, Send starts a main turn even when the harness cannot be steered", async () => {
  const client = working({
    steering: { available: false },
    turn_running: false,
  });
  await client.send("c1", "also update the docs");
  const { chat, items } = await client.openChat("c1");
  expect(chat.queue).toEqual([]);
  expect(items).toContainEqual(
    expect.objectContaining({ kind: "user", text: "also update the docs" }),
  );
  expect(chat.turn_running).toBeNull();
});

test("with only sub-agents running, Resume and Send now start the queued message", async () => {
  for (const how of ["resume", "send now"]) {
    const client = working({
      steering: { available: false },
      turn_running: false,
      queue_paused: how === "resume",
    });
    await client.queue("c1", "then add tests");
    const queued = (await client.openChat("c1")).chat.queue[0];
    if (how === "resume") await client.resumeQueue("c1");
    else await client.sendQueuedNow("c1", queued?.id ?? "");
    const { chat, items } = await client.openChat("c1");
    expect(chat.queue, how).toEqual([]);
    expect(
      items.some(
        (item) => item.kind === "user" && item.text === "then add tests",
      ),
      how,
    ).toBe(true);
  }
});

const note = {
  name: "notes.txt",
  dataUrl: "data:text/plain;base64,bm90ZXM=",
};

test("a create command replays only the same caption, attachments, and Chat settings", async () => {
  const client = createMockChatClient();
  const input = {
    command_id: "first-message",
    harness_id: "claude-code",
    folder: null,
    links: [],
    message: "Read the notes",
    attachments: [{ ...note }],
  };
  const original = await client.createChat(input);
  await expect(
    client.createChat({ ...input, attachments: [{ ...note }] }),
  ).resolves.toEqual(original);
  const changes: Partial<Parameters<typeof client.createChat>[0]>[] = [
    { message: "Different caption" },
    { attachments: [{ ...note, name: "other.txt" }] },
    { attachments: [{ ...note, dataUrl: "data:text/plain;base64,ZXh0cmE=" }] },
    { attachments: [] },
    { harness_id: "codex" },
    { folder: "/elsewhere" },
    { links: [{ kind: "document", id: "doc" }] },
    { model: "sonnet" },
    { effort: "high" },
    { permission: "plan" },
  ];
  for (const change of changes)
    await expect(client.createChat({ ...input, ...change })).rejects.toThrow(
      "Request ID was already used for different content",
    );
  expect(await client.listChats("active")).toHaveLength(1);
});

async function queuedNote(client: ReturnType<typeof createMockChatClient>) {
  await client.queue("c1", "Read the notes", [], [{ ...note }]);
  const queued = (await client.openChat("c1")).chat.queue[0];
  if (!queued) throw new Error("The queued input is missing.");
  return queued;
}

const seededNote = {
  id: "queued-1",
  text: "Read the notes",
  attachments: [{ id: "notes", name: note.name, media_type: "text/plain" }],
};

test.each([false, true])(
  "creating a Chat preserves seeded IDs and queued bytes (failed first attempt: %s)",
  async (firstAttemptFails) => {
    const client = createMockChatClient({
      chats: [
        {
          chat: chatState({
            id: "chat-1",
            title: "Seeded Chat",
            queue: [seededNote],
            queue_paused: true,
          }),
          queuedFiles: { [seededNote.id]: [note] },
        },
      ],
    });
    const seed = await client.openChat("chat-1");
    const input = {
      command_id: "new-chat",
      harness_id: "codex",
      folder: null,
      links: [],
      message: "A new Chat",
      attachments: [note],
    };
    if (firstAttemptFails) {
      await expect(
        client.createChat({
          ...input,
          attachments: [{ ...note, dataUrl: null as unknown as string }],
        }),
      ).rejects.toThrow();
      expect(await client.openChat("chat-1")).toEqual(seed);
      expect(await client.listChats("active")).toHaveLength(1);
    }
    const { chat_id } = await client.createChat(input);
    expect(chat_id).not.toBe("chat-1");
    expect(await client.openChat(chat_id)).toMatchObject({
      items: [
        {
          kind: "user",
          text: input.message,
          attachments: [{ name: note.name }],
        },
      ],
    });
    expect(await client.openChat("chat-1")).toEqual(seed);
    await expect(client.editQueued("chat-1", seededNote.id)).resolves.toEqual({
      text: seededNote.text,
      attachments: [note],
    });
  },
);

test.each(["Send now", "Resume"])(
  "a seeded queued attachment keeps its snapshot through Edit and %s",
  async (action) => {
    const file = { ...note };
    const client = createMockChatClient({
      chats: [
        {
          chat: chatState({
            id: "c1",
            title: "Limiter",
            queue: [seededNote],
            queue_paused: true,
          }),
          queuedFiles: { [seededNote.id]: [file] },
        },
      ],
    });
    file.name = "Changed seed.txt";
    await expect(client.editQueued("c1", seededNote.id)).resolves.toEqual({
      text: seededNote.text,
      attachments: [note],
    });

    if (action === "Send now") await client.sendQueuedNow("c1", seededNote.id);
    else await client.resumeQueue("c1");
    const { chat, items } = await client.openChat("c1");
    expect(chat.queue).toEqual([]);
    expect(items).toMatchObject([
      {
        kind: "user",
        text: seededNote.text,
        attachments: [{ name: note.name }],
      },
    ]);
  },
);

test("a seeded queued attachment with missing bytes is never consumed", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Limiter",
          queue: [seededNote],
          queue_paused: true,
        }),
      },
    ],
  });
  for (const operation of [
    () => client.editQueued("c1", seededNote.id),
    () => client.sendQueuedNow("c1", seededNote.id),
    () => client.resumeQueue("c1"),
  ])
    await expect(operation()).rejects.toThrow(
      "Missing matching attachment snapshots",
    );
  const { chat, items } = await client.openChat("c1");
  expect(chat).toMatchObject({ queue: [seededNote], queue_paused: true });
  expect(items).toEqual([]);
});

const ticket = {
  kind: "ticket" as const,
  id: "ticket",
  reference: "T-14",
  title: "Fix login",
  status: "Todo",
};

test("a rejected queue edit leaves the Chat and its subscribers without partial links", async () => {
  const client = createMockChatClient({
    records: [ticket],
    chats: [{ chat: chatState({ id: "c1", title: "Limiter" }) }],
  });
  const queued = await queuedNote(client);
  await client.confirmQueueEdit("c1", queued.id, "hold-edit");
  const before = await client.openChat("c1");
  const changes: ChatChange[] = [];
  const unlisten = client.subscribe("c1", before.cursor, (change) =>
    changes.push(change),
  );
  const command = { commandId: "save-edit", messageIds: [queued.id] };
  await expect(
    client.queue(
      "c1",
      "Edited",
      [ticket, { kind: "document", id: "missing" }],
      [note],
      command,
    ),
  ).rejects.toThrow("The record was not found.");
  // Exercise an attachment failure after the valid link has been resolved.
  await expect(
    client.send(
      "c1",
      "Edited",
      [ticket],
      [{ ...note, dataUrl: null as unknown as string }],
      command,
    ),
  ).rejects.toThrow();
  unlisten();
  expect(changes).toEqual([]);
  expect(await client.openChat("c1")).toEqual(before);
  await expect(
    client.checkQueueEdits("c1", [command.commandId], []),
  ).resolves.toEqual({
    saved: [],
    removed: [],
  });
});

test("a linked edit commits its input, queue replacement, and receipt before a subscriber trashes the Chat", async () => {
  const guide = { kind: "document" as const, id: "guide", title: "Guide" };
  const links = [ticket, guide];
  const client = createMockChatClient({
    records: links,
    chats: [{ chat: chatState({ id: "c1", title: "Limiter" }) }],
  });
  const queued = await queuedNote(client);
  await client.confirmQueueEdit("c1", queued.id, "hold-edit");
  const { cursor } = await client.openChat("c1");
  const command = { commandId: "save-edit", messageIds: [queued.id] };
  const changes: ChatChange[] = [];
  let observed:
    | {
        snapshot: ReturnType<typeof client.openChat>;
        edits: ReturnType<typeof client.checkQueueEdits>;
      }
    | undefined;
  let trash: ReturnType<typeof client.trash> | undefined;
  const unlisten = client.subscribe("c1", cursor, (change) => {
    if (observed || change.kind !== "chat" || !change.chat.links.length) return;
    observed = {
      snapshot: client.openChat("c1"),
      edits: client.checkQueueEdits("c1", [command.commandId], [queued.id]),
    };
    trash = client.trash("c1");
  });
  const unlistenObserver = client.subscribe("c1", cursor, (change) =>
    changes.push(change),
  );
  await client.send("c1", "Edited caption", links, [note], command);
  await trash;
  unlisten();
  unlistenObserver();
  expect(await observed?.snapshot).toMatchObject({
    chat: { activity: "working", links, queue: [] },
    items: [{ kind: "user", text: "Edited caption" }],
  });
  expect(await observed?.edits).toEqual({
    saved: [command.commandId],
    removed: [queued.id],
  });
  expect(changes.map((change) => change.seq)).toEqual(
    changes.map((_, index) => cursor + index + 1),
  );
  expect(changes.find((change) => change.kind === "chat")).toMatchObject({
    chat: { activity: "working", links, queue: [] },
  });
  expect(await client.openChat("c1")).toMatchObject({
    chat: { retention: "trashed", links, queue: [] },
    items: [
      {
        kind: "user",
        text: "Edited caption",
        attachments: [{ name: note.name }],
      },
      { kind: "marker", reason: "stopped" },
    ],
  });
  await expect(
    client.send(
      "c1",
      "Edited caption",
      [ticket, guide, ticket],
      [note],
      command,
    ),
  ).resolves.toBeUndefined();
  await expect(
    client.send("c1", "Edited caption", [guide, ticket], [note], command),
  ).rejects.toThrow("Request ID was already used for different content");
});

test("a subscriber cannot reentrantly Send now the same queued message", async () => {
  const client = working();
  const queued = await queuedNote(client);
  const { cursor } = await client.openChat("c1");
  let attempted = false;
  let nested: Promise<unknown> | undefined;
  const unlisten = client.subscribe("c1", cursor, (change) => {
    if (attempted || change.kind !== "item" || change.item.kind !== "user")
      return;
    attempted = true;
    nested = client
      .sendQueuedNow("c1", queued.id)
      .catch((error: unknown) => error);
  });
  await client.sendQueuedNow("c1", queued.id);
  unlisten();
  expect(await nested).toMatchObject({ code: "stale" });
  const { chat, items } = await client.openChat("c1");
  expect(chat.queue).toEqual([]);
  expect(items.filter((item) => item.kind === "user")).toMatchObject([
    { text: queued.text, attachments: [{ name: note.name }] },
  ]);
});

test("Send now rejects a fresh queue-edit transfer and keeps the result of an earlier transfer", async () => {
  const client = working();
  const earlier = await queuedNote(client);
  await client.confirmQueueEdit("c1", earlier.id, "earlier-transfer");
  await client.removeQueued("c1", earlier.id);
  const queued = await queuedNote(client);
  await client.editQueued("c1", queued.id);
  const { cursor } = await client.openChat("c1");
  let confirmation: Promise<boolean[]> | undefined;
  const unlisten = client.subscribe("c1", cursor, (change) => {
    if (change.kind !== "item" || change.item.kind !== "user") return;
    confirmation = Promise.all([
      client.confirmQueueEdit("c1", queued.id, "pending-transfer"),
      client.confirmQueueEdit("c1", earlier.id, "earlier-transfer"),
    ]);
  });
  await client.sendQueuedNow("c1", queued.id);
  unlisten();
  expect(await confirmation).toEqual([false, true]);
});

test("Resume preserves the paused queue and its attachment bytes in Trash", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Limiter",
          queue: [seededNote, { id: "second", text: "Second message" }],
          queue_paused: true,
        }),
        queuedFiles: { [seededNote.id]: [note] },
      },
    ],
  });
  await client.trash("c1");
  const before = await client.openChat("c1");
  await expect(client.resumeQueue("c1")).rejects.toThrow(
    "This Chat is in Trash.",
  );
  expect(await client.openChat("c1")).toEqual(before);
  await client.restore("c1");
  await expect(client.editQueued("c1", seededNote.id)).resolves.toEqual({
    text: seededNote.text,
    attachments: [note],
  });
  await client.resumeQueue("c1");
  expect(await client.openChat("c1")).toMatchObject({
    chat: { queue_paused: false, queue: [{ id: "second" }] },
    items: [
      {
        kind: "user",
        text: seededNote.text,
        attachments: [{ name: note.name }],
      },
    ],
  });
});

test("Resume starts the first queued turn before a subscriber can send the second message", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Limiter",
          queue: [seededNote, { id: "second", text: "Second message" }],
          queue_paused: true,
          steering: { available: false },
        }),
        queuedFiles: { [seededNote.id]: [note] },
      },
    ],
  });
  const { cursor } = await client.openChat("c1");
  let competing: Promise<unknown> | undefined;
  const unlisten = client.subscribe("c1", cursor, (change) => {
    if (competing || change.kind !== "chat" || change.chat.queue.length !== 1)
      return;
    competing = client
      .sendQueuedNow("c1", "second")
      .catch((error: unknown) => error);
  });
  await client.resumeQueue("c1");
  unlisten();
  expect(await competing).toMatchObject({
    message: "the Chat is working; try again when it has finished",
  });
  expect(await client.openChat("c1")).toMatchObject({
    chat: {
      activity: "working",
      queue_paused: false,
      queue: [{ id: "second" }],
    },
    items: [
      {
        kind: "user",
        text: seededNote.text,
        attachments: [{ name: note.name }],
      },
    ],
  });
});

test("concurrent retries save one queued edit and reject changed input for the same command", async () => {
  const client = working();
  const queued = await queuedNote(client);
  const edit = { commandId: "save-edit", messageIds: [queued.id] };
  await client.confirmQueueEdit("c1", queued.id, "hold-edit");

  const first = client.queue("c1", "Revised caption", [], [note], edit);
  const replay = client.queue("c1", "Revised caption", [], [{ ...note }], edit);
  await expect(
    client.queue("c1", "Different caption", [], [note], edit),
  ).rejects.toMatchObject({ code: "failed" });
  await Promise.all([first, replay]);

  const { chat } = await client.openChat("c1");
  expect(chat.queue).toEqual([
    {
      id: expect.any(String),
      text: "Revised caption",
      attachments: [
        { id: expect.any(String), name: note.name, media_type: "text/plain" },
      ],
    },
  ]);
  expect(chat.queue[0]?.id).not.toBe(queued.id);
  await expect(
    client.checkQueueEdits("c1", [edit.commandId], [queued.id]),
  ).resolves.toEqual({ saved: [edit.commandId], removed: [queued.id] });

  await client.send("c1", "Revised caption", [], [note], edit);
  await expect(
    client.queue(
      "c1",
      "Revised caption",
      [],
      [{ ...note, dataUrl: "data:text/plain;base64,ZXh0cmE=" }],
      edit,
    ),
  ).rejects.toMatchObject({ code: "failed" });
  expect(await client.openChat("c1")).toMatchObject({
    chat: { queue: chat.queue },
    items: [approval],
  });
});

test("a rejected queue edit leaves its command free for a later retry", async () => {
  const client = working();
  const queued = await queuedNote(client);
  const edit = { commandId: "save-edit", messageIds: [queued.id] };

  await expect(
    client.queue("c1", "Revised caption", [], [note], edit),
  ).rejects.toMatchObject({ code: "stale" });
  await expect(
    client.checkQueueEdits("c1", [edit.commandId], []),
  ).resolves.toEqual({ saved: [], removed: [] });
  await client.confirmQueueEdit("c1", queued.id, "hold-edit");
  await client.queue("c1", "Revised caption", [], [note], edit);
  expect((await client.openChat("c1")).chat.queue).toMatchObject([
    { text: "Revised caption" },
  ]);
});

test("queued files are independent of both the request and editor attachment objects", async () => {
  const client = working();
  const notes = { ...note };
  const files = [notes];
  await client.queue("c1", "Read the notes", [], files);
  const queued = (await client.openChat("c1")).chat.queue[0];
  if (!queued) throw new Error("The queued input is missing.");

  notes.name = "Changed request.txt";
  files.pop();
  const editor = await client.editQueued("c1", queued.id);
  expect(editor.attachments).toEqual([note]);
  const edited = editor.attachments.pop();
  if (!edited) throw new Error("The saved attachment is missing.");
  edited.dataUrl = "data:text/plain;base64,ZXh0cmE=";
  await expect(client.editQueued("c1", queued.id)).resolves.toEqual({
    text: "Read the notes",
    attachments: [note],
  });
});

test("Send now accepts the original input before concurrent Trash can stop it", async () => {
  const client = working();
  const queued = await queuedNote(client);
  await Promise.all([
    client.sendQueuedNow("c1", queued.id),
    client.trash("c1"),
  ]);
  const { chat, items } = await client.openChat("c1");
  expect(chat).toMatchObject({ retention: "trashed", queue: [] });
  expect(items.filter((item) => item.kind === "user")).toMatchObject([
    {
      text: "Read the notes",
      attachments: [{ name: note.name, media_type: "text/plain" }],
    },
  ]);
});

test("Send now refused in Trash keeps the queued text and attachment bytes after Restore", async () => {
  const client = working();
  const queued = await queuedNote(client);
  await client.trash("c1");
  await expect(client.sendQueuedNow("c1", queued.id)).rejects.toThrow(
    "This Chat is in Trash.",
  );
  await client.restore("c1");
  const { chat, items } = await client.openChat("c1");
  expect(chat.queue).toEqual([queued]);
  expect(items.filter((item) => item.kind === "user")).toEqual([]);
  await expect(client.editQueued("c1", queued.id)).resolves.toEqual({
    text: "Read the notes",
    attachments: [note],
  });
  await client.sendQueuedNow("c1", queued.id);
  expect((await client.openChat("c1")).chat.queue).toEqual([]);
});

test("trash stops the work and restore never restarts it", async () => {
  const client = working();
  await client.queue("c1", "next");
  await client.trash("c1");
  expect(await client.listChats("active")).toEqual([]);
  await client.restore("c1");
  const { chat, items } = await client.openChat("c1");
  expect(chat).toMatchObject({
    retention: "active",
    activity: "interrupted",
    queue: [{ text: "next" }],
  });
  expect(items.filter((item) => item.kind === "user")).toEqual([]);
});

test("a subscriber whose cursor is older than the kept log is told to resync", async () => {
  const client = createMockChatClient({
    logLimit: 2,
    chats: [{ chat: chatState({ id: "c1", title: "Limiter" }) }],
  });
  for (const text of ["a", "b", "c"])
    client.push("c1", {
      id: text,
      at,
      kind: "marker",
      reason: "note",
      message: text,
    });
  const seen: ChatChange[] = [];
  client.subscribe("c1", 0, (change) => seen.push(change));
  expect(seen).toEqual([{ seq: 3, kind: "resync" }]);
  const recent: ChatChange[] = [];
  client.subscribe("c1", 2, (change) => recent.push(change));
  expect(recent).toMatchObject([{ seq: 3, kind: "item" }]);
});

test("reconnecting the same callback replays each sequence once and retires the old subscription", async () => {
  const client = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Limiter" }) }],
  });
  const seen: number[] = [];
  let stopReconnected: (() => void) | undefined;
  const listener = (change: ChatChange) => {
    seen.push(change.seq);
    if (change.seq === 1) {
      stopOriginal();
      stopReconnected = client.subscribe("c1", change.seq, listener);
    }
    if (change.seq === 2) client.patch("c1", { muted: true });
  };
  const stopOriginal = client.subscribe("c1", 0, listener);
  await client.send("c1", "Start a turn");
  expect(seen).toEqual([1, 2, 3]);
  stopOriginal();
  client.patch("c1", { muted: false });
  expect(seen).toEqual([1, 2, 3, 4]);
  stopReconnected?.();
  client.patch("c1", { muted: true });
  expect(seen).toEqual([1, 2, 3, 4]);
});

test("a write made during initial replay reaches the subscriber after the backlog", () => {
  const client = working();
  client.patch("c1", { muted: true });
  client.patch("c1", { muted: false });
  const seen: number[] = [];
  const stop = client.subscribe("c1", 0, (change) => {
    seen.push(change.seq);
    if (change.seq === 1) client.patch("c1", { muted: true });
  });
  stop();
  expect(seen).toEqual([1, 2, 3]);
});

test("the overview counts Chats that need the person and Chats at work", async () => {
  const client = working({ activity: "waiting" });
  // A Chat waiting on the person is counted once, as needing them.
  expect(await client.overview()).toEqual({
    needs_you: 1,
    unread: 0,
    app_icon: 1,
    working: 0,
  });
  const running = createMockChatClient({
    chats: [
      { chat: chatState({ id: "c2", title: "Busy", activity: "working" }) },
    ],
  });
  expect(await running.overview()).toEqual({
    needs_you: 0,
    unread: 0,
    app_icon: 0,
    working: 1,
  });
  const seen: unknown[] = [];
  client.subscribeOverview((overview) => seen.push(overview));
  await client.stop("c1");
  expect(seen.at(-1)).toEqual({
    needs_you: 0,
    unread: 0,
    app_icon: 0,
    working: 0,
  });
});

test("the count takes uncertain delivery, failures and a missing sign-in", async () => {
  const chat = (id: string, over: object) => ({
    chat: chatState({ id, title: id, ...over }),
  });
  const client = createMockChatClient({
    chats: [
      chat("uncertain", { problem: { kind: "uncertain_delivery" } }),
      chat("failed", { activity: "failed" }),
      chat("lost", { problem: { kind: "failed" } }),
      chat("install", {
        activity: "failed",
        problem: { kind: "not_installed" },
      }),
      chat("sign-in", { problem: { kind: "not_signed_in" } }),
      chat("idle", {}),
    ],
  });
  expect((await client.overview()).needs_you).toBe(5);
  const counted = (await client.listChats("active"))
    .filter((row) => row.needs_you)
    .map((row) => row.id);
  // A Chat that cannot go on until the person signs in or installs waits for them.
  expect(counted.sort()).toEqual([
    "failed",
    "install",
    "lost",
    "sign-in",
    "uncertain",
  ]);
});

test("quitting stops working Chats and says why in their history", async () => {
  const client = working();
  let asked: unknown = null;
  client.onQuitRequested((stopping) => (asked = stopping));
  client.requestQuit();
  expect(asked).toEqual({ chats: 1, runs: 0 });
  await client.answerQuit(true);
  const { items } = await client.openChat("c1");
  expect(items.at(-1)).toMatchObject({ kind: "marker", reason: "quit" });
  expect(client.quit).toBe(true);
});

test("an idle row says the first sentence of its latest turn's records row, with the host's netted moves", async () => {
  const records = (
    id: string,
    turn: string,
    changes: RecordChange[],
    net?: RecordChange[],
  ) =>
    ({
      id,
      at,
      kind: "records",
      turn_id: turn,
      changes,
      net,
    }) as TranscriptItem;
  const moved: RecordChange = {
    kind: "status",
    reference: "T-12",
    title: "Demo",
    from: "Todo",
    to: "In review",
  };
  const posted: RecordChange = {
    kind: "update",
    reference: "T-12",
    excerpt: "Done",
  };
  const next: RecordChange = {
    kind: "update",
    reference: "T-13",
    excerpt: "Hi",
  };
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "c1", title: "One turn" }),
        items: [records("r1", "t1", [moved, posted])],
      },
      {
        chat: chatState({ id: "c3", title: "Moved twice" }),
        items: [
          records("r1", "t1", [
            { ...moved, from: "Todo", to: "In progress" },
            posted,
          ]),
          // The host nets the whole turn on its last call.
          records(
            "r2",
            "t1",
            [{ ...moved, from: "In progress" }],
            [moved, posted],
          ),
        ],
      },
      {
        chat: chatState({ id: "c2", title: "Two turns" }),
        items: [
          records("r1", "t1", [moved]),
          records("r2", "t2", [next, moved]),
        ],
      },
    ],
  });
  const rows = await client.listChats("active");
  const line = (id: string) => rows.find((row) => row.id === id)?.status.word;
  expect(line("c1")).toBe("Moved T-12 to In review");
  expect(line("c2")).toBe("Posted an update on T-13");
  // Todo -> In progress -> In review: the host's net list on the last call leads.
  expect(line("c3")).toBe("Moved T-12 to In review");
});

test("NAV-03: every permission mode says what it can touch, in one sentence", () => {
  for (const harness of HARNESS_OPTIONS) {
    for (const mode of harness.permission?.options ?? []) {
      expect(mode.description, `${harness.harness_id} ${mode.label}`).toMatch(
        /^[^.]+\.$/,
      );
    }
  }
});

test.each(["stop all", "stop one"])(
  "%s expires what a stopped sub-agent asked and answering it changes nothing",
  async (how) => {
    const chat = subAgentPartFixtures().approval;
    const client = createMockChatClient({ chats: [chat] });
    const id = chat.chat.id;
    if (how === "stop all") await client.stop(id);
    else await client.stopSubAgent(id, "sa-tests");
    const { chat: after, items } = await client.openChat(id);
    expect(items.find((item) => item.id === "req-tests")).toMatchObject({
      state: "expired",
    });
    const activity = after.activity;
    await expect(
      client.answer(id, "req-tests", { option_id: "allow" }),
    ).rejects.toMatchObject({ code: "stale" });
    expect((await client.openChat(id)).chat.activity).toBe(activity);
    expect(
      (await client.openChat(id)).items.find((item) => item.id === "req-tests"),
    ).toMatchObject({ state: "expired" });
  },
);

test("stopping one sub-agent leaves another's request pending", async () => {
  const chat = subAgentPartFixtures().approval;
  const client = createMockChatClient({ chats: [chat] });
  await client.stopSubAgent(chat.chat.id, "sa-bypass");
  const { items } = await client.openChat(chat.chat.id);
  expect(items.find((item) => item.id === "req-tests")).toMatchObject({
    state: "pending",
  });
});

test("stopping a sub-agent stops the background tasks it owns and no others", async () => {
  const fixture = claudeTasks();
  const client = createMockChatClient({ chats: [fixture.chat] });
  const id = fixture.chat.chat.id;
  const agent = fixture.chat.chat.sub_agents[0]!.id;
  await client.stopSubAgent(id, agent);
  const tasks = (await client.openChat(id)).chat.background_tasks;
  const state = (task: string) => tasks.find((one) => one.id === task)?.state;
  expect(state("bt-mcp")).toBe("stopped");
  expect(state("bt-run")).toBe("running");
});

test("Trash stops an idle Chat's running background tasks before it moves", async () => {
  const fixture = claudeTasks();
  const client = createMockChatClient({ chats: [fixture.chat] });
  const id = fixture.chat.chat.id;
  await client.trash(id);
  const { chat } = await client.openChat(id);
  expect(chat.retention).toBe("trashed");
  expect(chat.background_tasks.some((task) => task.state === "running")).toBe(
    false,
  );
  expect(
    chat.background_tasks.find((task) => task.id === "bt-run"),
  ).toMatchObject({ state: "stopped", stopped_by: "ticketd" });
});

test("Quit counts an idle Chat that has a running background task", async () => {
  const fixture = claudeTasks();
  const client = createMockChatClient({ chats: [fixture.chat] });
  const seen: { chats: number }[] = [];
  client.onQuitRequested((stopping) => seen.push(stopping));
  client.requestQuit();
  expect(seen).toEqual([expect.objectContaining({ chats: 1 })]);
});

test("Git telemetry defaults cleanly for non-git vs branched Chats and supports configurable overrides, commits, and PR links", async () => {
  const client = createMockChatClient({
    chats: [
      { chat: chatState({ id: "plain", title: "Plain folder" }) },
      {
        chat: chatState({
          id: "git-chat",
          title: "Git Chat",
          folder: { branch: { kind: "branch", name: "chat-7277" } },
        }),
      },
    ],
    gitStatus: {
      "git-chat": {
        ahead: 2,
        dirty_count: 3,
        staged_count: 1,
        pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
      },
    },
  });

  await expect(client.gitStatus("plain")).resolves.toEqual({
    is_git_repo: false,
    branch: null,
    detached: false,
    ahead: 0,
    behind: 0,
    dirty_count: 0,
    staged_count: 0,
    dirty_added: 0,
    dirty_removed: 0,
    pr_url: null,
  });

  await expect(client.gitStatus("git-chat")).resolves.toEqual({
    is_git_repo: true,
    branch: "chat-7277",
    detached: false,
    ahead: 2,
    behind: 0,
    dirty_count: 3,
    staged_count: 1,
    dirty_added: 0,
    dirty_removed: 0,
    pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
  });

  await expect(client.gitCommit("git-chat", "   ")).rejects.toThrow(
    "Commit message cannot be empty.",
  );

  const committed = await client.gitCommit("git-chat", "feat: guard dev runs");
  expect(committed.summary).toBe("feat: guard dev runs");
  expect(committed.files_changed).toBe(3);
  expect(committed.status.ahead).toBe(3);
  expect(committed.status.dirty_count).toBe(0);
  expect(client.gitCommits).toEqual([
    { chatId: "git-chat", message: "feat: guard dev runs" },
  ]);

  await expect(client.gitCommit("git-chat", "feat: clean")).rejects.toThrow(
    "There are no changes to commit.",
  );

  await expect(client.gitOpenPr("git-chat")).resolves.toBe(
    "https://github.com/org/repo/compare/chat-7277?expand=1",
  );
  expect(client.openedPrUrls).toEqual([
    "https://github.com/org/repo/compare/chat-7277?expand=1",
  ]);
  await expect(client.gitOpenPr("plain")).rejects.toMatchObject({
    code: "failed",
  });

  client.setGitStatus("plain", {
    is_git_repo: true,
    branch: "feat/new",
    ahead: 1,
    dirty_count: 2,
  });
  expect((await client.gitStatus("plain")).branch).toBe("feat/new");
});

test("listAttentionChats includes archived approval and question Chats in active while keeping all archived Chats", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "c-active", title: "Active", activity: "idle" }),
        updated_at: "2026-12-01T00:04:00Z",
      },
      {
        chat: chatState({
          id: "c-arch-approval",
          title: "Archived approval",
          retention: "archived",
          activity: "waiting",
        }),
        items: [
          {
            id: "req-a",
            at: "2026-12-01T00:03:00Z",
            kind: "request",
            request: "approval",
            title: "Run tests",
            state: "pending",
            options: [{ id: "allow", label: "Allow" }],
            free_text: false,
          },
        ],
        updated_at: "2026-12-01T00:03:00Z",
      },
      {
        chat: chatState({
          id: "c-arch-question",
          title: "Archived question",
          retention: "archived",
          activity: "waiting",
        }),
        items: [
          {
            id: "req-q",
            at: "2026-12-01T00:02:00Z",
            kind: "request",
            request: "question",
            title: "Which path?",
            state: "pending",
            options: [{ id: "a", label: "Option A" }],
            free_text: false,
          },
        ],
        updated_at: "2026-12-01T00:02:00Z",
      },
      {
        chat: chatState({
          id: "c-arch-failed",
          title: "Archived failed",
          retention: "archived",
          activity: "idle",
          problem: { kind: "failed", title: "Failed", past: false },
        }),
        updated_at: "2026-12-01T00:01:00Z",
      },
      {
        chat: chatState({
          id: "c-arch-idle",
          title: "Archived idle",
          retention: "archived",
          activity: "idle",
        }),
        updated_at: "2026-12-01T00:00:00Z",
      },
      {
        chat: chatState({
          id: "c-trashed",
          title: "Trashed",
          retention: "trashed",
          activity: "idle",
          problem: { kind: "failed", title: "Failed", past: false },
        }),
        updated_at: "2026-12-01T00:05:00Z",
      },
    ],
  });

  const attention = await client.listAttentionChats();
  expect(attention.active.map((row) => row.id)).toEqual([
    "c-active",
    "c-arch-approval",
    "c-arch-question",
  ]);
  expect(attention.archived.map((row) => row.id)).toEqual([
    "c-arch-approval",
    "c-arch-question",
    "c-arch-failed",
    "c-arch-idle",
  ]);
});
