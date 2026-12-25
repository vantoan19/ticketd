// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("@/app/app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("@/app/app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("@/app/app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("@/app/app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("@/app/app-test-mocks")).codeMirrorMock,
);

const counters = vi.hoisted(() => ({
  ticketsRailDraws: 0,
  recordColumnDraws: 0,
  recordAfterTickets: null as boolean | null,
}));

vi.mock("./PlanTicketsRail", async (original) => {
  const real = await original<typeof import("./PlanTicketsRail")>();
  return {
    ...real,
    PlanTicketsRail: (props: Parameters<typeof real.PlanTicketsRail>[0]) => {
      counters.ticketsRailDraws += 1;
      return real.PlanTicketsRail(props);
    },
  };
});

vi.mock("./record/PlanRecordColumn", async (original) => {
  const real = await original<typeof import("./record/PlanRecordColumn")>();
  return {
    ...real,
    PlanRecordColumn: (props: Parameters<typeof real.PlanRecordColumn>[0]) => {
      counters.recordColumnDraws += 1;
      counters.recordAfterTickets ??=
        document.querySelector(".plan-overview-row-open") !== null;
      return real.PlanRecordColumn(props);
    },
  };
});

import { Profiler, useMemo, useRef } from "react";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, test } from "vitest";
import { App } from "@/app/App";
import {
  bridge,
  bulkTicket,
  setupAppTestLifecycle,
} from "@/app/app-test-harness";
import type { Ticket } from "@/lib/api/client";
import { bridgeDefault } from "@/test/bridge-defaults";
import {
  planFeedFixture,
  planRecordFixture,
  planUpdateFixture,
} from "@/test/plan-record-fixture";
import { planWorkFixture } from "@/test/plan-work-fixture";
import * as changeSignals from "@/lib/workspace-reads/change-signal";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { compactFixture } from "@/test/ticket-row-fixtures";
import { PlanOverview } from "./PlanOverview";
import { overviewWork as projectOverviewWork } from "./plan-overview-work";
import { usePlanView } from "./usePlanView";

setupAppTestLifecycle();

const plan = {
  id: "P-1",
  name: "Launch plan",
  purpose: "Ship cleanly",
  archived: false,
  spec_document_id: null as string | null,
};

const tickets: Ticket[] = [
  bulkTicket(1, {
    title: "Approve launch",
    status: "In review",
    plan_id: plan.id,
  }),
  bulkTicket(2, {
    title: "Verify checklist",
    status: "In progress",
    plan_id: plan.id,
  }),
] as Ticket[];

const counts = {
  total: 2,
  todo: 0,
  in_progress: 1,
  in_review: 1,
  done: 0,
  canceled: 0,
  duplicate: 0,
};

let planRecordState: ReturnType<typeof planRecordFixture>;
let planFeedState: ReturnType<typeof planFeedFixture>;

function installPlanBridge() {
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case "list_plans":
          return [plan];
        case "find_ticket_rows":
          return tickets.map((t) => compactFixture(t));
        case "find_tickets":
          return tickets;
        case "find_tickets_with_updates":
          return tickets.map((ticket) => ({ ticket, latest_update: null }));
        case "show_ticket":
          return tickets.find((t) => t.reference === args?.reference);
        case "show_plan":
          return {
            plan,
            members: args?.includeMembers === false ? [] : tickets,
            documents: [],
            counts,
            work: planWorkFixture(tickets),
            work_summary: {
              ready: 0,
              blocked: 0,
              wrap_up: false,
              updated_at: "2026-12-01T09:00:00Z",
              latest_activity_at: null,
            },
          };
        case "plan_record":
          return planRecordState;
        case "plan_record_feed":
          return planFeedState;
        case "plan_files":
          return [];
        case "plan_activity":
          return [];
        case "mark_plan_updates_read":
          planRecordState = {
            ...planRecordState,
            unread: false,
            seen_through:
              (args?.through as string | undefined) ??
              planRecordState.seen_through,
          };
          return null;
        case "list_documents":
          return [
            {
              id: "D-1",
              heading: "Release notes",
              updated_at: "2026-12-01T09:00:00Z",
              created_at: "2026-12-01T09:00:00Z",
              trashed: false,
              plans: [{ id: plan.id, name: plan.name }],
              tickets: [],
            },
          ];
        case "show_document":
          return {
            id: "D-1",
            title: "Release notes",
            heading: "Release notes",
            body: "Linked to Launch plan",
            created_at: "2026-12-01T09:00:00Z",
            updated_at: "2026-12-01T09:00:00Z",
            trashed: false,
            plans: [{ id: plan.id, name: plan.name }],
            tickets: [],
          };
        default:
          return bridgeDefault(command, args);
      }
    },
  );
}

beforeEach(() => {
  counters.ticketsRailDraws = 0;
  counters.recordColumnDraws = 0;
  counters.recordAfterTickets = null;
  planRecordState = planRecordFixture({
    latest_update: {
      activity_id: "u1",
      brief: { text: "Wave 1 ready.", truncated: false },
      reported_at: "2026-12-02T10:00:00Z",
      updated_at: "2026-12-02T10:00:00Z",
      editing_agent: "claude-code",
      supporting_document_id: null,
    },
    update_count: 1,
    seen_through: "2026-12-01T10:00:00Z",
    unread: true,
  });
  planFeedState = planFeedFixture([
    planUpdateFixture({
      id: "u1",
      brief: "Wave 1 ready.",
      reported_at: "2026-12-02T10:00:00Z",
      updated_at: "2026-12-02T10:00:00Z",
    }),
  ]);
  installPlanBridge();
});

test("opening a Plan from the sidebar, from a link, and with the keyboard opens in one draw and builds the hidden side after tickets", async () => {
  const signal = fakeChangeSignal();
  const poll = vi
    .spyOn(changeSignals, "pollWorkspaceChanges")
    .mockReturnValue(signal);
  try {
    render(<App />);
  } finally {
    poll.mockRestore();
  }
  const sidebarNav = await screen.findByRole("navigation", {
    name: "Plan scopes",
  });
  const sidebarPlan = within(sidebarNav).getByRole("button", {
    name: plan.name,
  });

  // 1. First visit from the sidebar: hidden record column is built after the visible tickets.
  fireEvent.click(sidebarPlan);
  await screen.findByRole("complementary", { name: "Plan tickets" });
  await screen.findByTestId("plan-record-column");
  expect(counters.recordAfterTickets).toBe(true);

  // Leave to All tickets so the Plan is warmed in WorkspaceReads and PlanOverview unmounts.
  fireEvent.click(screen.getByRole("button", { name: /^All tickets/ }));
  await waitFor(() =>
    expect(
      screen.queryByRole("complementary", { name: "Plan tickets" }),
    ).toBeNull(),
  );
  await screen.findByText("Approve launch");
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });

  // 1b. Opening from the sidebar: one visible draw (plus the deferred hidden column),
  // never a second redraw from rememberOpened or onUnreadChange.
  counters.ticketsRailDraws = 0;
  counters.recordColumnDraws = 0;
  counters.recordAfterTickets = null;
  fireEvent.click(
    within(screen.getByRole("navigation", { name: "Plan scopes" })).getByRole(
      "button",
      { name: plan.name },
    ),
  );
  await screen.findByRole("complementary", { name: "Plan tickets" });
  await screen.findByTestId("plan-record-column");
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  expect(counters.recordAfterTickets).toBe(true);
  expect(counters.ticketsRailDraws).toBeLessThanOrEqual(2);
  expect(counters.recordColumnDraws).toBe(1);

  // 2. Opening from a link (Plans index card) after leaving the Plan:
  fireEvent.click(screen.getByRole("button", { name: /^All tickets/ }));
  await waitFor(() =>
    expect(
      screen.queryByRole("complementary", { name: "Plan tickets" }),
    ).toBeNull(),
  );
  await screen.findByText("Approve launch");
  fireEvent.click(screen.getByRole("button", { name: /^Plans$/ }));
  const planLink = await screen.findByRole("button", {
    name: new RegExp(`^${plan.name}`),
  });
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  counters.ticketsRailDraws = 0;
  counters.recordColumnDraws = 0;
  counters.recordAfterTickets = null;
  fireEvent.click(planLink);
  await screen.findByRole("complementary", { name: "Plan tickets" });
  await screen.findByTestId("plan-record-column");
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  expect(counters.recordAfterTickets).toBe(true);
  expect(counters.ticketsRailDraws).toBeLessThanOrEqual(2);
  expect(counters.recordColumnDraws).toBe(1);

  // 3. Opening with the keyboard (Command Palette -> select Plan with Enter):
  const user = userEvent.setup();
  fireEvent.click(screen.getByRole("button", { name: /^All tickets/ }));
  await waitFor(() =>
    expect(
      screen.queryByRole("complementary", { name: "Plan tickets" }),
    ).toBeNull(),
  );
  await screen.findByText("Approve launch");
  await user.keyboard("{Control>}k{/Control}");
  const search = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  await user.type(search, plan.name);
  await screen.findAllByRole("option", {
    name: new RegExp(plan.name),
  });
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  counters.ticketsRailDraws = 0;
  counters.recordColumnDraws = 0;
  counters.recordAfterTickets = null;
  await user.keyboard("{Enter}");
  await screen.findByRole("complementary", { name: "Plan tickets" });
  await screen.findByTestId("plan-record-column");
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  expect(counters.recordAfterTickets).toBe(true);
  expect(counters.ticketsRailDraws).toBeLessThanOrEqual(2);
  expect(counters.recordColumnDraws).toBe(1);
});

test("the unread mark comes from the already-read record and updates when a Plan update arrives while open", async () => {
  // Start with everything already read.
  planRecordState = planRecordFixture({
    latest_update: {
      activity_id: "u1",
      brief: { text: "Wave 1 ready.", truncated: false },
      reported_at: "2026-12-01T10:00:00Z",
      updated_at: "2026-12-01T10:00:00Z",
      editing_agent: "claude-code",
      supporting_document_id: null,
    },
    update_count: 1,
    seen_through: "2026-12-01T10:00:00Z",
    unread: false,
  });

  const signal = fakeChangeSignal();
  let commits = 0;
  function OverviewHost() {
    const state = usePlanView(plan.id);
    const work = useMemo(
      () => (state.view ? projectOverviewWork(state.view) : null),
      [state.view],
    );
    const paneRef = useRef<HTMLElement | null>(null);
    return (
      <Profiler
        id="plan-overview"
        onRender={() => {
          commits += 1;
        }}
      >
        <PlanOverview
          plan={plan}
          plans={[plan]}
          state={state}
          work={work}
          projects={[]}
          selected={null}
          onOpen={vi.fn()}
          paneRef={paneRef}
          activityVisible
          onActivitySeen={vi.fn()}
        />
      </Profiler>
    );
  }

  render(
    <TestReads signal={signal}>
      <OverviewHost />
    </TestReads>,
  );

  const planRadio = await screen.findByRole("radio", { name: /^Plan/ });
  await screen.findByTestId("plan-record-column");
  expect(within(planRadio).queryByText(/new update/)).toBeNull();

  // A new Plan update arrives while the Plan is open on the Tickets side.
  // Hold show_plan pending during this signal so only plan_record answers and we
  // count the exact draw for the unread mark itself (1 draw, never a second
  // pass through PlanRecordColumn's onUnreadChange effect).
  const baseInvoke = bridge.invoke.getMockImplementation()!;
  let releaseShowPlan: ((value: unknown) => void) | null = null;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_plan") {
        return new Promise((resolve) => {
          releaseShowPlan = resolve;
        });
      }
      return baseInvoke(command, args);
    },
  );
  planRecordState = planRecordFixture({
    latest_update: {
      activity_id: "u2",
      brief: { text: "Wave 2 landed.", truncated: false },
      reported_at: "2026-12-02T12:00:00Z",
      updated_at: "2026-12-02T12:00:00Z",
      editing_agent: "claude-code",
      supporting_document_id: null,
    },
    update_count: 2,
    seen_through: "2026-12-01T10:00:00Z",
    unread: true,
  });
  counters.ticketsRailDraws = 0;
  commits = 0;
  await act(async () => signal.change());

  await waitFor(() =>
    expect(within(planRadio).getByText(/new update/)).toBeTruthy(),
  );
  // Updating the unread mark from the already-read record takes ONE PlanOverview commit,
  // not a second pass through onUnreadChange or usePlanFeed.
  expect(counters.ticketsRailDraws).toBe(1);
  expect(commits).toBe(1);

  bridge.invoke.mockImplementation(baseInvoke);
  if (releaseShowPlan) {
    (releaseShowPlan as (value: unknown) => void)(
      await baseInvoke("show_plan", { id: plan.id }),
    );
  }

  // Switching to the Plan side marks the update read and clears the dot.
  fireEvent.click(planRadio);
  await waitFor(() =>
    expect(within(planRadio).queryByText(/new update/)).toBeNull(),
  );
});
