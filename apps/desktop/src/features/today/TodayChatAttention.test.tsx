// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext, type ChatSummary } from "@/features/chats/client";
import {
  createHostChatClient,
  type HostBridge,
} from "@/features/chats/host-client";
import { TodayChatAttention } from "./TodayChatAttention";
import type { TodayOperation } from "./TodayAttention";

const { useChat } = vi.hoisted(() => ({ useChat: vi.fn() }));
vi.mock("@/features/chats/use-chats", () => ({ useChat }));
afterEach(cleanup);

const chat: ChatSummary = {
  id: "chat",
  title: "Review the drawings",
  harness_name: "Codex",
  retention: "active",
  activity: "idle",
  muted: false,
  needs_you: true,
  tickets: [],
  created_at: "2026-12-29T08:00:00Z",
  updated_at: "2026-12-29T08:10:00Z",
  status: { rank: "failed", word: "Failed", unseen: false },
};

function renderAttention(invoke: HostBridge["invoke"], summary = chat) {
  const client = createHostChatClient({
    invoke,
    listen: async () => () => {},
    channel: () => undefined,
    pickFolder: async () => null,
    saveFile: async () => null,
  });
  const perform = vi.fn<(operation: TodayOperation) => void>();
  const openChat = vi.fn();
  render(
    <ChatClientContext value={client}>
      <TodayChatAttention
        chat={summary}
        disabled={false}
        shortcutsAfter={0}
        openChat={openChat}
        giveToAnother={() => {}}
        perform={perform}
      />
    </ChatClientContext>,
  );
  return { perform, openChat };
}

function failedChat(invoke: HostBridge["invoke"]) {
  useChat.mockReturnValue({
    snapshot: {
      chat: { retention: "active" },
      items: [
        {
          kind: "user",
          id: "message",
          text: "Use both drawings.",
          attachments: [{ id: "drawing" }, { id: "specification" }],
        },
        { kind: "turn", id: "turn", outcome: "failed" },
      ],
    },
    error: null,
  });
  const { perform, openChat } = renderAttention(invoke);
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  return { operation: perform.mock.calls[0]?.[0], openChat };
}

test("retry sends the saved message and every original attachment in order", async () => {
  const invoke = vi.fn(async () => {});
  const { operation } = failedChat(invoke);
  expect(operation?.delayed).toBe(true);
  expect(invoke).not.toHaveBeenCalled();
  await operation?.send();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("chat_retry_message", {
    chatId: "chat",
    turnId: "turn",
    messageId: "message",
    attachmentIds: ["drawing", "specification"],
  });
});

test("an unavailable attachment never falls back to sending a partial message", async () => {
  const invoke = vi.fn(async () => {
    throw {
      code: "gone",
      message:
        "An original attachment is unavailable. Open Chat and attach the file before sending again.",
    };
  });
  const { operation, openChat } = failedChat(invoke);
  await expect(operation?.send()).rejects.toMatchObject({ code: "gone" });
  expect(invoke.mock.calls).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));
  expect(openChat).toHaveBeenCalledOnce();
});

test("a connector approval keeps its place and must be reviewed in Chat", () => {
  const title = "An agent in this Chat wants to comment in Linear";
  const connectorOptions = [
    { id: "allow", label: "Allow once" },
    { id: "always_allow", label: "Always allow comments in Chats" },
    { id: "deny", label: "Decline" },
  ];
  useChat.mockReturnValue({
    snapshot: {
      chat: { retention: "active" },
      items: [
        {
          kind: "request",
          id: "linear-comment",
          request: "approval",
          title,
          state: "pending",
          options: connectorOptions,
          connector_approval: {
            connector: "linear",
            service: "Linear",
            place: "TST-1",
            before: null,
            exact: '{"body":"Validated the release notes."}',
            preview: {
              kind: "comment",
              markdown: "Validated the release notes.",
            },
          },
        },
        {
          kind: "request",
          id: "native-approval",
          request: "approval",
          title: "Run git status",
          state: "pending",
          options: [{ id: "allow", label: "Run command" }],
        },
      ],
    },
    error: null,
  });
  const invoke = vi.fn(async () => {});
  const { perform, openChat } = renderAttention(invoke, {
    ...chat,
    status: { rank: "approval", word: "Permission", unseen: false },
  });

  const focus =
    screen.queryByRole("form", { name: title }) ?? screen.getByRole("button");
  for (const key of ["1", "2", "3"]) fireEvent.keyDown(focus, { key });
  expect(perform).not.toHaveBeenCalled();
  for (const { label } of connectorOptions) {
    expect(screen.queryByRole("button", { name: label })).toBeNull();
  }
  expect(screen.queryByRole("button", { name: "Run command" })).toBeNull();
  expect(screen.getByText("1 of 2")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Review in Chat" }));
  expect(openChat).toHaveBeenCalledOnce();
  expect(perform).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

test("a harness approval can still be answered with a number key in Today", async () => {
  const title = "Codex wants to run git status";
  useChat.mockReturnValue({
    snapshot: {
      chat: { retention: "active" },
      items: [
        {
          kind: "request",
          id: "native-approval",
          request: "approval",
          title,
          state: "pending",
          options: [{ id: "allow", label: "Allow once" }],
        },
      ],
    },
    error: null,
  });
  const invoke = vi.fn(async () => {});
  const { perform } = renderAttention(invoke, {
    ...chat,
    status: { rank: "approval", word: "Permission", unseen: false },
  });
  expect(screen.getByRole("button", { name: /Allow once/ })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("form", { name: title }), { key: "1" });
  const operation = perform.mock.calls[0]?.[0];
  await operation?.send();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("chat_answer", {
    chatId: "chat",
    requestId: "native-approval",
    answer: { option_id: "allow" },
  });
});
