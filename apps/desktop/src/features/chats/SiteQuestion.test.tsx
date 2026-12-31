// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
import { StatusLineRegion } from "@/components/ui/status-line";
import { ActivityDock } from "@/features/chats/ActivityDock";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import {
  ChatClientContext,
  transcriptItemSchema,
} from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { isPlainApproval } from "@/features/chats/model";
import { QuestionDrafts } from "@/features/chats/question-drafts";
import { TestReads } from "@/lib/workspace-reads/testing";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

// As the host sends it.
const question = transcriptItemSchema.parse({
  kind: "request",
  id: "site-1",
  at: "2026-12-31T10:00:00Z",
  request: "approval",
  title: "Codex wants to use localhost:5173 in a browser",
  reason: "To check that a new title is saved.",
  options: [
    { id: "allow", label: "Allow for this task", approval_scope: "allow_once" },
    {
      id: "always_allow",
      label: "Always allow here",
      approval_scope: "allow_always",
    },
    { id: "deny", label: "Don't allow", approval_scope: "deny_once" },
  ],
  state: "pending",
  browser_site: { origin: "http://localhost:5173" },
});

test("a question about a site is answered like one about access", () => {
  if (question.kind !== "request") throw new Error("Expected a request");
  const answer = vi.fn(async () => {});
  render(
    <ChatClientContext value={createMockChatClient()}>
      <ActivityDock
        chat={chatState({ id: "c1", title: "Chat", activity: "waiting" })}
        requests={[question]}
        onAnswer={answer}
        questionDrafts={new QuestionDrafts()}
        onLeave={() => {}}
      />
    </ChatClientContext>,
  );

  const what = screen.getByRole("button", { name: "What it can do" });
  expect(what.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("list")).toBeNull();
  fireEvent.click(what);
  expect(
    screen.getAllByRole("listitem").map((line) => line.textContent),
  ).toEqual([
    "Look only. It can’t click, type or save.",
    "Everything this Chat’s agent runs shares it.",
  ]);

  const choice = (name: RegExp) => screen.getByRole("button", { name });
  expect(
    [/Don't allow/, /Always allow here/, /Allow for this task/].map((name) => [
      choice(name).getAttribute("aria-keyshortcuts"),
      choice(name).getAttribute("data-variant"),
      choice(name).closest("[class^='ui-footer-']")?.className,
    ]),
  ).toEqual([
    ["3", "ghost-destructive", "ui-footer-leading"],
    ["2", "outline", "ui-footer-trailing"],
    ["1", "default", "ui-footer-trailing"],
  ]);

  // The second click of a double-click was meant for the card before this one.
  fireEvent.click(choice(/Allow for this task/), { detail: 2 });
  expect(answer).not.toHaveBeenCalled();
  fireEvent.click(choice(/Always allow here/), { detail: 1 });
  expect(answer).toHaveBeenCalledExactlyOnceWith("site-1", {
    option_id: "always_allow",
  });
  // Nowhere else offers buttons that would answer it without these words.
  expect(isPlainApproval(question)).toBe(false);
});

test("a question about a site that is over says what was asked", async () => {
  const over = (id: string, state: "answered" | "expired", outcome?: string) =>
    transcriptItemSchema.parse({ ...question, id, state, outcome });
  render(
    <ChatClientContext
      value={createMockChatClient({
        chats: [
          {
            chat: chatState({ id: "c1", title: "Site chat" }),
            items: [
              over("site-1", "answered", "You chose Always allow"),
              over("site-2", "expired"),
            ],
          },
        ],
      })}
    >
      <ChatProvider>
        <StatusLineRegion>
          <TestReads>
            <ChatsView />
          </TestReads>
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Site chat/ }));

  for (const words of ["You chose Always allow", "Expired"])
    expect(
      await screen.findByText(
        `${words} · Codex wants to use localhost:5173 in a browser`,
      ),
    ).toBeTruthy();
});
