// @vitest-environment jsdom
import userEvent from "@testing-library/user-event";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { QuestionParts } from "@/features/chats/QuestionParts";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

const part = (prompt: string, labels: string[], multi_select = false) => ({
  id: prompt,
  prompt,
  multi_select,
  options: labels.map((label) => ({ id: label, label })),
});
const request: TranscriptItem = {
  id: "parts",
  at: "2026-11-10T10:00:00Z",
  kind: "request",
  request: "question",
  title: "Codex is asking you",
  options: [],
  free_text: false,
  state: "pending",
  parts: [
    part("Where?", ["Here", "There"]),
    part("What?", ["Number", "Amount"], true),
    part("Which language?", []),
  ],
};

test("three parts are answered, one is changed, and all go once", async () => {
  const user = userEvent.setup();
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Asking Chat",
          activity: "waiting",
        }),
        items: [request],
      },
      { chat: chatState({ id: "c2", title: "Other Chat" }), items: [] },
    ],
  });
  const answer = vi.spyOn(client, "answer");
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <StatusLineRegion>
          <TestReads>
            <ChatsView />
          </TestReads>
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );
  const openChat = async (title: string) => {
    fireEvent.click(
      await screen.findByRole("button", { name: new RegExp(`^${title}`) }),
    );
    await screen.findByRole("heading", { name: title });
  };
  const button = (name: string | RegExp) =>
    screen.getByRole("button", { name });

  await openChat("Asking Chat");
  const requestCard = screen.getByRole("group", {
    name: "Codex is asking you",
  });
  expect(
    requestCard.querySelector(
      '[data-slot="status-dot"][data-tone="attention"]',
    ),
  ).not.toBeNull();
  expect(
    [...requestCard.querySelectorAll(".chat-request-age")].some((el) =>
      /^Asked /.test(el.textContent?.trim() ?? ""),
    ),
  ).toBe(true);
  expect(
    button("Here").querySelector('[data-slot="button-key-hint"]')?.textContent,
  ).toBe("1");
  expect(
    button("There").querySelector('[data-slot="button-key-hint"]')?.textContent,
  ).toBe("2");
  // Number keys choose and Enter goes on; the next part takes the focus.
  button("Here").focus();
  await user.keyboard("2");
  expect(button("There").getAttribute("aria-pressed")).toBe("true");
  expect(button("Here").getAttribute("aria-pressed")).toBe("false");
  await user.keyboard("{Enter}");
  expect(screen.getByRole("group", { name: "Question 2 of 3: What?" }));
  expect(document.activeElement).toBe(button("Number"));
  expect(screen.getByText("1 of 3 answered")).toBeTruthy();

  // Several answers, one of them written.
  await user.keyboard(" {ArrowDown} ");
  // jsdom gives every element the same box, so a real click here would hit a resize handle.
  fireEvent.change(screen.getByRole("textbox", { name: "Something else" }), {
    target: { value: "The date" },
  });
  expect(screen.getByText(/^3 chosen\./)).toBeTruthy();

  // The answers are kept while the person is elsewhere.
  await openChat("Other Chat");
  await openChat("Asking Chat");
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: "Something else",
    }).value,
  ).toBe("The date");
  expect(button("Amount").getAttribute("aria-pressed")).toBe("true");

  fireEvent.click(button("Next question"));
  expect(button("Send answers").hasAttribute("disabled")).toBe(true);
  // jsdom gives every element the same box, so a real click here would hit a resize handle.
  fireEvent.change(screen.getByRole("textbox", { name: "Which language?" }), {
    target: { value: "Swedish" },
  });
  fireEvent.click(button("Change the answer to question 1"));
  expect(document.activeElement).toBe(button("Here"));
  fireEvent.click(button("Here"));
  fireEvent.click(button("Send answers"));

  await waitFor(() => expect(answer).toHaveBeenCalled());
  expect(answer.mock.calls).toEqual([
    [
      "c1",
      "parts",
      {
        answers: [
          { question_id: "Where?", values: ["Here"] },
          { question_id: "What?", values: ["Number", "Amount", "The date"] },
          { question_id: "Which language?", values: ["Swedish"] },
        ],
      },
    ],
  ]);
});

test("Enter on an answered part takes the choice that has the focus", async () => {
  const user = userEvent.setup();
  const onDraft = vi.fn();
  render(
    <QuestionParts
      parts={[part("Where?", ["Here", "There"])]}
      draft={{
        open: "Where?",
        answers: { "Where?": { values: ["Here"], other: "" } },
      }}
      sending={false}
      onDraft={onDraft}
      onSend={(answers) => onDraft(answers)}
      onLeave={() => {}}
    />,
  );
  screen.getByRole("button", { name: "There" }).focus();
  await user.keyboard("{Enter}");
  expect(onDraft).toHaveBeenLastCalledWith([
    { question_id: "Where?", values: ["There"] },
  ]);
});
