// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import type { Advice } from "@/lib/api/advice";
import { AdviceNotes } from "./AdviceNotes";

const bridge = vi.hoisted(() => ({
  advice: [] as unknown[],
  calls: [] as [string, unknown][],
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: unknown) => {
    bridge.calls.push([command, args]);
    if (command === "chat_advice") return bridge.advice;
    if (command === "advice_retry") return bridge.advice[0];
    return null;
  },
}));

const advice = (changes: Partial<Advice> = {}): Advice => ({
  id: "a1",
  lead_chat_id: "lead-chat",
  lead_message_id: "m1",
  discussion_request_id: "r1",
  lead_agent_id: "reviewer",
  adviser_id: "payments",
  adviser_name: "Payments",
  question: "Is it idempotent?",
  chat_id: "advice-chat",
  attempt: 1,
  state: "answered",
  answer: "No.",
  stop_unconfirmed: false,
  with_next_message: false,
  ...changes,
});

const requestChat = vi.fn();
const show = (unanswered = false, resumable = false) =>
  render(
    <ChatFeatureContext
      value={{
        overview: NO_CHAT_OVERVIEW,
        revision: 0,
        openRequest: null,
        chatRequest: null,
        requestChat,
      }}
    >
      <AdviceNotes
        agents={[]}
        chatId="lead-chat"
        requestId="r1"
        reloadKey="1"
        unanswered={unanswered}
        resumable={resumable}
      />
    </ChatFeatureContext>,
  );

beforeEach(() => {
  bridge.calls = [];
  requestChat.mockClear();
});
afterEach(cleanup);

test("an answer carries one link to the exchange and keeps its text private", async () => {
  bridge.advice = [
    advice(),
    advice({ id: "other", discussion_request_id: "r0" }),
  ];
  show();

  fireEvent.click(
    await screen.findByRole("button", { name: "Advice from Payments" }),
  );

  expect(screen.getAllByRole("button")).toHaveLength(1);
  expect(screen.queryByText("No.")).toBeNull();
  expect(requestChat).toHaveBeenCalledWith({
    kind: "open",
    chatId: "advice-chat",
    retention: "active",
  });
});

test("advice that timed out can be asked again", async () => {
  bridge.advice = [advice({ state: "timed_out", answer: null })];
  show();

  expect(
    await screen.findByText("No advice from Payments in time"),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual(["advice_retry", { adviceId: "a1" }]),
  );
});

test("interrupted advice waits for the person to resume", async () => {
  bridge.advice = [advice({ state: "interrupted", answer: null })];
  show();

  fireEvent.click(await screen.findByRole("button", { name: "Resume" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "chat_resume_queue",
      { chatId: "lead-chat" },
    ]),
  );
});

test("a stop that was not confirmed says the adviser may still be running", async () => {
  bridge.advice = [
    advice({ state: "cancelled", answer: null, stop_unconfirmed: true }),
  ];
  show();

  expect(await screen.findByText("Payments may still be running")).toBeTruthy();
});

test("saved advice is reused by resuming an answer that never came", async () => {
  bridge.advice = [advice()];
  show(true);

  fireEvent.click(await screen.findByRole("button", { name: "Resume" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "chat_resume_queue",
      { chatId: "lead-chat" },
    ]),
  );
});

test("late advice says it goes with the next message", async () => {
  bridge.advice = [advice({ attempt: 2, with_next_message: true })];
  show();
  await screen.findByText(
    "Advice from Payments arrived. It goes with your next message",
  );
});

test("an interrupted request without advice can be resumed", async () => {
  bridge.advice = [];
  show(true, true);
  fireEvent.click(await screen.findByRole("button", { name: "Resume" }));
  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "chat_resume_queue",
      { chatId: "lead-chat" },
    ]),
  );
});
