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

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string) =>
    command === "workspace_change_token" ? 1 : [],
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
  fireEvent.click(screen.getByRole("button", { name: "Context" }));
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
