// @vitest-environment jsdom
import { vi } from "vitest";

const spies = vi.hoisted(() => ({
  onStatusLine: vi.fn<(activity: string) => void>(),
  onSubAgentRow: vi.fn<(id: string) => void>(),
  onStatusIcon: vi.fn<(size: number | undefined) => void>(),
  onChromeDraw: vi.fn<() => void>(),
}));

vi.mock("@/features/chats/ChatStatus", async (original) => {
  const real = await original<typeof import("@/features/chats/ChatStatus")>();
  const Inner = real.ChatStatus;
  return {
    ...real,
    ChatStatus: (props: Parameters<typeof Inner>[0]) => {
      spies.onStatusLine(props.activity);
      return <Inner {...props} />;
    },
  };
});

vi.mock("@/features/chats/SubAgentRow", async (original) => {
  const { memo } = await import("react");
  const real = await original<typeof import("@/features/chats/SubAgentRow")>();
  const Inner = real.SubAgentRow;
  return {
    ...real,
    SubAgentRow: memo((props: Parameters<typeof Inner>[0]) => {
      spies.onSubAgentRow(props.item.id);
      return <Inner {...props} />;
    }),
  };
});

vi.mock("@/features/tickets/StatusIcon", async (original) => {
  const real = await original<typeof import("@/features/tickets/StatusIcon")>();
  const Inner = real.StatusIcon;
  return {
    ...real,
    StatusIcon: (props: Parameters<typeof Inner>[0]) => {
      spies.onStatusIcon(props.size);
      return <Inner {...props} />;
    },
  };
});

import { Profiler } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { createComponentDrawCounter } from "@/test/component-draws";
import {
  ChatClientContext,
  subAgentSchema,
  type ChatState,
  type Step,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { useChatOverview, useChatRequests } from "@/features/chats/use-chats";
import { TestReads } from "@/lib/workspace-reads/testing";

function SidebarChrome() {
  spies.onChromeDraw();
  const overview = useChatOverview();
  useChatRequests();
  return <span data-testid="working-count">{overview.working}</span>;
}

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

function resetSpies() {
  spies.onStatusLine.mockClear();
  spies.onSubAgentRow.mockClear();
  spies.onStatusIcon.mockClear();
  spies.onChromeDraw.mockClear();
}

afterEach(() => {
  cleanup();
  resetSpies();
});

const at = "2026-04-06T12:00:00Z";

function doneStep(target: string): Step {
  return {
    kind: "run",
    target,
    command: target,
    state: "done",
    exit_code: 0,
    started_at: at,
  };
}

function runningStep(target: string): Step {
  return {
    kind: "run",
    target,
    command: target,
    state: "running",
    started_at: at,
  };
}

test("ten agent steps with a Chat open do not redraw unrelated list rows or linked record rows", async () => {
  const linkedTickets = Array.from({ length: 5 }, (_, index) => ({
    kind: "ticket" as const,
    id: `t-${index}`,
    reference: `T-AX${index + 1}`,
    title: `Linked ticket ${index + 1}`,
    status: "In progress",
  }));
  const subAgents = [
    subAgentSchema.parse({
      id: "sa-1",
      title: "Earlier researcher",
      status: "completed",
      started_at: at,
      steps_count: 4,
      files_changed: 1,
    }),
  ];
  const activeChat: ChatState = {
    ...chatState({ id: "c-active", title: "Active Chat", activity: "working" }),
    links: linkedTickets,
    sub_agents: subAgents,
  };
  const siblingChats = Array.from({ length: 8 }, (_, index) => ({
    chat: chatState({
      id: `c-other-${index}`,
      title: `Other Chat ${index}`,
      activity: "idle",
    }),
    items: [
      {
        id: `u-other-${index}`,
        at,
        kind: "user" as const,
        text: "Hello",
        delivery: "delivered" as const,
      },
      {
        id: `r-other-${index}`,
        at,
        kind: "response" as const,
        text: "Done",
        state: "complete" as const,
      },
    ],
  }));
  const initialItems: TranscriptItem[] = [
    {
      id: "u-0",
      at,
      kind: "user",
      text: "Check the workspace",
      delivery: "delivered",
      turn_id: "t0",
    },
    {
      id: "turn:t0",
      at,
      kind: "turn",
      turn_id: "t0",
      started_at: at,
      outcome: "completed",
    } as TranscriptItem,
    {
      id: "s-0",
      at,
      kind: "steps",
      turn_id: "t0",
      steps: [doneStep("src/old.ts")],
    },
    {
      id: "r-0",
      at,
      kind: "response",
      text: "First pass done.",
      state: "complete",
      turn_id: "t0",
    },
    {
      id: "u-1",
      at,
      kind: "user",
      text: "Run ten steps",
      delivery: "delivered",
      turn_id: "t1",
    },
    {
      id: "turn:t1",
      at,
      kind: "turn",
      turn_id: "t1",
      started_at: at,
      outcome: "active",
    } as TranscriptItem,
    {
      id: "sa-run-1",
      at,
      kind: "sub_agent",
      turn_id: "t1",
      sub_agent: "sa-1",
      run: 1,
      status: "completed",
      started_at: at,
      ended_at: at,
    },
  ];
  const client = createMockChatClient({
    chats: [{ chat: activeChat, items: initialItems }, ...siblingChats],
    records: linkedTickets,
  });

  const counter = createComponentDrawCounter();
  const { container } = render(
    <Profiler id="chats" onRender={counter.onRender}>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <TestReads>
              <SidebarChrome />
              <ChatsView active />
            </TestReads>
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </Profiler>,
  );
  counter.attach(container);

  fireEvent.click(await screen.findByRole("button", { name: /^Active Chat/ }));
  await screen.findByText("First pass done.", {}, { timeout: 3000 });
  const detailsButton = screen.queryByRole("button", { name: /^Details/ });
  if (detailsButton && detailsButton.getAttribute("aria-expanded") !== "true") {
    fireEvent.click(detailsButton);
  }
  await screen.findByRole(
    "complementary",
    { name: "Chat details" },
    { timeout: 3000 },
  );

  // Reset counters after initial open and settle.
  resetSpies();
  counter.reset();

  // Drive ten agent steps: each step starts, emits a ChatState update (with
  // cloned links/sub_agents like the Rust JSON bridge), and finishes.
  for (let step = 1; step <= 10; step += 1) {
    const id = `step-item-${step}`;
    const target = `npm test -- step-${step}`;
    act(() => {
      client.push("c-active", {
        id,
        at,
        kind: "steps",
        turn_id: "t1",
        steps: [runningStep(target)],
      });
      client.patch("c-active", {
        links: structuredClone(linkedTickets),
        sub_agents: structuredClone(subAgents),
        context: {
          used: 1000 + step * 50,
          window: 200_000,
          categories: [],
          at: 1_700_000_000 + step * 2,
        },
      });
    });
    act(() => {
      client.push("c-active", {
        id,
        at,
        kind: "steps",
        turn_id: "t1",
        steps: [doneStep(target)],
      });
      client.patch("c-active", {
        links: structuredClone(linkedTickets),
        sub_agents: structuredClone(subAgents),
        context: {
          used: 1025 + step * 50,
          window: 200_000,
          categories: [],
          at: 1_700_000_000 + step * 2 + 1,
        },
      });
    });
  }

  await screen.findByRole(
    "button",
    { name: /Ran npm test -- step-10/ },
    { timeout: 3000 },
  );

  const linkedRecordIcons = spies.onStatusIcon.mock.calls.filter(
    ([size]) => size === 14,
  ).length;
  const siblingStatusLines = spies.onStatusLine.mock.calls.filter(
    ([activity]) => activity !== "working",
  ).length;
  const completedSubAgentDraws = spies.onSubAgentRow.mock.calls.filter(
    ([id]) => id === "sa-run-1",
  ).length;

  // The linked ticket in the header and ticket rows in Details did not change
  // and must not redraw their icons across the ten Steps.
  expect(linkedRecordIcons).toBe(0);
  // Unrelated sibling Chat rows in the Chats list must not redraw.
  expect(siblingStatusLines).toBe(0);
  // Chrome reading overview counts/requests must not redraw when counts stay constant.
  expect(spies.onChromeDraw).toHaveBeenCalledTimes(0);
  // Completed sub-agent row from an earlier turn must not redraw.
  expect(completedSubAgentDraws).toBe(0);
  // Actual rendered component count stays within the 30,000 budget.
  expect(counter.total()).toBeGreaterThan(0);
  expect(counter.total()).toBeLessThanOrEqual(30_000);
});
