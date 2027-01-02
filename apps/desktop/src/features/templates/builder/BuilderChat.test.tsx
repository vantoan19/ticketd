// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ChatClientContext, type ChatClient } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { BuilderChat } from "./BuilderChat";
import { readDraft } from "./draft-model";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const empty = readDraft(
  JSON.stringify({
    ticketd: "template",
    format: 1,
    name: "New template",
    version: 1,
    author: "Not given",
  }),
);

const ready = (id: string, name: string) => ({
  id,
  name,
  status: "ready" as const,
  supports_usage: false,
});

/** A client with all three apps, whose first `fail` starts do not work. */
function apps(fail = 0) {
  const mock = createMockChatClient({
    harnesses: [
      ready("antigravity", "Antigravity"),
      ready("claude-code", "Claude Code"),
      ready("codex", "Codex"),
    ],
  });
  const asked: Parameters<ChatClient["createChat"]>[0][] = [];
  const client: ChatClient = {
    ...mock,
    createChat: async (input) => {
      asked.push(input);
      if (asked.length <= fail) throw new Error("The app did not start.");
      return mock.createChat(input);
    },
  };
  return { client, asked };
}

const show = (client: ChatClient) =>
  render(
    <ChatClientContext value={client}>
      <TestReads>
        <BuilderChat
          draftId="d1"
          chatId={null}
          draft={empty}
          type={undefined}
          changes={0}
          onReview={() => {}}
        />
      </TestReads>
    </ChatClientContext>,
  );

/** The box, once an app can take a message. */
async function say(user: ReturnType<typeof userEvent.setup>, words: string) {
  const box = await screen.findByRole("textbox");
  await user.type(box, words);
  const send = screen.getByRole("button", { name: "Start Chat" });
  await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
  await user.click(send);
}

test("the first message makes the Chat that builds this draft", async () => {
  const user = userEvent.setup();
  const { client, asked } = apps();
  show(client);
  expect(await screen.findByText("What is it for?")).toBeTruthy();
  await say(user, "Evening classes");
  await waitFor(() => expect(asked).toHaveLength(1));
  expect(asked[0]).toMatchObject({
    template_draft: "d1",
    message: "Evening classes",
    folder: null,
  });
});

test("a suggestion fills the box and sends nothing", async () => {
  const user = userEvent.setup();
  const { client, asked } = apps();
  show(client);
  await user.click(
    await screen.findByRole("button", { name: "Renovating our kitchen" }),
  );
  expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe(
    "Renovating our kitchen",
  );
  expect(asked).toHaveLength(0);
});

test("Antigravity is not offered, and there is no folder to choose", async () => {
  const { client } = apps();
  show(client);
  fireEvent.click(await screen.findByRole("button", { name: /^Claude Code/ }));
  await screen.findByRole("textbox", { name: "Search models" });
  expect(screen.queryByText(/Antigravity/)).toBeNull();
  expect(screen.queryByText(/Scratch folder/)).toBeNull();
  expect(
    screen.queryByRole("heading", { name: "New Chat" })?.closest(".hidden"),
  ).not.toBeNull();
});

test("a Chat that does not start says so and can be sent again", async () => {
  const user = userEvent.setup();
  const { client, asked } = apps(1);
  show(client);
  await say(user, "Evening classes");
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe(
    "Evening classes",
  );
  await user.click(screen.getByRole("button", { name: "Start Chat" }));
  await waitFor(() => expect(asked).toHaveLength(2));
  expect(asked[1]).toMatchObject({ template_draft: "d1" });
});
