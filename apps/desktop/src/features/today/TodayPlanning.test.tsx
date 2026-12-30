// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  ChatClientContext,
  unavailableChatClient,
} from "@/features/chats/client";
import { client } from "@/lib/api/client";
import { changesClient } from "@/lib/api/changes";
import { planningClient, type PlanningView } from "@/lib/api/today";
import { WorkspaceReads } from "@/lib/workspace-reads";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TodayPlanning } from "./TodayPlanning";
import { TodayPlanningConversation } from "./TodayPlanningConversation";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

test("shows the reason and helper, then skips a suggestion without adding it", async () => {
  let plan: PlanningView = {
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
        target: { type: "record", kind: "ticket", id: "paper-id" },
        title: "Get paper",
        reason: "The order takes a week",
        recipient: "codex",
        helper_name: "Codex",
      },
    ],
    has_pending_suggestions: true,
    step: null,
    resets_at: null,
  };
  vi.spyOn(planningClient, "view").mockImplementation(async () => plan);
  const metadata = vi.spyOn(client, "findTicketMetadata").mockResolvedValue({
    items: [
      {
        id: "paper-id",
        reference: "T-PAPER",
        title: "Get paper",
        status: "Todo",
        project_id: null,
        plan_id: null,
        trashed: false,
        availability: "Ready",
      },
    ],
    omitted: false,
  });
  const openTicket = vi.fn();
  const decide = vi
    .spyOn(planningClient, "decide")
    .mockImplementation(async () => {
      plan = { ...plan, suggestions: [], has_pending_suggestions: false };
    });
  render(
    <ChatClientContext.Provider value={unavailableChatClient}>
      <StatusLineRegion>
        <TodayPlanning
          day="2026-12-29"
          onOpenTicket={openTicket}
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
  fireEvent.contextMenu(screen.getByText("Get paper"));
  const menu = screen.getByRole("menu", { name: "Get paper actions" });
  const openItem = await within(menu).findByRole("menuitem", {
    name: "Open ticket",
  });
  expect(metadata).toHaveBeenCalledWith(expect.anything(), ["paper-id"]);
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open ticket",
    "Give to Codex",
    "Skip",
    "Copy reference",
    "Copy Markdown link",
  ]);
  fireEvent.click(openItem);
  expect(openTicket).toHaveBeenCalledWith("T-PAPER");
  fireEvent.contextMenu(screen.getByText("Get paper"));
  fireEvent.click(screen.getByRole("menuitem", { name: "Skip" }));
  await waitFor(() => expect(screen.queryByText("Get paper")).toBeNull());
  expect(decide).toHaveBeenCalledWith("suggestion", false);
});

const helper = {
  to: { kind: "app", id: "codex" },
  name: "Codex",
  harness: "codex",
  busy: false,
} as const;
const another = {
  to: { kind: "app", id: "claude-code" },
  name: "Claude Code",
  harness: "claude-code",
  busy: false,
} as const;
const settings = {
  helper: helper.to,
  fallback_app: "codex",
  hidden: true,
  weekday: false,
  weekday_minute: 480,
};
const reply = {
  id: "claim",
  chat_id: "chat",
  state: "finished",
  started_at: 0,
  question: null,
  suggested: false,
  helper: helper.to,
  message: "I only have two hours",
} as const;
const noChanges = {
  reply: null,
  options: [],
  next_step: null,
  changes: [],
  actions: [],
  can_undo: false,
};

test("refreshes idle planning only on a workspace change and follows progress while working", async () => {
  vi.useFakeTimers();
  let token = 1;
  vi.spyOn(changesClient, "token").mockImplementation(async () => token);
  const view = vi.spyOn(planningClient, "view").mockResolvedValue({
    settings: { ...settings, hidden: false },
    turn: null,
    suggestions: [],
    has_pending_suggestions: false,
    step: null,
    resets_at: null,
  });
  render(
    <WorkspaceReads>
      <ChatClientContext.Provider value={unavailableChatClient}>
        <StatusLineRegion>
          <TodayPlanning day="2026-12-29" recipients={[helper]} />
        </StatusLineRegion>
      </ChatClientContext.Provider>
    </WorkspaceReads>,
  );
  await act(() => vi.advanceTimersByTimeAsync(100));
  expect(
    screen.getByRole("textbox", { name: "Message to Codex" }),
  ).toBeTruthy();
  await act(() => vi.advanceTimersByTimeAsync(11_000));
  expect(view).toHaveBeenCalledOnce();

  const working: PlanningView = {
    settings: { ...settings, hidden: false },
    turn: {
      ...reply,
      message: null,
      state: "working",
      started_at: Math.floor(Date.now() / 1000),
    },
    suggestions: [],
    has_pending_suggestions: false,
    step: "Reading your list",
    resets_at: null,
  };
  view.mockResolvedValue(working);
  token++;
  await act(() => vi.advanceTimersByTimeAsync(2_100));
  expect(screen.getByText("Reading your list")).toBeTruthy();

  view.mockResolvedValue({ ...working, step: "Checking due dates" });
  await act(() => vi.advanceTimersByTimeAsync(2_100));
  expect(screen.getByText("Checking due dates")).toBeTruthy();
  await act(() => vi.advanceTimersByTimeAsync(26_000));
  expect(screen.getByText(/Still looking/)).toBeTruthy();

  view.mockResolvedValue({
    ...working,
    turn: reply,
    conversation: { ...noChanges, reply: "Start with the paper order." },
  });
  token++;
  await act(() => vi.advanceTimersByTimeAsync(2_100));
  expect(screen.getByText("Start with the paper order.")).toBeTruthy();
  const reads = view.mock.calls.length;
  await act(() => vi.advanceTimersByTimeAsync(11_000));
  expect(view).toHaveBeenCalledTimes(reads);
});

function ConversationHarness({
  data,
  open = () => {},
}: {
  data: PlanningView;
  open?: () => void;
}) {
  return (
    <StatusLineRegion inside>
      <TodayPlanningConversation
        data={data}
        helper={helper}
        replacement={another}
        place="today"
        picker={<button type="button">Choose helper</button>}
        speaker={<span>Codex</span>}
        onOpenChat={open}
        refresh={async () => {}}
      />
    </StatusLineRegion>
  );
}

test("rechecks hidden and visible proposals until the last decision", async () => {
  vi.useFakeTimers();
  vi.spyOn(changesClient, "token").mockResolvedValue(1);
  const unresolved = {
    settings: { ...settings, hidden: false },
    turn: null,
    suggestions: [],
    has_pending_suggestions: true,
    step: null,
    resets_at: null,
  };
  const visible = {
    ...unresolved,
    suggestions: [
      {
        id: "suggestion",
        chat_id: "chat",
        target: { type: "text", words: "Call the printer" } as const,
        title: "Call the printer",
        reason: "Check the delivery date",
        recipient: null,
        helper_name: "Codex",
      },
    ],
  };
  const view = vi.spyOn(planningClient, "view").mockResolvedValue(unresolved);
  const decide = vi
    .spyOn(planningClient, "decide")
    .mockImplementation(async () => {
      view.mockResolvedValue({ ...unresolved, has_pending_suggestions: false });
    });
  render(
    <WorkspaceReads>
      <ChatClientContext.Provider value={unavailableChatClient}>
        <StatusLineRegion>
          <TodayPlanning day="2026-12-29" recipients={[helper]} />
        </StatusLineRegion>
      </ChatClientContext.Provider>
    </WorkspaceReads>,
  );
  await act(() => vi.advanceTimersByTimeAsync(100));
  view.mockResolvedValue(visible);
  await act(() => vi.advanceTimersByTimeAsync(8_000));
  expect(view).toHaveBeenCalledOnce();
  await act(() => vi.advanceTimersByTimeAsync(4_000));
  expect(screen.getByText("Call the printer")).toBeTruthy();

  view.mockResolvedValue(unresolved);
  await act(() => vi.advanceTimersByTimeAsync(12_000));
  expect(screen.queryByText("Call the printer")).toBeNull();
  view.mockResolvedValue(visible);
  await act(() => vi.advanceTimersByTimeAsync(12_000));
  expect(screen.getByText("Call the printer")).toBeTruthy();

  await act(async () => {
    fireEvent.click(
      screen.getByRole("button", { name: "Skip Call the printer" }),
    );
  });
  expect(decide).toHaveBeenCalledWith("suggestion", false);
  await act(() => vi.advanceTimersByTimeAsync(100));
  expect(screen.queryByText("Call the printer")).toBeNull();
  const reads = view.mock.calls.length;
  await act(() => vi.advanceTimersByTimeAsync(12_000));
  expect(view).toHaveBeenCalledTimes(reads);
});

test("shows saved edits with one guarded Undo and opens the full Chat", async () => {
  const open = vi.fn();
  const undo = vi
    .spyOn(planningClient, "undo")
    .mockResolvedValue({ restored: 1, skipped: 1 });
  const data = {
    settings,
    turn: reply,
    suggestions: [],
    has_pending_suggestions: false,
    step: null,
    resets_at: null,
    conversation: {
      ...noChanges,
      reply: "My unverified account of what I did",
      changes: ["Moved the paper order to Monday", "Removed the draft"],
      can_undo: true,
    },
  };
  const field = render(<ConversationHarness data={data} open={open} />, {
    wrapper: TestReads,
  });
  expect(screen.getByText("I only have two hours")).toBeTruthy();
  expect(
    screen.getByText("Moved the paper order to Monday. Removed the draft."),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));
  expect(open).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(
    await screen.findByText("Restored 1 changes. Left 1 newer edits in place."),
  ).toBeTruthy();
  expect(undo).toHaveBeenCalledWith("chat", "claim");
  fireEvent.click(screen.getByRole("button", { name: "Close planning reply" }));
  expect(
    screen.queryByText("Moved the paper order to Monday. Removed the draft."),
  ).toBeNull();
  expect(field.getByRole("textbox", { name: "Message to Codex" })).toBe(
    document.activeElement,
  );
});

test("keeps the composer when the offer is hidden and sends a chosen answer as the next turn", async () => {
  const data = {
    settings,
    turn: { ...reply, question: "How much time?\nHalf a day" },
    suggestions: [],
    has_pending_suggestions: false,
    step: null,
    resets_at: null,
    conversation: { ...noChanges, options: ["Half a day"] },
  };
  vi.spyOn(planningClient, "view").mockResolvedValue(data);
  const message = vi
    .spyOn(planningClient, "message")
    .mockResolvedValue("next-claim");
  render(
    <ChatClientContext.Provider value={unavailableChatClient}>
      <StatusLineRegion inside>
        <TodayPlanning
          day="2026-12-29"
          recipients={[helper]}
          place="upcoming"
        />
      </StatusLineRegion>
    </ChatClientContext.Provider>,
    { wrapper: TestReads },
  );
  expect(await screen.findByText("How much time?")).toBeTruthy();
  expect(screen.getByPlaceholderText("Ask Codex to plan ahead…")).toBeTruthy();
  vi.useFakeTimers();
  fireEvent.click(screen.getByRole("button", { name: "Half a day" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4_998);
  });
  expect(message).not.toHaveBeenCalled();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2);
  });
  expect(message).toHaveBeenCalledWith(
    helper.to,
    { kind: "choice", claim: "claim", option: 0 },
    "upcoming",
  );
});

test("preserves queued messages in order and restores a failed draft for another app", async () => {
  vi.useFakeTimers();
  const message = vi
    .spyOn(planningClient, "message")
    .mockRejectedValue(new Error("Service unavailable"));
  const data: PlanningView = {
    settings,
    turn: { ...reply, state: "working" },
    suggestions: [],
    has_pending_suggestions: false,
    step: null,
    resets_at: null,
  };
  const view = render(<ConversationHarness data={data} />, {
    wrapper: TestReads,
  });
  const input = screen.getByRole<HTMLInputElement>("textbox", {
    name: "Message to Codex",
  });
  const send = () =>
    fireEvent.click(
      screen.getByRole("button", { name: "Send planning message" }),
    );
  act(() => input.focus());
  expect(screen.getByRole("button", { name: "What can wait?" })).toBeTruthy();
  fireEvent.change(input, { target: { value: "Please move the paper order" } });
  send();
  fireEvent.change(input, { target: { value: "Also keep the layout" } });
  send();
  expect(screen.getByText("Next: Please move the paper order")).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "Take back Also keep the layout" }),
  );
  expect(screen.queryByText("Next: Also keep the layout")).toBeNull();
  expect(message).not.toHaveBeenCalled();
  fireEvent.change(input, { target: { value: "" } });
  view.rerender(<ConversationHarness data={{ ...data, turn: reply }} />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(5_001);
  });
  expect(message).toHaveBeenCalledWith(
    helper.to,
    { kind: "text", message: "Please move the paper order" },
    "today",
  );
  expect(input.value).toBe("Please move the paper order");
  expect(screen.getByRole("button", { name: "Ask Claude Code" })).toBeTruthy();
});
