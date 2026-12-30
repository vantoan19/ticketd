// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { SETTLE_MS } from "@/features/agents/use-deliberate-press";
import { agentIssue } from "@/features/chats/agent-issue";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import type { PendingRequest } from "@/features/chats/model";
import { QuestionDrafts } from "@/features/chats/question-drafts";

afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
});

const approval = (more: Partial<PendingRequest> = {}): PendingRequest => ({
  id: "r1",
  at: "2026-12-20T10:00:00Z",
  kind: "request",
  request: "approval",
  title: "Scout wants to run a command",
  options: [
    { id: "allow", label: "Allow once", approval_scope: "allow_once" },
    { id: "deny", label: "Deny", approval_scope: "deny_once" },
  ],
  free_text: false,
  state: "pending",
  ...more,
});

const issue = (request: PendingRequest, answer = vi.fn(async () => {})) =>
  agentIssue({
    chat: chatState({ id: "c1", title: "Scout" }),
    items: [request],
    pending: [request],
    name: "Scout",
    handle: "scout",
    client: createMockChatClient(),
    run: () => {},
    answer,
    drafts: new QuestionDrafts(),
  });

test("the card shows the whole command, not only its short form", () => {
  render(
    issue(
      approval({ subject: "Delete the logs", command: "rm -rf logs && ls" }),
    ).card,
  );
  expect(screen.getByText("rm -rf logs && ls")).toBeTruthy();
  expect(screen.getByText("Delete the logs")).toBeTruthy();
});

test("a choice with a warning is left to the Chat's own view", () => {
  const found = issue(
    approval({
      options: [
        { id: "always", label: "Always allow", warning: "Runs unasked." },
        { id: "deny", label: "Deny", approval_scope: "deny_once" },
      ],
    }),
  );
  expect(found).toEqual({});
});

test("a double click answers once", async () => {
  let time = 0;
  vi.spyOn(performance, "now").mockImplementation(() => time);
  const answer = vi.fn(async () => {});
  render(issue(approval(), answer).card);
  const allow = screen.getByRole("button", { name: "Allow once" });

  // Too soon: another approval's buttons may have stood here.
  fireEvent.pointerDown(allow);
  fireEvent.click(allow, { detail: 1 });
  expect(answer).not.toHaveBeenCalled();

  time = SETTLE_MS;
  fireEvent.pointerDown(allow);
  fireEvent.click(allow, { detail: 1 });
  fireEvent.click(allow, { detail: 2 });
  await waitFor(() =>
    expect(answer).toHaveBeenCalledExactlyOnceWith("r1", {
      option_id: "allow",
    }),
  );
});
