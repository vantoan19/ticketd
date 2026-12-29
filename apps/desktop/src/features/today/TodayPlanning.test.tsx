// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  ChatClientContext,
  unavailableChatClient,
} from "@/features/chats/client";
import { planningClient, type PlanningView } from "@/lib/api/today";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TodayPlanning } from "./TodayPlanning";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("shows the reason and helper, then skips a suggestion without adding it", async () => {
  const plan: PlanningView = {
    settings: {
      helper: { kind: "app", id: "codex" },
      fallback_app: "codex",
      hidden: false,
      weekday: false,
      weekday_minute: 480,
    },
    turn: {
      id: "turn",
      chat_id: "chat",
      state: "finished",
      started_at: 0,
      question: null,
      suggested: true,
    },
    suggestions: [
      {
        id: "suggestion",
        chat_id: "chat",
        target: { type: "text", words: "Get paper" },
        title: "Get paper",
        reason: "The order takes a week",
        recipient: null,
        helper_name: "Codex",
      },
    ],
    step: null,
    resets_at: null,
  };
  vi.spyOn(planningClient, "view").mockImplementation(async () => plan);
  const decide = vi
    .spyOn(planningClient, "decide")
    .mockImplementation(async () => {
      plan.suggestions = [];
    });
  render(
    <ChatClientContext.Provider value={unavailableChatClient}>
      <StatusLineRegion>
        <TodayPlanning
          day="2026-12-29"
          recipients={[
            {
              to: { kind: "app", id: "codex" },
              name: "Codex",
              harness: "codex",
              busy: false,
            },
          ]}
        />
      </StatusLineRegion>
    </ChatClientContext.Provider>,
    { wrapper: TestReads },
  );
  expect(await screen.findByText("Codex suggests")).toBeTruthy();
  expect(screen.getByText("The order takes a week")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Skip Get paper" }));
  await waitFor(() => expect(screen.queryByText("Get paper")).toBeNull());
  expect(decide).toHaveBeenCalledWith("suggestion", false);
});
