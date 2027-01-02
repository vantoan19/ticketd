// @vitest-environment jsdom
// A Chat can change who does its work: each Turn keeps the name of the Harness that
// wrote it.
import { TestReads } from "@/lib/workspace-reads/testing";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { findChatMatches } from "@/features/chats/chat-transcript-tools";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { turns } from "@/features/chats/model";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  localStorage.clear();
});

const at = "2026-11-10T10:00:00Z";
const turn = (id: string, harness: string, name: string): TranscriptItem[] => [
  {
    id: `turn:${id}`,
    at,
    kind: "turn",
    turn_id: id,
    started_at: at,
    ended_at: at,
    outcome: "completed",
    harness: { id: harness, name },
  },
  {
    id: `u-${id}`,
    at,
    kind: "user",
    turn_id: id,
    text: `Ask ${id}`,
    delivery: "delivered",
  },
  {
    id: `w-${id}`,
    at,
    kind: "marker",
    turn_id: id,
    reason: "warning",
    message: "A server did not start.",
  },
  {
    id: `r-${id}`,
    at,
    kind: "response",
    turn_id: id,
    text: `Done ${id}.`,
    state: "complete",
  },
];
/** What Codex did, then what Claude Code did after the Chat moved to it. */
const items = [
  ...turn("first", "codex", "Codex"),
  ...turn("second", "claude-code", "Claude Code"),
];

test("each Turn of a switched Chat is shown under its own Harness", async () => {
  const state = chatState({ id: "moved", title: "Limiter" });
  const client = createMockChatClient({
    chats: [
      {
        chat: {
          ...state,
          harness: { ...state.harness, id: "claude-code", name: "Claude Code" },
        },
        items,
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Limiter/ }));
  await screen.findByText("Done first.");
  const authors = [
    ...document.querySelectorAll(".chat-turn-author, .chat-reply-author"),
  ].map((author) => author.textContent);
  expect(authors).toEqual(["Codex", "Claude Code"]);
});

test("search finds an old Turn's words under the Harness that wrote them", () => {
  const parts = turns(items, { activity: "idle", problem: null });
  const found = findChatMatches(parts, "Codex warning", [], "Claude Code");
  expect(found.map((match) => match.anchor)).toEqual(["warnings:w-first"]);
});
