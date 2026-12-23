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
import { ChatClientContext } from "@/features/chats/client";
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

async function open(chat: MockChat, inputs: ChatAgents["inputs"] = []) {
  const mock = createMockChatClient({ chats: [chat] });
  const send = vi.fn(async () => {});
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ChatClientContext
        value={{
          ...mock,
          send,
          agents: async () => ({ choices: [reviewer], inputs }),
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
  return { send };
}

const input = (message_id: string) => ({
  message_id,
  agent_id: reviewer.id,
  agent_name: reviewer.name,
});

test("sends to the Agent chosen in the composer", async () => {
  const { send } = await open({
    chat: chatState({ id: "c1", title: "Checkout" }),
  });
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Ask an Agent" }),
    { key: "Enter" },
  );
  fireEvent.click(screen.getByRole("menuitem", { name: /Reviewer/ }));
  const box = screen.getByLabelText("Message Codex");
  fireEvent.change(box, { target: { value: "Is it safe?" } });
  fireEvent.keyDown(box, { key: "Enter" });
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
  expect(screen.getByText("Reviewer", { selector: "p" })).toBeTruthy();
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
    await screen.findByRole("button", { name: "Stop asking Reviewer" }),
  ).toBeTruthy();
});
