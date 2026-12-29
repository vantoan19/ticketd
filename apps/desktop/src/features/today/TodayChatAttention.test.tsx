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
        chat={chat}
        disabled={false}
        shortcutsAfter={0}
        openChat={openChat}
        giveToAnother={() => {}}
        perform={perform}
      />
    </ChatClientContext>,
  );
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
