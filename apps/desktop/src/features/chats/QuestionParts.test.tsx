// @vitest-environment jsdom
import { useState } from "react";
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
import type { PartsDraft } from "@/features/chats/question-drafts";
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
    name: "Where?",
  });
  expect(
    requestCard.querySelector(
      '[data-slot="status-dot"][data-tone="attention"]',
    ),
  ).not.toBeNull();
  expect(
    [...requestCard.querySelectorAll(".chat-request-age")].some(
      (el) => el.querySelector("time")?.dateTime === request.at,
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
  expect(screen.getByRole("heading", { name: "What?" }));
  expect(screen.queryByText("Where?")).toBeNull();
  expect(document.activeElement).toBe(button("Number"));
  expect(screen.getByText("2 of 3")).toBeTruthy();

  // Several answers, one of them written.
  await user.keyboard(" {ArrowDown} ");
  const other = screen.getByRole("textbox", { name: "Something else" });
  // Digits written in an answer must not choose or toggle an option.
  // jsdom gives the textarea and surrounding pane resize handle the same box.
  other.focus();
  await user.keyboard("The date is 12/9");
  expect(other).toHaveProperty("value", "The date is 12/9");
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(
    screen.getByRole("textbox", { name: "Queue for Codex" }),
  );
  await user.keyboard("123456789");
  expect(answer).not.toHaveBeenCalled();
  expect(screen.getByText("3 chosen")).toBeTruthy();

  // The answers are kept while the person is elsewhere.
  await openChat("Other Chat");
  await openChat("Asking Chat");
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: "Something else",
    }).value,
  ).toBe("The date is 12/9");
  expect(button("Amount").getAttribute("aria-pressed")).toBe("true");

  fireEvent.click(button("Next question"));
  expect(button("Send answers").hasAttribute("disabled")).toBe(true);
  // jsdom gives every element the same box, so a real click here would hit a resize handle.
  fireEvent.change(screen.getByRole("textbox", { name: "Which language?" }), {
    target: { value: "Swedish" },
  });
  fireEvent.click(button("Back"));
  fireEvent.click(button("Back"));
  expect(document.activeElement).toBe(button("Here"));
  fireEvent.click(button("Here"));
  fireEvent.click(button("Next question"));
  fireEvent.click(button("Next question"));
  expect(
    screen.getByRole("textbox", { name: "Which language?" }),
  ).toHaveProperty("value", "Swedish");
  fireEvent.click(button("Send answers"));

  await waitFor(() => expect(answer).toHaveBeenCalled());
  expect(answer.mock.calls).toEqual([
    [
      "c1",
      "parts",
      {
        answers: [
          { question_id: "Where?", values: ["Here"] },
          {
            question_id: "What?",
            values: ["Number", "Amount", "The date is 12/9"],
          },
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

test("all nine shortcuts choose multiple answers in the supplied order", async () => {
  const user = userEvent.setup();
  const onSend = vi.fn();
  const labels = [
    "Planning",
    "Build",
    "Review",
    "Sync",
    "Documentation",
    "Accessibility",
    "Search",
    "Notifications",
    "Settings",
  ];
  function Editor() {
    const [draft, setDraft] = useState<PartsDraft>();
    return (
      <QuestionParts
        parts={[part("What changed?", labels, true)]}
        draft={draft}
        sending={false}
        onDraft={setDraft}
        onSend={onSend}
        onLeave={() => {}}
      />
    );
  }
  render(<Editor />);
  screen.getByRole("button", { name: "Planning" }).focus();
  await user.keyboard("987654321");
  expect(screen.getByRole("status").textContent).toBe("9 chosen");
  expect(onSend).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "Send answers" }));
  expect(onSend.mock.calls).toEqual([
    [[{ question_id: "What changed?", values: labels }]],
  ]);
});
