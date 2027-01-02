// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatsView } from "@/features/chats/ChatsView";
import { ChatProvider } from "@/features/chats/ChatProvider";
import {
  ChatClientContext,
  ChatError,
  type ChatClient,
} from "@/features/chats/client";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import type { ChatAgents } from "@/features/chats/recipient";
import { StatusLineRegion } from "@/components/ui/status-line";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";

/** What the reads beside a transcript answer, by command; nothing otherwise. */
const reads = vi.hoisted(() => new Map<string, unknown>());
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string) =>
    command === "workspace_change_token" ? 1 : (reads.get(command) ?? []),
}));
Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Object.defineProperty(window, "matchMedia", {
  value: () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }),
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  reads.clear();
});

const reviewer = {
  id: "agent-reviewer",
  name: "Reviewer",
  handle: "reviewer",
};
const at = "2026-12-22T00:00:00.000Z";

const memory = {
  id: "memory:m1",
  version: "1",
  kind: "memory" as const,
  body: "Refunds need two approvals.",
};

async function open(
  chat: MockChat,
  inputs: ChatAgents["inputs"] = [],
  more: Partial<ChatAgents> = {},
  {
    others = [],
    continueChat,
  }: { others?: MockChat[]; continueChat?: ChatClient["continueChat"] } = {},
) {
  const mock = createMockChatClient({ chats: [chat, ...others] });
  const send = vi.fn(async () => {});
  const queue = vi.fn(async () => {});
  const removeQueued = vi.fn(async () => {});
  const previewContext = vi.fn(async () => [memory]);
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ChatClientContext
        value={{
          ...mock,
          send,
          queue,
          removeQueued,
          previewContext,
          ...(continueChat && { continueChat }),
          agents: async () => ({ choices: [reviewer], inputs, ...more }),
        }}
      >
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );
  await screen.findByRole("heading", { name: chat.chat.title });
  return { send, queue, previewContext };
}

const input = (message_id: string) => ({
  message_id,
  agent_id: reviewer.id,
  agent_name: reviewer.name,
});

/** Chooses Reviewer by their handle, the way an ordinary Chat asks an Agent. */
async function ask() {
  const box = screen.getByRole("textbox", { name: /^Message / });
  fireEvent.change(box, { target: { value: "@rev", selectionStart: 4 } });
  fireEvent.mouseDown(await screen.findByRole("option", { name: /Reviewer/ }));
}

function sendWords(text: string) {
  const box = screen.getByRole("textbox", { name: /^Message / });
  fireEvent.change(box, { target: { value: text } });
  fireEvent.keyDown(box, { key: "Enter" });
}

test("the Chat list says who is responsible after a handoff", async () => {
  await open({
    chat: chatState({
      id: "c1",
      title: "Checkout",
      agent_name: "Reviewer",
      harness: { id: "claude-code", name: "Claude Code" },
    }),
  });

  expect(
    screen.getByRole("button", { name: /^Checkout\s*, Reviewer,/ }),
  ).toBeTruthy();
});

test.each([true, false])(
  "the model picker shows the Chat-only scope only for an override (%s)",
  async (override) => {
    await open({
      chat: chatState({
        id: "c1",
        title: "Checkout",
        agent_name: "Builder",
        for_this_chat_only: override,
        harness: { id: "claude-code", name: "Claude Code" },
      }),
    });

    fireEvent.click(screen.getByRole("button", { name: "Claude Code" }));
    expect(
      Boolean(screen.queryByText("Builder · Claude Code for this Chat only")),
    ).toBe(override);
  },
);

test("sends to the Agent chosen in the composer", async () => {
  const { send } = await open({
    chat: chatState({ id: "c1", title: "Checkout" }),
  });
  await ask();
  sendWords("Is it safe?");
  await waitFor(() =>
    expect(send).toHaveBeenCalledWith(
      "c1",
      "Is it safe?",
      [],
      undefined,
      undefined,
      reviewer.id,
    ),
  );
});

test("says who was asked and who answered, and who a queued message is for", async () => {
  await open(
    {
      chat: chatState({
        id: "c1",
        title: "Checkout",
        queue: [{ id: "q1", text: "Next one" }],
      }),
      items: [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Is it safe?",
          delivery: "delivered",
          turn_id: "t1",
        },
        {
          id: "r1",
          at,
          kind: "response",
          text: "It can charge twice.",
          state: "complete",
          turn_id: "t1",
        },
      ],
    },
    [input("u1"), input("q1")],
  );
  expect(await screen.findAllByText("To Reviewer")).toHaveLength(2);
  expect(screen.getByText("Reviewer", { selector: "strong" })).toBeTruthy();
});

test("offers to resume only the advice of the answer that was cut off", async () => {
  const turn = (id: string, text: string) => [
    {
      id: `u${id}`,
      at,
      kind: "user" as const,
      text,
      delivery: "delivered" as const,
      turn_id: `t${id}`,
    },
    {
      id: `r${id}`,
      at,
      kind: "response" as const,
      text: `Answer ${id}.`,
      state: "complete" as const,
      turn_id: `t${id}`,
    },
  ];
  const advice = (id: string) => ({
    id: `a${id}`,
    lead_chat_id: "c1",
    lead_message_id: `u${id}`,
    discussion_request_id: null,
    lead_agent_id: reviewer.id,
    adviser_id: "agent-payments",
    adviser_name: "Payments",
    question: "Is it idempotent?",
    chat_id: `advice-${id}`,
    attempt: 1,
    state: "answered",
    answer: "Yes.",
    stop_unconfirmed: false,
    with_next_message: false,
  });
  reads.set("chat_advice", [advice("1"), advice("2")]);
  await open(
    {
      chat: chatState({
        id: "c1",
        title: "Checkout",
        activity: "interrupted",
      }),
      items: [...turn("1", "Is it safe?"), ...turn("2", "And twice?")],
    },
    [input("u1"), input("u2")],
  );
  expect(
    await screen.findAllByRole("button", { name: "Resume with reply" }),
  ).toHaveLength(1);
});

test.each([
  ["answered", "Yes.", "Resume with reply"],
  ["interrupted", null, "Resume"],
])(
  "offers a Harness switch while Discussion advice is %s",
  async (state, answer, resume) => {
    reads.set("chat_source", {
      discussion_id: "discussion-1",
      source: { kind: "ticket", id: "ticket-1" },
      ticket_reference: "T-1",
    });
    reads.set("chat_advice", [
      {
        id: "advice-1",
        lead_chat_id: "c1",
        lead_message_id: "u1",
        discussion_request_id: null,
        lead_agent_id: reviewer.id,
        adviser_id: "agent-payments",
        adviser_name: "Payments",
        question: "Is it idempotent?",
        chat_id: "advice-chat",
        attempt: 1,
        state,
        answer,
        stop_unconfirmed: false,
        with_next_message: false,
      },
    ]);
    const { send } = await open(
      {
        chat: chatState({
          id: "c1",
          title: "Checkout",
          activity: "interrupted",
          problem: { kind: "failed", title: "Turn interrupted", past: true },
        }),
        items: [
          {
            id: "u1",
            at,
            kind: "user",
            text: "Is it safe?",
            delivery: "delivered",
          },
        ],
      },
      [input("u1")],
      { answering: reviewer },
    );
    await screen.findByRole("button", { name: "Comment only" });
    expect(screen.queryByRole("textbox", { name: /^Message / })).toBeNull();
    await screen.findByRole("button", { name: resume });

    fireEvent.keyDown(
      await screen.findByRole("button", { name: "Switch Harness" }),
      {
        key: "Enter",
      },
    );
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /^Claude Code/ }),
    );
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", {
      name: "Message Claude Code",
    });
    await waitFor(() => expect(document.activeElement).toBe(box));
    expect(box.value).toBe("Continue from where you stopped.");

    fireEvent.click(screen.getByRole("button", { name: "Stay with Codex" }));
    const comment = await screen.findByRole("button", { name: "Comment only" });
    await waitFor(() =>
      expect(document.activeElement).toBe(
        comment.closest("[data-agent-paused]"),
      ),
    );
    expect(screen.queryByRole("textbox", { name: /^Message / })).toBeNull();
    expect(screen.getByRole("button", { name: resume })).toBeTruthy();
    expect(send).not.toHaveBeenCalled();
  },
);

test("editing a queued message keeps who it was for", async () => {
  await open(
    {
      chat: chatState({
        id: "c1",
        title: "Checkout",
        queue: [{ id: "q1", text: "Next one" }],
      }),
    },
    [input("q1")],
  );
  await screen.findByText("To Reviewer");
  fireEvent.click(
    screen.getByRole("button", { name: "Edit in the message box" }),
  );
  expect(
    await screen.findByRole("button", {
      name: "Sending to Reviewer. Choose an Agent",
    }),
  ).toBeTruthy();
});

async function skipMemory() {
  fireEvent.click(await screen.findByRole("button", { name: "Context" }));
  fireEvent.click(await screen.findByRole("checkbox", { name: memory.body }));
}

test("shows the chosen Agent's saved memory and leaves out what is unticked", async () => {
  const { send, previewContext } = await open({
    chat: chatState({ id: "c1", title: "Checkout" }),
  });
  expect(screen.queryByRole("button", { name: "Context" })).toBeNull();
  expect(previewContext).not.toHaveBeenCalled();
  await ask();
  await skipMemory();
  sendWords("Is it safe?");
  await waitFor(() =>
    expect(send).toHaveBeenCalledWith(
      "c1",
      "Is it safe?",
      [],
      undefined,
      undefined,
      reviewer.id,
      [memory.id],
    ),
  );
  // The skip was for that one message.
  sendWords("And now?");
  await waitFor(() =>
    expect(send).toHaveBeenLastCalledWith(
      "c1",
      "And now?",
      [],
      undefined,
      undefined,
      reviewer.id,
    ),
  );
});

test("shows what words typed with no recipient will be given where an Agent answers them", async () => {
  const { send, previewContext } = await open(
    { chat: chatState({ id: "c1", title: "Checkout" }) },
    [],
    { answering: reviewer },
  );
  await skipMemory();
  expect(previewContext).toHaveBeenCalledWith(
    expect.objectContaining({ chatId: "c1" }),
  );
  sendWords("Is it safe?");
  await waitFor(() =>
    expect(send).toHaveBeenCalledWith(
      "c1",
      "Is it safe?",
      [],
      undefined,
      undefined,
      undefined,
      [memory.id],
    ),
  );
});

test("Undo queues a removed message for whoever it was for, leaving out what it did", async () => {
  const { queue } = await open(
    {
      chat: chatState({
        id: "c1",
        title: "Checkout",
        queue: [{ id: "q1", text: "Next one" }],
      }),
    },
    [input("q1")],
    { skipped: [{ message_id: "q1", excluded: [memory.id] }] },
  );
  await screen.findByText("To Reviewer");
  fireEvent.click(screen.getByRole("button", { name: "Remove from queue" }));
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(queue).toHaveBeenCalledWith(
      "c1",
      "Next one",
      undefined,
      undefined,
      undefined,
      reviewer.id,
      [memory.id],
    ),
  );
});

test("editing a queued message keeps what it left out", async () => {
  const { send } = await open(
    {
      chat: chatState({
        id: "c1",
        title: "Checkout",
        queue: [{ id: "q1", text: "Next one" }],
      }),
    },
    [input("q1")],
    { skipped: [{ message_id: "q1", excluded: [memory.id] }] },
  );
  await screen.findByText("To Reviewer");
  fireEvent.click(
    screen.getByRole("button", { name: "Edit in the message box" }),
  );
  await screen.findByRole("button", {
    name: "Sending to Reviewer. Choose an Agent",
  });
  fireEvent.click(screen.getByRole("button", { name: "Context · 1 skipped" }));
  expect(
    await screen.findByRole("checkbox", { name: memory.body }),
  ).toHaveProperty("checked", false);
  expect(send).not.toHaveBeenCalled();
});

test("asks an Agent on another app in a new Chat, and a retry asks the same one", async () => {
  const continueChat = vi
    .fn<NonNullable<ChatClient["continueChat"]>>()
    .mockRejectedValueOnce(new ChatError("failed", "Claude is not ready."))
    .mockResolvedValue({ chat_id: "c2" });
  const writer = {
    id: "agent-writer",
    name: "Writer",
    handle: "writer",
    reason: "this Chat runs on codex, and Writer runs with claude-code",
  };
  const { send } = await open(
    { chat: chatState({ id: "c1", title: "Checkout" }) },
    [],
    { elsewhere: [writer] },
    {
      others: [{ chat: chatState({ id: "c2", title: "Release notes" }) }],
      continueChat,
    },
  );
  const box = await screen.findByLabelText("Message Codex");
  fireEvent.change(box, { target: { value: "@wri", selectionStart: 4 } });
  fireEvent.mouseDown(await screen.findByRole("option", { name: /Writer/ }));
  expect(
    screen.getByText(/Sending starts a new Chat that continues this one/),
  ).toBeTruthy();

  sendWords("Write it up");
  await waitFor(() => expect(continueChat).toHaveBeenCalledTimes(1));
  // The failed send keeps the words; pressing again repeats the same request.
  await waitFor(() => expect(box).toHaveProperty("readOnly", false));
  sendWords("Write it up");
  await screen.findByRole("heading", { name: "Release notes" });

  expect(continueChat).toHaveBeenCalledTimes(2);
  const [first, second] = continueChat.mock.calls.map(([input]) => input);
  expect(second).toEqual(first);
  expect(first).toMatchObject({
    chat_id: "c1",
    agent_id: writer.id,
    message: "Write it up",
  });
  expect(send).not.toHaveBeenCalled();
});

const exchange: MockChat = {
  chat: chatState({ id: "c1", title: "Checkout" }),
  items: [
    {
      id: "u1",
      at,
      kind: "user",
      text: "Is it safe?",
      delivery: "delivered",
      turn_id: "t1",
    },
    {
      id: "r1",
      at,
      kind: "response",
      text: "It can charge twice.",
      state: "complete",
      turn_id: "t1",
    },
  ],
};

test("names in the header the Agent the message box is set to", async () => {
  const payments = {
    id: "agent-payments",
    name: "Payments",
    handle: "payments",
  };
  await open(
    exchange,
    [{ message_id: "u1", agent_id: payments.id, agent_name: payments.name }],
    { choices: [reviewer, payments], answering: reviewer },
  );
  expect(
    await screen.findByRole("button", {
      name: "Sending to Reviewer. Choose an Agent",
    }),
  ).toBeTruthy();
  expect(
    screen.getByText("@reviewer", { selector: ".chat-recipient" }),
  ).toBeTruthy();
});

test("counts the Agents asked at once by how they stand", async () => {
  const advice = (id: string, state: string, answer: string | null) => ({
    id,
    lead_chat_id: "c1",
    lead_message_id: "u1",
    discussion_request_id: null,
    lead_agent_id: reviewer.id,
    adviser_id: `agent-${id}`,
    adviser_name: id,
    question: "Is the key kept?",
    chat_id: null,
    attempt: 1,
    state,
    answer,
    stop_unconfirmed: false,
    with_next_message: false,
  });
  reads.set("chat_advice", [
    advice("Payments", "answered", "Yes."),
    advice("Tax", "timed_out", null),
    advice("Docs", "asking", null),
  ]);
  await open(exchange, [input("u1")], { answering: reviewer });
  expect(await screen.findByText("Reviewer asked 3 Agents")).toBeTruthy();
  expect(screen.getByText("1 no reply · 1 working · 1 replied")).toBeTruthy();
});

test("lists under a message what it supplied to the Agent", async () => {
  reads.set("chat_message_references", [
    {
      message_id: "u1",
      agent_id: reviewer.id,
      items: [{ section_id: memory.id, kind: "memory", memory: memory.body }],
    },
  ]);
  await open(exchange, [input("u1")]);
  const summary = await screen.findByText("Message references");
  expect(summary.closest("details")?.textContent).toContain(memory.body);
});

test("a handed-off message says what it carried once", async () => {
  reads.set("chat_message_references", [
    {
      message_id: "u1",
      agent_id: reviewer.id,
      items: [{ section_id: memory.id, kind: "memory", memory: memory.body }],
    },
  ]);
  const side = (id: string, name: string) => ({
    agent: { id, name },
    harness: { id: "codex", name: "Codex" },
  });
  await open(
    {
      ...exchange,
      items: [
        {
          id: "h1",
          at,
          kind: "handover",
          handover_id: "h1",
          from: side("agent-builder", "Builder"),
          to: side(reviewer.id, "Reviewer"),
          parts: 2,
        },
        ...(exchange.items ?? []),
      ],
    },
    [input("u1")],
  );
  expect(await screen.findByText("2 things sent with this")).toBeTruthy();
  expect(screen.queryByText("Message references")).toBeNull();
});
