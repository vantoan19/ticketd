// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import type { Ticket } from "@/lib/api/client";
import {
  act,
  fireEvent,
  render,
  waitFor,
  screen,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import userEvent from "@testing-library/user-event";
import { App } from "@/app/App";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planFlowFixture, planWorkFixture } from "@/test/plan-work-fixture";
import { syncStatus } from "@/features/sync/sync-fixtures";
import {
  bridge,
  bulkTicket,
  counted,
  graphAvailability,
  setupWorkspaceGraph,
  paletteTickets,
  setupAppTestLifecycle,
  tagVocabularyFixture,
  sidebarNewTicket,
  syncPush,
  viewportState,
  openFiles,
} from "./app-test-harness";

setupAppTestLifecycle();

test("Plans rows show counts, status words and the latest member change", async () => {
  const tickets = [
    bulkTicket(2, {
      title: "Ready second",
      availability: "Ready",
      updated_at: "2026-01-01T00:00:00Z",
    }),
    bulkTicket(9, {
      title: "Ready first",
      availability: "Ready",
      updated_at: "2026-02-01T00:00:00Z",
    }),
    bulkTicket(3, {
      title: "Waiting",
      availability: "Blocked",
      prerequisites: [
        {
          reference: "T-KQ9",
          title: "Ready first",
          status: "Todo",
          trashed: false,
          unresolved: true,
        },
      ],
    }),
  ];
  tickets.push(
    ...[
      "In progress",
      "In progress",
      "In review",
      "Done",
      "Done",
      "Done",
      "Done",
      "Canceled",
      "Duplicate",
      "Duplicate",
    ].map((status, index) =>
      bulkTicket(index + 20, {
        title: `Counted member ${index}`,
        status,
        availability: null,
      }),
    ),
  );
  tickets.forEach((ticket) => {
    Object.assign(ticket, { project_id: "project" });
  });
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans")
        return [
          {
            id: "P-1",
            name: "Launch cards",
            archived: false,
            purpose: "Ship together",
          },
        ];
      if (command === "list_projects")
        return [
          { id: "project", name: "Desktop app", path: "/app", paths: ["/app"] },
        ];
      if (command === "show_plan")
        return {
          plan: {
            id: "P-1",
            name: "Launch cards",
            archived: false,
            spec_document_id: "spec",
          },
          counts: {
            todo: 3,
            in_progress: 2,
            in_review: 1,
            done: 4,
            canceled: 1,
            duplicate: 2,
          },
          members: args.includeMembers === false ? [] : tickets,
          work_summary: {
            ready: 2,
            blocked: 1,
            wrap_up: false,
            updated_at: "2026-02-01T00:00:00Z",
            latest_activity_at: null,
          },
          work: planWorkFixture(tickets),
          documents: [
            { id: "spec", heading: "Launch specification", trashed: false },
          ],
        };
      if (
        command === "find_tickets" &&
        (args.filter as { plan?: string }).plan === "P-1"
      )
        return tickets;
      if (command === "show_ticket")
        return tickets.find((ticket) => ticket.reference === args.reference);
      if (command === "show_document")
        return {
          id: "spec",
          title: "Launch specification",
          body: "Body",
          created_at: "2026-01-01T00:00:00Z",
          updated_at: "2026-01-01T00:00:00Z",
          trashed: false,
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Plans" }));
  const rows = await screen.findByRole("list", { name: "Active Plans" });
  expect(await within(rows).findByText("4 of 10 done")).toBeTruthy();
  expect(
    within(rows).getByText("1 in review · 2 in progress · 2 ready · 1 blocked"),
  ).toBeTruthy();
  expect(within(rows).queryByText("Desktop app")).toBeNull();
  expect(within(rows).getByText("Ship together")).toBeTruthy();
  expect(within(rows).queryByText("Launch specification")).toBeNull();
  expect(rows.querySelector("time")?.getAttribute("datetime")).toBe(
    "2026-02-01T00:00:00Z",
  );
  fireEvent.click(
    within(rows).getByRole("button", { name: "Open Plan Launch cards" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Launch cards" }),
  ).toBeTruthy();
});

test("the sidebar names a Plan's review count and completion alongside its scope", async () => {
  const review = { id: "P-review", name: "Review now", archived: false };
  const working = { id: "P-working", name: "Working now", archived: false };
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [review, working];
      if (command === "active_plan_counts")
        return {
          [review.id]: counted({ done: 2, in_review: 1 }),
          [working.id]: counted({ done: 2, in_progress: 1 }),
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const scopes = await screen.findByRole("navigation", { name: "Plan scopes" });
  expect(
    await within(scopes).findByRole("button", {
      name: review.name,
      description: "1 in review · 2/3 completed",
    }),
  ).toBeTruthy();
  expect(
    within(scopes).getByRole("button", {
      name: working.name,
      description: "2/3 completed",
    }),
  ).toBeTruthy();
});

test("folded Plans keep the last good progress until a Workspace change succeeds", async () => {
  vi.useFakeTimers();
  const plans = Array.from({ length: 7 }, (_, index) => ({
    id: `p${index}`,
    name: `Plan ${index}`,
    archived: false,
  }));
  let progress = counted({ done: 2, in_review: 1 });
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "list_plans") return plans;
    if (command === "active_plan_counts") return { p6: progress };
    return bridgeDefault(command, args);
  });
  render(<App />);
  await act(async () => vi.advanceTimersByTimeAsync(10));
  const scopes = within(
    screen.getByRole("navigation", { name: "Plan scopes" }),
  );
  fireEvent.click(
    scopes.getByRole("button", { name: /1 with work to review/ }),
  );
  const last = (description: string) =>
    scopes.getByRole("button", { name: "Plan 6", description });
  expect(last("1 in review · 2/3 completed")).toBeTruthy();

  progress = counted({ done: -1 });
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(last("1 in review · 2/3 completed")).toBeTruthy();
  progress = counted({ done: 3 });
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(last("3/3 completed")).toBeTruthy();
});

test.each(["Plan", "Project"])(
  "opens an archived %s from its directory and can go Back and Forward",
  async (kind) => {
    vi.useFakeTimers();
    const name = "Past launch";
    const archived = { id: "p1", name, archived: true };
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "list_plans" && kind === "Plan") return [archived];
      if (command === "list_projects" && kind === "Project")
        return [{ ...archived, path: "", paths: [] }];
      if (command === "show_plan" && kind === "Plan")
        return { plan: archived, members: [], counts: counted({}) };
      return bridgeDefault(command, args);
    });
    render(<App />);
    const settle = () => act(async () => vi.advanceTimersByTimeAsync(30));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: kind + "s" }));
    await settle();
    fireEvent.click(screen.getByRole("radio", { name: "Archived" }));
    await settle();
    const open =
      kind === "Plan" ? "Open Plan " + name : "Open tickets of " + name;
    fireEvent.click(screen.getByRole("button", { name: open }));
    await settle();
    const main = within(screen.getByRole("main"));
    expect(main.getByRole("heading", { name })).toBeTruthy();
    expect(
      within(
        screen.getByRole("navigation", { name: kind + " scopes" }),
      ).queryByRole("button", { name }),
    ).toBeNull();

    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    await settle();
    expect(screen.getByRole("button", { name: open })).toBeTruthy();
    fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
    await settle();
    expect(main.getByRole("heading", { name })).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "All tickets", current: "page" }),
    ).toBeNull();
  },
);

test.each(["Plan", "Project"])(
  "when the current %s is archived, Back skips the stale scope",
  async (kind) => {
    vi.useFakeTimers();
    let archived = false;
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "list_plans" && kind === "Plan")
        return [{ id: "p1", name: "Launch", archived }];
      if (command === "list_projects" && kind === "Project")
        return [{ id: "p1", name: "Launch", archived, path: "", paths: [] }];
      return bridgeDefault(command, args);
    });
    render(<App />);
    const settle = () => act(async () => vi.advanceTimersByTimeAsync(30));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Inbox" }));
    await settle();
    const scopes = within(
      screen.getByRole("navigation", { name: kind + " scopes" }),
    );
    fireEvent.click(scopes.getByRole("button", { name: "Launch" }));
    await settle();
    expect(
      scopes.getByRole("button", { name: "Launch", current: "page" }),
    ).toBeTruthy();
    archived = true;
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(scopes.queryByRole("button", { name: "Launch" })).toBeNull();
    expect(
      screen.getByRole("button", { name: "All tickets", current: "page" }),
    ).toBeTruthy();

    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    await settle();
    expect(
      screen.getByRole("button", { name: "Inbox", current: "page" }),
    ).toBeTruthy();
    fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
    await settle();
    expect(
      screen.getByRole("button", { name: "All tickets", current: "page" }),
    ).toBeTruthy();
  },
);

test("New Plan is reachable from the palette and its registered page key", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Search or jump to…" }),
  );
  fireEvent.click(await screen.findByRole("option", { name: /^New Plan/ }));
  const dialog = await screen.findByRole("dialog", { name: "New Plan" });
  fireEvent.keyDown(dialog, { key: "Escape" });
  await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "Search or jump to…" }));
  fireEvent.click(await screen.findByRole("option", { name: /^Plans/ }));
  fireEvent.keyDown(document.body, { key: "n" });
  expect(await screen.findByRole("dialog", { name: "New Plan" })).toBeTruthy();
});

test("a canceled-only Plan can be archived and has no invented time", async () => {
  const plan = { id: "P-empty", name: "Stopped work", archived: false };
  const members = [1, 2].map((number) =>
    bulkTicket(number, {
      plan_id: plan.id,
      status: "Canceled",
      availability: null,
      updated_at: null,
    }),
  );
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") return members;
      if (command === "show_plan")
        return {
          plan,
          counts: {
            todo: 0,
            in_progress: 0,
            in_review: 0,
            done: 0,
            canceled: 2,
            duplicate: 0,
          },
          members: args.includeMembers === false ? [] : members,
          work_summary: {
            ready: 0,
            blocked: 0,
            wrap_up: true,
            updated_at: null,
            latest_activity_at: null,
          },
          work: planWorkFixture(members, []),
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Plans" }));
  const cards = await screen.findByRole("list", { name: "Active Plans" });
  expect(await within(cards).findByText("0 of 0 done")).toBeTruthy();
  expect(
    within(cards).getByText("No open tickets · ready to archive"),
  ).toBeTruthy();
  expect(cards.querySelector("time")).toBeNull();
  fireEvent.click(
    within(cards).getByRole("button", { name: "Open Plan Stopped work" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Stopped work" }),
  ).toBeTruthy();
  const wrapUp = await screen.findByRole("region", {
    name: "Ready to wrap up",
  });
  expect(within(wrapUp).getByText("No open tickets remain.")).toBeTruthy();
  expect(
    within(wrapUp).getByRole("button", { name: "Archive Plan" }),
  ).toBeTruthy();
});

test("Plan keeps its view switch in the header and summarizes all members on Overview", async () => {
  const plan = {
    id: "P-page",
    name: "Board polish",
    archived: false,
    purpose: "Make the board feel stable and fast.",
  };
  const ticket = bulkTicket(1, { plan_id: plan.id, project_id: "desktop" });
  const members = [
    ticket,
    { ...ticket, reference: "T-KQ2", availability: "Ready" },
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "list_projects")
        return [
          { id: "desktop", name: "Desktop app", path: "/app", paths: ["/app"] },
        ];
      if (command === "find_tickets") return [ticket];
      if (command === "plan_dependency_graph")
        return {
          nodes: [],
          edges: [],
          truncated: false,
          max_nodes: 100,
          max_depth: 10,
          max_edges: 100,
          max_work: 1000,
          omitted_neighbors: false,
          omitted_edges: false,
        };
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 3, in_progress: 2, done: 1 }),
          members,
          work: planWorkFixture(members),
          documents: [],
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^Board polish/ }));
  const overview = await screen.findByRole("region", {
    name: "Board polish",
  });
  // Progress is Details' (a column in a test window).
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  const details = within(
    await screen.findByRole("complementary", { name: "Plan details" }),
  );
  expect(await details.findByText("1 of 6 done")).toBeTruthy();
  expect(details.getByText("2 in progress")).toBeTruthy();
  expect(details.getByText("2 ready")).toBeTruthy();
  expect(details.queryByText("0 blocked")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  const switcher = screen.getByRole("radiogroup", { name: "Plan view" });
  const header = switcher.closest("header");
  // The Overview has Add tickets beside its Plan | Tickets switch, not in the header.
  expect(
    within(overview).getByRole("button", { name: "Add tickets" }),
  ).toBeTruthy();
  expect(
    within(header!).queryByRole("button", { name: "Add tickets" }),
  ).toBeNull();
  for (const name of ["Board", "Flow", "List"]) {
    fireEvent.click(within(switcher).getByRole("radio", { name }));
    expect(screen.getByRole("radiogroup", { name: "Plan view" })).toBe(
      switcher,
    );
    expect(switcher.closest("header")).toBe(header);
    expect(
      within(header!).getByRole("button", { name: "Add tickets" }),
    ).toBeTruthy();
  }
  const row = screen.getByRole("button", { name: /First/ });
  expect(row.closest("li")?.textContent).not.toContain("Desktop app");
  expect(row.closest("li")?.textContent).not.toContain("Board polish");
});

test("the sidebar announces the waiting-Chat count politely from any view", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient } = await import("@/features/chats/mock-client");
  const client = createMockChatClient();
  let publish: (needsYou: number) => void = () => {};
  vi.spyOn(client, "subscribeOverview").mockImplementation((listener) => {
    publish = (needs_you) =>
      listener({ needs_you, unread: 0, app_icon: 0, working: 0 });
    return () => {};
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  await openFiles();
  const announced = () =>
    screen
      .getAllByRole("status")
      .map((line) => line.textContent)
      .filter((text) => /Chats? waiting/.test(text ?? ""));
  expect(announced()).toEqual([]);
  act(() => publish(1));
  await waitFor(() => expect(announced()).toEqual(["1 Chat waiting"]));
  act(() => publish(3));
  await waitFor(() => expect(announced()).toEqual(["3 Chats waiting"]));
  act(() => publish(0));
  await waitFor(() => expect(announced()).toEqual([]));
});

test("ticket state lanes join ranked linked Chats without changing unrelated rows", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient } = await import("@/features/chats/mock-client");
  const client = createMockChatClient();
  let notify = () => {};
  vi.spyOn(client, "subscribeOverview").mockImplementation((listener) => {
    notify = () =>
      listener({ needs_you: 0, unread: 0, app_icon: 0, working: 0 });
    return () => {};
  });
  const summaries = [
    ["working", "T-KQ1", "codex"],
    ["approval", "T-KQ1", "claude-code"],
    ["working", "T-KQ2", "codex"],
  ] as const;
  const list = vi.spyOn(client, "listAttentionChats").mockResolvedValue({
    active: summaries.map(([rank, reference, harness_id], i) => ({
      id: String(i),
      title: "Linked Chat",
      harness_id,
      harness_name: harness_id,
      tickets: [{ reference, status: "Todo" }],
      retention: "active",
      activity: "working",
      needs_you: rank === "approval",
      created_at: "2026-11-15T00:00:00Z",
      updated_at: "2026-11-15T00:00:00Z",
      status: {
        rank,
        unseen: false,
        word: rank === "approval" ? "Approval needed" : "Working",
      },
      muted: false,
    })),
    archived: [],
  });
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "find_tickets")
      return [
        bulkTicket(1, {
          availability: "Blocked",
          prerequisites: [
            {
              reference: "T-KQ9",
              title: "Blocker",
              status: "Todo",
              trashed: false,
              unresolved: true,
            },
          ],
        }),
        bulkTicket(2),
        bulkTicket(3, { title: "Unrelated" }),
        bulkTicket(4, {
          title: "Duplicate ticket",
          status: "Duplicate",
          duplicate_of: "T-KQ9",
        }),
      ];
    if (command === "inbox_attention")
      return {
        entries: [
          {
            id: 92,
            reference: "T-KQ3",
            title: "Unrelated",
            kind: "reminder",
            from_value: "",
            to_value: "2020-01-01T00:00:00Z",
            timestamp: "2020-01-01T00:00:00Z",
            read: false,
            editing_agent: null,
          },
        ],
        reviews: [],
        reminders: [{ reference: "T-KQ3", due_at: "2020-01-01T00:00:00Z" }],
      };
    if (command === "reminder") return "2020-01-01T00:00:00Z";
    return bridgeDefault(command, args as undefined);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  const first = await screen.findByRole("button", { name: /First/ });
  await vi.waitFor(() =>
    expect(within(first).getByLabelText("Approval needed")).toBeTruthy(),
  );
  const second = screen.getByRole("button", { name: /Second/ });
  expect(within(second).getByLabelText("Working")).toBeTruthy();
  expect(
    within(within(second).getByLabelText("Working")).getByRole("img", {
      name: "codex",
    }),
  ).toBeTruthy();
  const unrelated = screen.getByRole("button", { name: /Unrelated/ });
  expect(within(unrelated).queryByText(/Working|Approval needed/)).toBeNull();
  expect(within(unrelated).getByLabelText("Reminder due")).toBeTruthy();
  expect(
    within(
      screen.getByRole("button", { name: /Duplicate ticket/ }),
    ).getByLabelText("Duplicate of T-KQ9"),
  ).toBeTruthy();
  list.mockResolvedValue({ active: [], archived: [] });
  act(() => notify());
  await vi.waitFor(() =>
    expect(within(first).getByLabelText("Blocked by T-KQ9")).toBeTruthy(),
  );
  expect(within(second).queryByText("Working")).toBeNull();
});

test.each([
  ["claude", "0 0 256 257"],
  ["codex", "100 100 411 411"],
  ["release-bot", null],
])(
  "%s attribution uses known marks on rows, updates and Inbox entries",
  async (agent, viewBox) => {
    const at = "2026-11-15T00:00:00Z";
    const activity = {
      id: "agent-update",
      ticket_id: "1",
      brief: "Harness update",
      editing_agent: agent,
      reported_at: at,
      updated_at: at,
    };
    const ticket = bulkTicket(1, {
      status: "In review",
      progress_summary: {
        activity_id: activity.id,
        brief: { text: activity.brief, truncated: false },
        editing_agent: agent,
        reported_at: at,
        updated_at: at,
        supporting_document_id: null,
      },
    });
    bridge.invoke.mockImplementation((command: string, args: unknown) => {
      if (command === "find_tickets" || command === "show_ticket")
        return command === "find_tickets" ? [ticket] : ticket;
      if (command === "activity_feed") return [{ type: "authored", activity }];
      if (command === "inbox_attention")
        return {
          entries: [
            {
              id: 91,
              reference: ticket.reference,
              title: ticket.title,
              kind: "activity",
              from_value: "",
              to_value: activity.brief,
              timestamp: at,
              read: false,
              editing_agent: agent,
            },
          ],
          reviews: [],
          reminders: [],
        };
      return bridgeDefault(command, args as undefined);
    });
    const publisherMark = (element: Element) =>
      element.querySelector(".harness-mark svg")?.getAttribute("viewBox") ??
      null;
    const { ChatClientContext } = await import("@/features/chats/client");
    const { createMockChatClient } =
      await import("@/features/chats/mock-client");
    render(
      <ChatClientContext value={createMockChatClient()}>
        <App />
      </ChatClientContext>,
    );
    const row = await screen.findByRole("button", { name: /First/ });
    expect(within(row).getByLabelText("Ready for review")).toBeTruthy();
    await waitFor(() => expect(publisherMark(row)).toBe(viewBox));
    fireEvent.click(row);
    const update = await screen.findByRole("article", {
      name: `Update by ${agent}`,
    });
    expect(within(update).getByText(agent)).toBeTruthy();
    expect(publisherMark(update.closest('[data-slot="comment-row"]')!)).toBe(
      viewBox,
    );
    fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
    const entry = await screen.findByRole("button", {
      name: /T-KQ1.*First.*Harness update/,
    });
    expect(within(entry).getByText(agent)).toBeTruthy();
    expect(publisherMark(entry)).toBe(viewBox);
  },
);

test.each(["Ticket", "Document", "New ticket", "Capture"])(
  "%s slash Escape closes only Insert block and keeps editing focus",
  async (kind) => {
    const user = userEvent.setup();
    const stored = {
      id: "slash-document",
      title: "Slash document",
      body: "",
      created_at: "2026-11-01T00:00:00Z",
      updated_at: "2026-11-01T00:00:00Z",
      trashed: false,
    };
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "find_tickets") return [bulkTicket(1)];
      if (command === "show_ticket") return bulkTicket(1);
      if (command === "recent_documents")
        return [{ id: stored.id, heading: stored.title }];
      if (command === "open_document" || command === "show_document")
        return stored;
      if (command === "document_tags") return [];
      if (command === "document_version") return [stored.updated_at, false];
      return bridgeDefault(command, args);
    });
    render(<App />);
    if (kind === "New ticket") {
      await screen.findByRole("button", { name: "New ticket" });
      await user.click(sidebarNewTicket());
      await screen.findByRole("dialog", { name: "New ticket" });
      fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
        target: { value: "Kept new ticket" },
      });
    } else if (kind === "Capture") {
      await user.keyboard("{Control>}{Shift>}n{/Shift}{/Control}");
      await screen.findByRole("dialog", { name: "New Document" });
    } else if (kind === "Document") {
      await user.click(
        await screen.findByRole("button", { name: "Documents" }),
      );
      await user.click(
        await screen.findByRole("button", { name: stored.title }),
      );
      await user.click(await screen.findByRole("button", { name: "Edit" }));
    } else {
      await user.click(await screen.findByRole("button", { name: /First/ }));
      fireEvent.keyDown(document.body, { key: "e" });
    }
    const editor = await screen.findByRole("textbox", {
      name:
        kind === "Document"
          ? "Document rich text"
          : kind === "Capture"
            ? "Your thought rich text"
            : "Description rich text",
    });
    Object.defineProperty(editor, "isContentEditable", { value: true });
    editor.focus();
    fireEvent.keyDown(editor, { key: "/" });
    expect(
      await screen.findByRole("listbox", { name: "Insert block" }),
    ).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox", { name: "Insert block" })).toBeNull();
    if (kind === "Ticket" || kind === "Document")
      expect(screen.getByRole("group", { name: "Edit controls" })).toBeTruthy();
    else
      expect(
        screen.getByRole("dialog", {
          name: kind === "Capture" ? "New Document" : "New ticket",
        }),
      ).toBeTruthy();
    expect(document.activeElement).toBe(editor);
    expect(editor.isConnected).toBe(true);
  },
);

test("description editing keeps its state row and floats controls outside the prose", async () => {
  const user = userEvent.setup();
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets")
      return [bulkTicket(1, { id: "description-only", body: "A description" })];
    if (command === "show_ticket")
      return bulkTicket(1, { id: "description-only", body: "A description" });
    return bridgeDefault(command);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /First/ }));
  const prose = await screen.findByText("A description");
  const stateRow = document.querySelector(".ticket-state-row");
  const stateText = stateRow?.textContent;
  fireEvent.click(prose);
  const editor = await screen.findByRole("textbox", {
    name: "Description rich text",
  });
  expect(document.querySelector(".ticket-state-row")).toBe(stateRow);
  expect(stateRow?.textContent).toBe(stateText);
  expect(screen.queryByText(/^Edit$/)).toBeNull();
  const bar = screen.getByRole("group", { name: "Edit controls" });
  expect(
    bar.contains(screen.getByRole("button", { name: "Done editing" })),
  ).toBe(true);
  expect(bar.closest(".editor-body")).toBeNull();
  await vi.waitFor(() => expect(document.activeElement).toBe(editor));
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("group", { name: "Edit controls" })).toBeNull();
  expect(
    within(screen.getByRole("group", { name: "Read description" })).getByText(
      "A description",
    ),
  ).toBeTruthy();
  expect(document.querySelector(".ticket-state-row")).toBe(stateRow);
  const reading = screen.getByRole("group", { name: "Read description" });
  await vi.waitFor(() => expect(document.activeElement).toBe(reading));
  fireEvent.keyDown(reading, { key: "k", ctrlKey: true });
  expect(
    await screen.findByRole("dialog", { name: "Go anywhere" }),
  ).toBeTruthy();
});

test.each(["Escape", "Done"])(
  "%s leaves description editing without scrolling its reading surface",
  async (exit) => {
    bridge.invoke.mockImplementation((command: string) => {
      if (command === "find_tickets")
        return [bulkTicket(1, { body: "Keep the reading position" })];
      if (command === "show_ticket")
        return bulkTicket(1, { body: "Keep the reading position" });
      return bridgeDefault(command);
    });
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /First/ }));
    fireEvent.click(await screen.findByText("Keep the reading position"));
    const editor = await screen.findByRole("textbox", {
      name: "Description rich text",
    });
    editor.focus();
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    try {
      if (exit === "Escape") fireEvent.keyDown(editor, { key: "Escape" });
      else
        fireEvent.click(screen.getByRole("button", { name: "Done editing" }));
      const reading = screen.getByRole("group", { name: "Read description" });
      await vi.waitFor(() => expect(document.activeElement).toBe(reading));
      const restoration = focus.mock.contexts.findIndex(
        (node) => node === reading,
      );
      expect(focus.mock.calls[restoration]?.[0]).toEqual({
        preventScroll: true,
      });
    } finally {
      focus.mockRestore();
    }
  },
);

test("description exit respects a newer focus choice", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets")
      return [bulkTicket(1, { body: "Keep typing in the title" })];
    if (command === "show_ticket")
      return bulkTicket(1, { body: "Keep typing in the title" });
    return bridgeDefault(command);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /First/ }));
  fireEvent.click(await screen.findByText("Keep typing in the title"));
  const editor = await screen.findByRole("textbox", {
    name: "Description rich text",
  });
  await vi.waitFor(() => expect(document.activeElement).toBe(editor));
  const frames: FrameRequestCallback[] = [];
  const frame = vi
    .spyOn(window, "requestAnimationFrame")
    .mockImplementation((callback) => {
      frames.push(callback);
      return frames.length;
    });
  try {
    fireEvent.keyDown(editor, { key: "Escape" });
    const title = screen.getByRole("textbox", { name: "Title" });
    title.focus();
    act(() => frames.forEach((callback) => callback(0)));
    expect(document.activeElement).toBe(title);
  } finally {
    frame.mockRestore();
  }
});

test("highlighted description edits preserve canonical code and links, and copy the fence source", async () => {
  const code =
    "const shift = measureLayoutShift(board);\nexpect(shift).toBeLessThan(0.01);\n";
  const body =
    "Use `measureLayoutShift` and [design notes](https://example.com/design).\n\n- [ ] Keep the slot\n\n```typescript\n" +
    code +
    "```\n\n> Keep columns still.\n";
  let stored = bulkTicket(1, { body });
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "find_tickets") return [stored];
    if (command === "show_ticket") return stored;
    if (command === "change_ticket") {
      stored = { ...stored, ...(args as { patch: { body: string } }).patch };
      return stored;
    }
    return bridgeDefault(command, args as { id?: string; reference?: string });
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /First/ }));
  const copy = await screen.findByRole("button", { name: "Copy code" });
  copy.focus();
  await userEvent.keyboard("{Enter}");
  await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith(code));
  expect(
    screen.getByRole("link", { name: "design notes" }).getAttribute("href"),
  ).toBe("https://example.com/design");
  fireEvent.keyDown(document.body, { key: "e" });
  const checkbox = await screen.findByRole("checkbox", {
    name: "Checklist item",
  });
  expect(
    screen.getByRole("combobox", { name: "Code language" }),
  ).toHaveProperty("value", "TypeScript");
  expect(stored.body).toBe(body);
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "change_ticket"),
  ).toBe(false);
  fireEvent.click(checkbox);
  // The editor reports once idle, then autosave waits its own delay.
  await vi.waitFor(
    () => expect(stored.body).toBe(body.replace("[ ]", "[x]").trimEnd()),
    { timeout: 5000 },
  );
  const richCopy = screen.getByRole("button", { name: "Copy code" });
  richCopy.focus();
  await userEvent.keyboard("{Enter}");
  await vi.waitFor(() => expect(writeText).toHaveBeenLastCalledWith(code));
  expect(stored.body).toBe(body.replace("[ ]", "[x]").trimEnd());
  fireEvent.click(screen.getByRole("button", { name: "Done editing" }));
  expect(screen.getByRole("link", { name: "design notes" })).toBeTruthy();
  expect(
    within(screen.getByRole("group", { name: "Read description" })).getByText(
      "Keep columns still.",
    ),
  ).toBeTruthy();
});

test("floating save feedback retains a failed description draft and retries it", async () => {
  let stored = bulkTicket(1, {
    id: "description-retry",
    body: "- [ ] Keep this draft",
  });
  let failSave: (reason: Error) => void = () => {};
  let attempts = 0;
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "find_tickets") return [stored];
    if (command === "show_ticket") return stored;
    if (command === "change_ticket") {
      attempts += 1;
      if (attempts === 1)
        return new Promise((_resolve, reject) => {
          failSave = reject;
        });
      stored = { ...stored, ...(args as { patch: { body: string } }).patch };
      return stored;
    }
    return bridgeDefault(command, args as { id?: string; reference?: string });
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /First/ }));
  await screen.findByText("Keep this draft");
  fireEvent.keyDown(document.body, { key: "e" });
  const checkbox = await screen.findByRole("checkbox", {
    name: "Checklist item",
  });
  fireEvent.click(checkbox);
  const bar = screen.getByRole("group", { name: "Edit controls" });
  expect(await within(bar).findByText("Saving…")).toBeTruthy();
  await vi.waitFor(() => expect(attempts).toBe(1), { timeout: 4000 });
  await act(async () => failSave(new Error("Disk full")));
  expect(await within(bar).findByText("Not saved")).toBeTruthy();
  expect(
    screen.getByRole("checkbox", { name: "Checklist item" }),
  ).toHaveProperty("checked", true);
  expect(screen.getByText(/The result couldn't be confirmed/)).toBeTruthy();
  fireEvent.click(within(bar).getByRole("button", { name: "Retry" }));
  expect(await within(bar).findByText("Saved")).toBeTruthy();
  expect(stored.body).toBe("- [x] Keep this draft");
  await vi.waitFor(() => expect(within(bar).queryByText("Saved")).toBeNull(), {
    timeout: 4000,
  });
  expect(
    within(bar).getByRole("button", { name: "Done editing" }),
  ).toBeTruthy();
});

test("Document sync metadata survives floating Saved feedback and waits for Drive confirmation", async () => {
  let stored = {
    id: "document-sync",
    title: "Sync safety",
    body: "Keep this thought",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  let uploaded = false;
  let finishSave = () => {};
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "recent_documents")
      return [{ id: stored.id, heading: stored.title }];
    if (command === "open_document" || command === "show_document")
      return stored;
    if (command === "document_tags") return [];
    if (command === "document_version")
      return [stored.updated_at, stored.trashed];
    if (command === "sync_status")
      return syncStatus(
        uploaded
          ? {}
          : {
              state: "upload_pending",
              pending_uploads: [
                {
                  kind: "document",
                  id: stored.id,
                  reference: null,
                  title: stored.title,
                },
              ],
            },
      );
    if (command === "save_document") {
      stored = {
        ...stored,
        title: (args as { title: string }).title,
        updated_at: "2026-11-01T00:00:01Z",
      };
      return new Promise((resolve) => {
        finishSave = () => resolve(stored);
      });
    }
    return bridgeDefault(command, args as { id?: string; reference?: string });
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Documents" }));
  fireEvent.click(await screen.findByRole("button", { name: "Sync safety" }));
  const metadata = await screen.findByRole("status", {
    name: "Document sync status",
  });
  expect(metadata.textContent).toBe("Saved on this computer");
  const stateRow = metadata.closest(".document-meta") as HTMLElement;
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Sync safety revised" },
  });
  const bar = screen.getByRole("group", { name: "Edit controls" });
  await act(async () => vi.advanceTimersByTimeAsync(400));
  expect(within(bar).getByText("Saving…")).toBeTruthy();
  expect(within(stateRow).queryByText("Synced to Drive")).toBeNull();
  expect(bridge.invoke).toHaveBeenCalledWith(
    "save_document",
    expect.objectContaining({ title: "Sync safety revised" }),
  );
  await act(async () => finishSave());
  expect(within(bar).getByText("Saved")).toBeTruthy();
  expect(
    screen.getByRole("status", { name: "Document sync status" }).textContent,
  ).toBe("Saved on this computer");
  expect(within(stateRow).queryByText("Synced to Drive")).toBeNull();
  uploaded = true;
  act(() => syncPush.send(syncStatus()));
  expect(within(stateRow).getByText("Synced to Drive")).toBeTruthy();
  await act(async () => vi.advanceTimersByTimeAsync(3000));
  expect(within(bar).queryByText("Saved")).toBeNull();
  expect(
    screen
      .getByRole("status", { name: "Document sync status" })
      .closest(".document-meta"),
  ).toBe(stateRow);
  fireEvent.click(within(bar).getByRole("button", { name: "Done editing" }));
  expect(within(stateRow).getByText("Synced to Drive")).toBeTruthy();
  expect(screen.queryByRole("group", { name: "Edit controls" })).toBeNull();
});

test("an unavailable Workspace graph is left out of desktop navigation", async () => {
  const plan = { id: "P-example", name: "Example Plan", archived: false };
  const ticket = bulkTicket(1, { plan_id: plan.id });
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") return [ticket];
      if (command === "show_plan")
        return {
          plan,
          members: [ticket],
          documents: [],
          counts: counted({ todo: 1 }),
        };
      if (command === "plan_flow")
        return planFlowFixture([ticket], [[ticket.reference], [], []]);
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const planButton = await screen.findByRole("button", {
    name: /^Example Plan/,
  });
  expect(screen.queryByRole("button", { name: "Workspace graph" })).toBeNull();
  fireEvent.click(planButton);
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  const flow = await screen.findByRole("region", { name: "Plan Flow" });
  const card = await within(flow).findByRole("button", { name: "T-KQ1 First" });
  expect(
    within(flow).queryByRole("button", { name: "Open the full graph" }),
  ).toBeNull();
  card.focus();
  fireEvent.keyDown(card, { key: "G", shiftKey: true });
  expect(screen.getByRole("region", { name: "Plan Flow" })).toBe(flow);
  fireEvent.click(screen.getByRole("button", { name: "Search or jump to…" }));
  const palette = await screen.findByRole("dialog");
  expect(
    within(palette).queryByRole("option", { name: /Open the full graph/ }),
  ).toBeNull();
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "workspace_graph",
    expect.anything(),
  );
});

test("Plan Flow uses all members, selects only incident edges, opens tickets and enters the scoped Workspace graph", async () => {
  graphAvailability.workspaceGraphEnabled = true;
  const plan = { id: "P-flow", name: "Flow example", archived: false };
  const prerequisite = (reference: string) => ({
    reference,
    title: reference,
    status: "Todo",
    trashed: false,
    unresolved: true,
  });
  const tickets = [
    bulkTicket(14, {
      title: "Draggable ghost",
      plan_id: plan.id,
      availability: "Ready",
    }),
    bulkTicket(15, {
      title: "Drop indicator",
      plan_id: plan.id,
      availability: "Ready",
    }),
    bulkTicket(1, {
      title: "Stable columns",
      plan_id: plan.id,
      status: "In progress",
      availability: null,
      prerequisites: [prerequisite("T-KQ14"), prerequisite("T-KQ15")],
    }),
    bulkTicket(2, {
      title: "Keyboard sheet",
      plan_id: plan.id,
      availability: "Blocked",
      prerequisites: [prerequisite("T-KQ1")],
    }),
  ];
  const rect = vi
    .spyOn(Element.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: Element) {
      const reference = this.getAttribute("data-step");
      const index = reference === "T-KQ1" ? 1 : reference === "T-KQ2" ? 2 : 0;
      const x = index * 344;
      return {
        x,
        y: 0,
        left: x,
        right: x + 296,
        top: 0,
        bottom: 86,
        width: 296,
        height: 86,
        toJSON: () => ({}),
      };
    });
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets")
        return Number(args.offset ?? 0) === 0 ? tickets : [];
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 3, in_progress: 1 }),
          members: tickets,
          documents: [],
        };
      if (command === "plan_flow")
        return planFlowFixture(
          tickets,
          [["T-KQ15", "T-KQ14"], ["T-KQ1"], ["T-KQ2"]],
          [
            { blocker: "T-KQ14", dependent: "T-KQ1" },
            { blocker: "T-KQ15", dependent: "T-KQ1" },
            { blocker: "T-KQ1", dependent: "T-KQ2" },
          ],
        );
      if (command === "show_ticket")
        return (
          tickets.find((ticket) => ticket.reference === args.reference) ??
          tickets[0]
        );
      if (command === "workspace_graph")
        return {
          nodes: [
            {
              id: "outside-plan",
              kind: "document",
              label: "Unrelated outside item",
              state: null,
              trashed: false,
              activity_detail: false,
            },
            ...tickets.map((ticket) => ({
              id: ticket.id,
              kind: "ticket",
              label: ticket.title,
              state: ticket.status,
              trashed: false,
              activity_detail: false,
              ticket_reference: ticket.reference,
            })),
          ],
          edges: [],
          omitted: false,
          omitted_groups: [],
          next_cursor: null,
          total: 4,
          node_tags: {},
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^Flow example/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  const flow = await screen.findByRole("region", { name: "Plan Flow" });
  const now = within(flow).getByRole("region", { name: "Now" });
  expect(
    (await within(now).findAllByRole("button")).map((button) =>
      button.getAttribute("data-step"),
    ),
  ).toEqual(["T-KQ15", "T-KQ14"]);
  expect(
    within(now).getByRole("button", { name: "T-KQ15 Drop indicator" }),
  ).toBeTruthy();
  expect(
    within(now).getByRole("button", { name: "T-KQ14 Draggable ghost" }),
  ).toBeTruthy();
  const next = within(flow).getByRole("region", { name: "Next" });
  const selected = within(next).getByRole("button", {
    name: "T-KQ1 Stable columns",
  });
  expect(selected.getAttribute("aria-description")).toContain("In progress");
  fireEvent.click(selected);
  expect(flow.querySelectorAll("g[data-lit]")).toHaveLength(3);
  const ready = within(now).getByRole("button", { name: /T-KQ15/ });
  fireEvent.click(ready);
  expect(flow.querySelectorAll("g[data-lit]")).toHaveLength(1);
  fireEvent.keyDown(ready, { key: "j" });
  expect(document.activeElement?.getAttribute("data-step")).toBe("T-KQ14");
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  expect(
    await screen.findByRole("button", { name: "Open T-KQ14 as main view" }),
  ).toBeTruthy();
  // The Plan stays on Flow with the card selected while T-KQ14 opens in its Tabs panel.
  expect(
    screen.getByRole("radio", { name: "Flow", checked: true }),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: /^T-KQ14 / })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  // Closing the ticket tab returns to the selected card in the full Flow.
  const close = screen.getByRole("button", { name: "Close T-KQ14" });
  close.focus();
  fireEvent.click(close);
  await vi.waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Open T-KQ14 as main view" }),
    ).toBeNull(),
  );
  const returned = screen.getByRole("button", { name: /^T-KQ14 / });
  expect(returned.getAttribute("aria-pressed")).toBe("true");
  expect(document.activeElement).toBe(returned);
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  expect(
    screen.getByRole("radio", { name: "Flow", checked: true }),
  ).toBeTruthy();
  const cardBeforeNavigation = await screen.findByRole("button", {
    name: "T-KQ15 Drop indicator",
  });
  cardBeforeNavigation.focus();
  fireEvent.keyDown(cardBeforeNavigation, { key: "g" });
  fireEvent.keyDown(cardBeforeNavigation, { key: "i" });
  await vi.waitFor(() =>
    expect(
      screen
        .getByRole("button", { name: /^Inbox/ })
        .getAttribute("aria-current"),
    ).toBe("page"),
  );
  fireEvent.click(screen.getByRole("button", { name: /^Flow example/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  const graphCard = await screen.findByRole("button", {
    name: "T-KQ15 Drop indicator",
  });
  graphCard.focus();
  fireEvent.keyDown(graphCard, { key: "G", shiftKey: true });
  expect(await screen.findByText("Filtered to this Plan")).toBeTruthy();
  const workspace = screen.getByRole("region", { name: "Workspace graph" });
  expect(
    await within(workspace).findByText("4 tickets, 0 Documents"),
  ).toBeTruthy();
  expect(
    within(workspace)
      .getByRole("radio", { name: "Graph" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(within(workspace).queryByText("Unrelated outside item")).toBeNull();
  expect(bridge.invoke).toHaveBeenCalledWith(
    "workspace_graph",
    expect.objectContaining({
      request: expect.objectContaining({
        hydrate_only: true,
        visible_ids: expect.arrayContaining([
          plan.id,
          ...tickets.map((ticket) => ticket.id),
        ]),
      }),
    }),
  );
  rect.mockRestore();
});

test("A Flow card opens beside the Flow, and the close button returns to the full Flow", async () => {
  const plan = { id: "P-beside", name: "Beside flow", archived: false };
  const tickets = [
    bulkTicket(1, { title: "First", plan_id: plan.id, availability: "Ready" }),
    bulkTicket(2, { title: "Second", plan_id: plan.id, availability: "Ready" }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets")
        return Number(args.offset ?? 0) === 0 ? tickets : [];
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 2 }),
          members: tickets,
          documents: [],
        };
      if (command === "plan_flow")
        return planFlowFixture(tickets, [["T-KQ1", "T-KQ2"], [], []]);
      if (command === "show_ticket")
        return (
          tickets.find((ticket) => ticket.reference === args.reference) ??
          tickets[0]
        );
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^Beside flow/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  const card = await screen.findByRole("button", { name: "T-KQ2 Second" });
  // Enter opens the ticket in the Plan's Tabs panel beside Flow, and ⌘-click promotes it.
  fireEvent.keyDown(card, { key: "Enter" });
  expect(
    await screen.findByRole("button", { name: "Open T-KQ2 as main view" }),
  ).toBeTruthy();
  expect(card.getAttribute("aria-pressed")).toBe("true");
  expect(screen.queryByRole("button", { name: "Next ticket" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Close T-KQ2" }));
  await vi.waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Open T-KQ2 as main view" }),
    ).toBeNull(),
  );
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  expect(
    screen.getByRole("radio", { name: "Flow", checked: true }),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: "T-KQ2 Second" })
      .getAttribute("aria-pressed"),
  ).toBe("true");

  // ⌘-click on a Flow card promotes the ticket to the main object.
  fireEvent.click(screen.getByRole("button", { name: "T-KQ2 Second" }), {
    metaKey: true,
  });
  expect(await screen.findByRole("heading", { name: "T-KQ2" })).toBeTruthy();
});

test("Plan List and Board ticket clicks open preview tabs in the Plan Tabs panel while ⌘-click promotes", async () => {
  const plan = { id: "P-list-tabs", name: "List tabs plan", archived: false };
  const tickets = [
    bulkTicket(1, {
      title: "First item",
      plan_id: plan.id,
      availability: "Ready",
    }),
    bulkTicket(2, {
      title: "Second item",
      plan_id: plan.id,
      availability: "Ready",
    }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets")
        return Number(args.offset ?? 0) === 0 ? tickets : [];
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 2 }),
          members: tickets,
          documents: [],
        };
      if (command === "show_ticket")
        return (
          tickets.find((ticket) => ticket.reference === args.reference) ??
          tickets[0]
        );
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /^List tabs plan/ }),
  );

  // Switch to Plan List and click a ticket row: opens a preview tab in the Plan's Tabs panel.
  fireEvent.click(screen.getByRole("radio", { name: "List" }));
  const firstRow = await screen.findByRole("button", { name: /First item/ });
  fireEvent.click(firstRow);
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();
  // Plan stays the main object: its view switch stays, not the full ticket heading.
  expect(
    screen.getByRole("radio", { name: "List", checked: true }),
  ).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();

  // Clicking a second ticket row replaces the shared preview tab.
  const secondRow = screen.getByRole("button", { name: /Second item/ });
  fireEvent.click(secondRow);
  expect(
    await screen.findByRole("button", { name: "Open T-KQ2 as main view" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeNull();

  // ⌘-click on a Plan List row promotes the ticket to the main object.
  fireEvent.click(firstRow, { metaKey: true });
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
});

test("Flow refuses to invent lanes when a Plan exceeds its bounded member window", async () => {
  const plan = { id: "P-bounded-flow", name: "Bounded flow", archived: false };
  const tickets = Array.from({ length: 501 }, (_, index) =>
    bulkTicket(index + 1, {
      title: `Bounded member ${index + 1}`,
      plan_id: plan.id,
    }),
  );
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") {
        const filter = args.filter as { offset: number; limit: number };
        return tickets.slice(filter.offset, filter.offset + filter.limit);
      }
      if (command === "show_plan")
        return {
          plan,
          members: tickets.slice(0, Number(args.limit ?? 501)),
          documents: [],
          counts: counted({ todo: 501 }),
          work_summary: {
            ready: 501,
            blocked: 0,
            wrap_up: false,
            updated_at: null,
            latest_activity_at: null,
          },
        };
      if (command === "plan_flow")
        return { members: [], work: null, omitted: true };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Plans" }));
  const cards = await screen.findByRole("list", { name: "Active Plans" });
  expect(await within(cards).findByText("0 of 501 done")).toBeTruthy();
  expect(within(cards).getByText("501 ready")).toBeTruthy();
  expect(within(cards).queryByText("Ready to wrap up")).toBeNull();
  fireEvent.click(
    within(cards).getByRole("button", { name: "Open Plan Bounded flow" }),
  );
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  const flow = await screen.findByRole("region", { name: "Plan Flow" });
  await within(flow).findByText(/Couldn't load this Plan’s Flow/);
  expect(
    within(flow).getByText(/Use List to page its members\.$/),
  ).toBeTruthy();
  expect(within(flow).queryByRole("button", { name: /T-KQ501/ })).toBeNull();
  expect(screen.queryByText("No Ready tickets")).toBeNull();
});

test("Flow refuses incomplete blocker metadata instead of calling hidden blockers outside work", async () => {
  const user = userEvent.setup();
  const plan = {
    id: "P-blocker-window",
    name: "Blocker window",
    archived: false,
  };
  const member = bulkTicket(1, {
    plan_id: plan.id,
    prerequisites: Array.from({ length: 51 }, (_, index) => ({
      reference: `T-KQ${index + 2}`,
      title: `Prerequisite ${index}`,
      status: "Todo",
      trashed: false,
      unresolved: true,
    })),
  });
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "list_plans") return [plan];
    if (command === "find_tickets") return [member];
    if (command === "show_plan")
      return {
        plan,
        counts: counted({ todo: 1 }),
        members: args?.includeMembers === false ? [] : [member],
        documents: [],
      };
    if (command === "plan_flow")
      return { members: [], work: null, omitted: true };
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(
    await screen.findByRole("button", { name: /^Blocker window/ }),
  );
  await user.click(screen.getByRole("radio", { name: "Flow" }));
  const flow = await screen.findByRole("region", { name: "Plan Flow" });
  await within(flow).findByText(/This Plan exceeds the complete Flow window/);
  expect(within(flow).queryByText(/outside this Plan/)).toBeNull();
  expect(screen.queryByText("No Ready tickets")).toBeNull();
});

test("Flow loads members beyond the first page before deriving blocking depth", async () => {
  const plan = { id: "P-large-flow", name: "Large flow", archived: false };
  const tickets: Ticket[] = Array.from({ length: 52 }, (_, index) => ({
    ...bulkTicket(index + 1),
    title: `Flow member ${index + 1}`,
    plan_id: plan.id,
    availability: "Ready",
  }));
  tickets[0] = {
    ...tickets[0]!,
    availability: "Blocked",
    prerequisites: [
      {
        reference: "T-KQ52",
        title: "Flow member 52",
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
    ],
  };
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") {
        const filter = args.filter as { offset: number; limit: number };
        return tickets.slice(filter.offset, filter.offset + filter.limit);
      }
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 52 }),
          members: tickets,
          documents: [],
        };
      if (command === "plan_flow")
        return planFlowFixture(
          tickets,
          [tickets.slice(1).map((ticket) => ticket.reference), ["T-KQ1"], []],
          [{ blocker: "T-KQ52", dependent: "T-KQ1" }],
        );
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^Large flow/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  const flow = await screen.findByRole("region", { name: "Plan Flow" });
  expect(
    await within(within(flow).getByRole("region", { name: "Now" })).findByRole(
      "button",
      { name: "T-KQ52 Flow member 52" },
    ),
  ).toBeTruthy();
  expect(
    within(within(flow).getByRole("region", { name: "Next" })).getByRole(
      "button",
      { name: "T-KQ1 Flow member 1" },
    ),
  ).toBeTruthy();
  expect(within(flow).getByText("Needs T-KQ52")).toBeTruthy();
});

test("Workspace graph bounds many Plan reads and exposes omitted islands for explicit expansion", async ({
  onTestFinished,
}) => {
  // The read budget is for opening and expanding the graph on an unchanged Workspace.
  const workspaceToken = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => workspaceToken.mockRestore());
  const openWorkspaceGraph = setupWorkspaceGraph();
  const plans = Array.from({ length: 12 }, (_, index) => ({
    id: `budget-plan-${index}`,
    name: `Budget Plan ${index}`,
    archived: false,
  }));
  const reads: string[] = [];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans")
        return args?.limit === undefined
          ? plans
          : plans.slice(
              Number(args.offset),
              Number(args.offset) + Number(args.limit),
            );
      if (command === "show_plan") {
        if (Number(args.limit) > 0 && args.includeMembers === false)
          reads.push(String(args.id));
        const plan = plans.find((plan) => plan.id === args.id)!;
        return { plan, members: [], documents: [], counts: counted({}) };
      }
      if (command === "workspace_graph")
        return {
          nodes: [],
          edges: [],
          omitted: false,
          omitted_groups: [],
          next_cursor: null,
          total: 12,
          node_tags: {},
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await screen.findByRole("button", { name: "All tickets" });
  reads.length = 0;
  await openWorkspaceGraph();
  const graph = screen.getByRole("region", { name: "Workspace graph" });
  await within(graph).findByText(/Some Plan islands are not loaded/);
  expect(reads.length).toBeLessThanOrEqual(8);
  fireEvent.click(within(graph).getByRole("button", { name: "Load more" }));
  await within(graph).findByText("Budget Plan 11");
  expect(reads.length).toBeLessThanOrEqual(12);
});

test("Workspace graph opens Graph, groups Plan members and keeps identical items in List", async () => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  const plan = { id: "P-island", name: "Island example", archived: false };
  const tickets = [
    bulkTicket(1, { title: "Island member", plan_id: plan.id }),
    bulkTicket(2, { title: "Unplanned ticket" }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets")
        return (args.filter as { plan?: string }).plan ? [tickets[0]] : tickets;
      if (command === "show_ticket")
        return tickets.find((ticket) => ticket.reference === args.reference);
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 1 }),
          members: [tickets[0]],
          documents: [],
        };
      if (command === "workspace_graph")
        return {
          nodes: [
            {
              id: plan.id,
              kind: "plan",
              label: plan.name,
              state: "Active",
              trashed: false,
              activity_detail: false,
            },
            ...tickets.map((ticket) => ({
              id: ticket.id,
              kind: "ticket",
              label: `${ticket.reference} · ${ticket.title}`,
              state: ticket.status,
              trashed: false,
              activity_detail: false,
              ticket_reference: ticket.reference,
            })),
          ],
          edges: [],
          omitted: false,
          omitted_groups: [],
          next_cursor: null,
          total: 3,
          node_tags: {},
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await openWorkspaceGraph();
  const graph = screen.getByRole("region", { name: "Workspace graph" });
  expect(
    within(graph)
      .getByRole("radio", { name: "Graph" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    await within(graph).findByRole("button", {
      name: /T-KQ1 Island member/,
      hidden: true,
    }),
  ).toBeTruthy();
  expect(
    within(graph).getByRole("button", {
      name: /T-KQ2 Unplanned ticket/,
      hidden: true,
    }),
  ).toBeTruthy();
  expect(within(graph).getByText("1 ticket, 0 Documents")).toBeTruthy();
  expect(within(graph).getByText("Not in a Plan · 1")).toBeTruthy();
  fireEvent.click(within(graph).getByRole("radio", { name: "List" }));
  expect(
    within(graph).getByRole("button", {
      name: /T-KQ1 · Island member/,
      hidden: true,
    }),
  ).toBeTruthy();
  expect(
    within(graph).getByRole("button", {
      name: /T-KQ2 · Unplanned ticket/,
      hidden: true,
    }),
  ).toBeTruthy();
  expect(within(graph).getByText("3 items · 1 connection")).toBeTruthy();
  fireEvent.click(
    within(graph).getByRole("button", { name: "T-KQ2 · Unplanned ticket" }),
  );
  fireEvent.click(within(graph).getByRole("button", { name: "Center here" }));
  expect(
    within(graph)
      .getByRole("radio", { name: "Graph" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  const listChoice = within(graph).getByRole("radio", { name: "List" });
  fireEvent.click(listChoice);
  listChoice.focus();
  fireEvent.keyDown(listChoice, { key: "V", shiftKey: true });
  expect(
    within(graph)
      .getByRole("radio", { name: "Graph" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  const filterButton = within(graph).getByRole("button", { name: "Filter" });
  filterButton.focus();
  fireEvent.keyDown(filterButton, { key: "f" });
  expect(screen.getByLabelText("Search")).toBeTruthy();
});

test("Workspace graph pages a large Plan without losing membership when connections expand", async ({
  onTestFinished,
}) => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  const user = userEvent.setup();
  const plan = { id: "P-window", name: "Windowed Plan", archived: false };
  const members = Array.from({ length: 130 }, (_, index) =>
    bulkTicket(index + 1, {
      title: `Window member ${index + 1}`,
      plan_id: plan.id,
    }),
  );
  const all = [
    {
      id: plan.id,
      kind: "plan",
      label: plan.name,
      state: "Active",
      trashed: false,
      activity_detail: false,
    },
    ...members.map((ticket) => ({
      id: ticket.id,
      kind: "ticket",
      label: `${ticket.reference} · ${ticket.title}`,
      ticket_reference: ticket.reference,
      state: ticket.status,
      trashed: false,
      activity_detail: false,
    })),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 130 }),
          members: members.slice(
            Number(args.offset ?? 0),
            Number(args.offset ?? 0) + Number(args.limit ?? 130),
          ),
          documents: [],
        };
      if (command === "find_tickets") {
        const filter = args.filter as { offset: number; limit: number };
        return members.slice(filter.offset, filter.offset + filter.limit);
      }
      if (command === "show_ticket")
        return members.find((ticket) => ticket.reference === args.reference);
      if (command === "workspace_graph") {
        const request = args.request as {
          hydrate_only: boolean;
          visible_ids: string[];
        };
        return {
          nodes: request.hydrate_only
            ? all.filter((node) => request.visible_ids.includes(node.id))
            : [],
          edges: [],
          total: 131,
          next_cursor: null,
          omitted: true,
          omitted_groups: ["related"],
          node_tags: {},
        };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await openWorkspaceGraph();
  const graph = await screen.findByRole("region", { name: "Workspace graph" });
  await within(graph).findByText("119 tickets, 0 Documents");
  expect(
    within(graph).getByText(/Some Plan tickets or Documents are not loaded/),
  ).toBeTruthy();
  await user.click(within(graph).getByRole("button", { name: "Load more" }));
  await within(graph).findByText("130 tickets, 0 Documents");
  expect(within(graph).queryByText(/Not in a Plan/)).toBeNull();
  expect(
    within(graph).queryByText(/Some Plan tickets or Documents are not loaded/),
  ).toBeNull();
  await user.click(within(graph).getByRole("radio", { name: "List" }));
  expect(
    within(graph).getByRole("button", { name: "T-KQ130 · Window member 130" }),
  ).toBeTruthy();
  expect(
    within(graph).getByRole("button", { name: "T-KQ1 · Window member 1" }),
  ).toBeTruthy();
  await user.click(
    within(graph).getByRole("button", { name: "Show more connections" }),
  );
  await within(graph).findByText(/Showing 131 of 131 items/);
  expect(
    within(graph).getByRole("button", { name: "T-KQ130 · Window member 130" }),
  ).toBeTruthy();
  expect(
    within(graph).getByRole("button", { name: "T-KQ1 · Window member 1" }),
  ).toBeTruthy();
  expect(within(graph).getByText(/Showing 131 of 131 items/)).toBeTruthy();
});

test("Workspace graph retries an incomplete island and preserves members and mandatory links across hydration batches", async () => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  const plan = {
    id: "P-complete-island",
    name: "Complete island",
    archived: false,
    spec_document_id: "spec-island",
  };
  const members: Ticket[] = Array.from({ length: 101 }, (_, index) => ({
    ...bulkTicket(index + 1),
    title: `Island ticket ${index + 1}`,
    plan_id: plan.id,
  }));
  members[0] = {
    ...members[0]!,
    prerequisites: [
      {
        reference: "T-KQ101",
        title: "Island ticket 101",
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
    ],
  };
  let incomplete = true;
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") {
        const filter = args.filter as { offset: number; limit: number };
        return members.slice(filter.offset, filter.offset + filter.limit);
      }
      if (command === "show_ticket")
        return members.find((ticket) => ticket.reference === args.reference);
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 101 }),
          members,
          documents: [
            {
              id: "spec-island",
              heading: "Island specification",
              trashed: false,
            },
          ],
        };
      if (command === "workspace_graph") {
        const request = args.request as {
          hydrate_only: boolean;
          visible_ids: string[];
        };
        const all = [
          {
            id: plan.id,
            kind: "plan",
            label: plan.name,
            state: "Active",
            trashed: false,
            activity_detail: false,
          },
          {
            id: "spec-island",
            kind: "document",
            label: "Island specification",
            state: null,
            trashed: false,
            activity_detail: false,
          },
          ...members.map((ticket) => ({
            id: ticket.id,
            kind: "ticket",
            label: `${ticket.reference} · ${ticket.title}`,
            ticket_reference: ticket.reference,
            state: ticket.status,
            trashed: false,
            activity_detail: false,
          })),
        ];
        const nodes = request.hydrate_only
          ? all.filter(
              (node) =>
                request.visible_ids.includes(node.id) &&
                (!incomplete || node.id !== members[100]!.id),
            )
          : [];
        const shown = new Set(nodes.map((node) => node.id));
        return {
          nodes,
          // Like the core, a read brings every connection between its own items, so a
          // refresh of the graph keeps the Plan's.
          edges: [
            ...members.map((ticket) => ({
              source: plan.id,
              target: ticket.id,
              kind: "membership",
              explanation: null,
            })),
            {
              source: plan.id,
              target: "spec-island",
              kind: "spec",
              explanation: "Primary spec",
            },
            {
              source: members[100]!.id,
              target: members[0]!.id,
              kind: "blocks",
              explanation: null,
            },
          ].filter((edge) => shown.has(edge.source) && shown.has(edge.target)),
          omitted: false,
          omitted_groups: [],
          next_cursor: null,
          total: 103,
          node_tags: {},
        };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await openWorkspaceGraph();
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  incomplete = false;
  const graph = screen.getByRole("region", { name: "Workspace graph" });
  expect(
    await within(graph).findByText("101 tickets, 1 Document"),
  ).toBeTruthy();
  fireEvent.click(within(graph).getByRole("radio", { name: "List" }));
  expect(
    within(graph).getByRole("button", { name: "T-KQ101 · Island ticket 101" }),
  ).toBeTruthy();
  expect(within(graph).getByText("103 items · 103 connections")).toBeTruthy();
  fireEvent.click(
    within(graph).getByRole("button", { name: "T-KQ1 · Island ticket 1" }),
  );
  expect(
    within(graph).getByRole("region", { name: "Blocked by" }),
  ).toBeTruthy();
  expect(
    within(graph).queryByText(
      /Some connections across the 100-item graph limit/,
    ),
  ).toBeNull();
});

test.each([
  [true, "1"],
  [false, "2"],
  [true, "3"],
] as const)(
  "ticket agent card and Inbox follow approval answer (focused: %s, choice: %s)",
  async (focused, choice) => {
    const user = userEvent.setup();
    const { notificationClient } = await import("@/lib/api/notifications");
    const nativeNotifications = vi
      .spyOn(notificationClient, "notify")
      .mockImplementation(() => {});
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(focused);
    try {
      const { ChatClientContext } = await import("@/features/chats/client");
      const { createMockChatClient, chatState } =
        await import("@/features/chats/mock-client");
      const tickets = paletteTickets();
      const client = createMockChatClient({
        chats: [
          {
            updated_at: new Date().toISOString(),
            chat: chatState({
              id: "strip-chat",
              title: "Strip Chat",
              activity: "working",
              links: [
                {
                  kind: "ticket",
                  id: "2",
                  reference: "T-KQ2",
                  title: "Focused Ticket",
                  status: "Todo",
                },
              ],
            }),
          },
        ],
      });
      bridge.invoke.mockImplementation((command: string, args: unknown) =>
        command === "find_tickets"
          ? tickets
          : command === "show_ticket"
            ? tickets[1]
            : bridgeDefault(command, args as undefined),
      );
      render(
        <ChatClientContext value={client}>
          <App />
        </ChatClientContext>,
      );
      fireEvent.click(
        await screen.findByRole("button", { name: /Focused Ticket/ }),
      );
      const card = await screen.findByRole("region", {
        name: "Agents on this ticket",
      });
      expect(within(card).getByText(/is working on this/)).toBeTruthy();
      expect(
        await screen.findByRole("button", { name: "Chats, 1 working" }),
      ).toBeTruthy();
      act(() =>
        client.push("strip-chat", {
          kind: "steps",
          id: "step",
          at: "2026-11-16T00:00:00Z",
          steps: [
            {
              kind: "run",
              target: "npm test -- board",
              state: "running",
              started_at: "2026-11-16T00:00:00Z",
            },
          ],
        }),
      );
      expect(
        await within(card).findByText(/Running npm test -- board/),
      ).toBeTruthy();
      expect(within(card).getByRole("status").getAttribute("aria-live")).toBe(
        "polite",
      );
      act(() => client.patch("strip-chat", { activity: "idle" }));
      await vi.waitFor(() =>
        expect(
          screen.queryByRole("region", { name: "Agents on this ticket" }),
        ).toBeNull(),
      );
      act(() =>
        client.push("strip-chat", {
          kind: "request",
          id: "approval",
          at: "2026-11-16T00:00:00Z",
          request: "approval",
          title: "wants to run",
          command: "npm test -- board",
          options: [
            { id: "allow", label: "Allow once", approval_scope: "allow_once" },
            {
              id: "session",
              label: "Allow for this session",
              approval_scope: "allow_for_session",
            },
            { id: "deny", label: "Decline", approval_scope: "deny_once" },
          ],
          state: "pending",
          free_text: false,
        }),
      );
      const approval = await screen.findByRole("region", {
        name: "Request from an agent",
      });
      expect(
        await within(approval).findByText("npm test -- board"),
      ).toBeTruthy();
      expect(
        await screen.findByRole("button", { name: "Inbox, 1 needs you" }),
      ).toBeTruthy();
      // The host owns background gating and delivery; the strip must not send a second notification.
      expect(client.notify).toBe(true);
      expect(nativeNotifications).not.toHaveBeenCalled();
      // Inbox projects the same pending request before it is answered.
      fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
      expect(
        await screen.findByRole("button", {
          name: /^Strip Chat/,
        }),
      ).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: /All tickets/ }));
      fireEvent.click(
        await screen.findByRole("button", { name: /Focused Ticket/ }),
      );
      fireEvent.click(
        within(
          await screen.findByRole("region", { name: "Request from an agent" }),
        ).getByRole("button", { name: "Open Chat" }),
      );
      expect(
        await screen.findByRole("heading", { name: "Strip Chat" }),
      ).toBeTruthy();
      const answer = vi.spyOn(client, "answer");
      const box = screen.getByRole("textbox", { name: /Codex/ });
      if (choice === "1") {
        box.focus();
        await user.keyboard("1j23");
        expect(box).toHaveProperty("value", "1j23");
        expect(answer).not.toHaveBeenCalled();
        await user.clear(box);
        screen.getByRole("button", { name: /^Codex(, effort .*)?$/ }).focus();
        await user.keyboard("{Enter}");
        await screen.findByRole("dialog", { name: "Harness and model" });
        await user.keyboard("123");
        expect(answer).not.toHaveBeenCalled();
        await user.keyboard("{Escape}");
      }
      const allow = screen.getByRole("button", { name: "Allow once" });
      allow.focus();
      if (choice === "1") {
        await user.keyboard("{ArrowDown}");
        expect(document.activeElement).toBe(
          screen.getByRole("button", { name: "Decline" }),
        );
        await user.keyboard("{ArrowUp}");
        expect(document.activeElement).toBe(allow);
      }
      await user.keyboard(choice);
      await vi.waitFor(() =>
        expect(answer.mock.calls).toEqual([
          [
            "strip-chat",
            "approval",
            {
              option_id:
                choice === "1" ? "allow" : choice === "2" ? "session" : "deny",
            },
          ],
        ]),
      );
      expect(
        await screen.findByRole("button", { name: "Chats, 1 working" }),
      ).toBeTruthy();
      expect(document.activeElement).toBe(box);
      fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
      await vi.waitFor(() =>
        expect(
          screen.queryByRole("button", {
            name: /^Strip Chat/,
          }),
        ).toBeNull(),
      );
      fireEvent.click(screen.getByRole("button", { name: /All tickets/ }));
      fireEvent.click(
        await screen.findByRole("button", { name: /Focused Ticket/ }),
      );
      const resumed = await screen.findByRole("region", {
        name: "Agents on this ticket",
      });
      expect(within(resumed).getByText(/is working on this/)).toBeTruthy();
      expect(
        within(resumed).queryByRole("button", { name: "Review request" }),
      ).toBeNull();
    } finally {
      focus.mockRestore();
      nativeNotifications.mockRestore();
    }
  },
);

test.each([false, true])(
  "ticket agent late start keeps the focused reference and header state until the next opening (narrow: %s)",
  async (narrow) => {
    viewportState.narrowViewport = narrow;
    const { ChatClientContext } = await import("@/features/chats/client");
    const { createMockChatClient, chatState } =
      await import("@/features/chats/mock-client");
    const tickets = paletteTickets();
    const client = createMockChatClient({
      chats: [
        {
          updated_at: new Date().toISOString(),
          chat: chatState({ id: "late", title: "Late Chat" }),
        },
      ],
    });
    bridge.invoke.mockImplementation((command: string, args: unknown) =>
      command === "find_tickets"
        ? tickets
        : command === "show_ticket"
          ? tickets[1]
          : bridgeDefault(command, args as undefined),
    );
    render(
      <ChatClientContext value={client}>
        <App />
      </ChatClientContext>,
    );
    fireEvent.click(
      await screen.findByRole("button", { name: /Focused Ticket/ }),
    );
    await screen.findByRole("group", { name: "Ticket properties" });
    await vi.waitFor(() =>
      expect(
        screen.queryByRole("status", { name: "Loading ticket agent context" }),
      ).toBeNull(),
    );
    expect(
      screen.queryByRole("region", { name: "Agents on this ticket" }),
    ).toBeNull();
    const copy = screen.getByRole("button", { name: "Copy reference" });
    act(() => copy.focus());
    act(() =>
      client.patch("late", {
        activity: "working",
        links: [
          {
            kind: "ticket",
            id: "2",
            reference: "T-KQ2",
            title: "Focused Ticket",
            status: "Todo",
          },
        ],
      }),
    );
    const header = screen
      .getByRole("heading", { name: "T-KQ2" })
      .closest(".detail-header")!;
    await vi.waitFor(() =>
      expect(within(header as HTMLElement).getByText("Working")).toBeTruthy(),
    );
    expect(
      screen.queryByRole("region", { name: "Agents on this ticket" }),
    ).toBeNull();
    expect(document.activeElement).toBe(copy);
    act(() =>
      client.push("late", {
        kind: "request",
        id: "late-approval",
        at: "2026-11-16T00:00:00Z",
        request: "approval",
        title: "Run the check",
        command: "npm test -- board",
        options: [
          { id: "allow", label: "Allow once", approval_scope: "allow_once" },
          { id: "deny", label: "Decline" },
        ],
        state: "pending",
        free_text: false,
      }),
    );
    await within(header as HTMLElement).findByRole("button", {
      name: "Review request",
    });
    expect(
      within(header as HTMLElement).getByText("Approval needed"),
    ).toBeTruthy();
    expect(
      screen.queryByRole("region", { name: "Agents on this ticket" }),
    ).toBeNull();
    expect(document.activeElement).toBe(copy);
    await act(async () => {
      await client.answer("late", "late-approval", { option_id: "allow" });
      client.patch("late", { activity: "idle" });
    });
    expect(
      within(header as HTMLElement).queryByRole("status", { name: "Working" }),
    ).toBeNull();
    expect(
      within(header as HTMLElement).queryByRole("button", {
        name: "Review request",
      }),
    ).toBeNull();
    expect(screen.getByRole("button", { name: "Copy reference" })).toBe(copy);
    expect(document.activeElement).toBe(copy);
    act(() =>
      client.push("late", {
        kind: "request",
        id: "route-approval",
        at: "2026-11-16T00:00:00Z",
        request: "approval",
        title: "Run the check",
        command: "npm test -- board",
        options: [
          { id: "allow", label: "Allow once", approval_scope: "allow_once" },
          { id: "deny", label: "Decline" },
        ],
        state: "pending",
        free_text: false,
      }),
    );
    const review = await within(header as HTMLElement).findByRole("button", {
      name: "Review request",
    });
    fireEvent.click(review);
    expect(
      await screen.findByRole("heading", { name: "Late Chat" }),
    ).toBeTruthy();
    expect(await screen.findByText("npm test -- board")).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Allow once" }));
    fireEvent.click(screen.getByRole("button", { name: "Back to T-KQ2" }));
    await screen.findByRole("button", { name: "Copy reference" });
    expect(
      within(
        screen
          .getByRole("heading", { name: "T-KQ2" })
          .closest(".detail-header") as HTMLElement,
      ).queryByText("Approval needed"),
    ).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Close ticket/ }));
    fireEvent.click(screen.getByRole("button", { name: /Focused Ticket/ }));
    expect(
      await screen.findByRole("region", { name: "Agents on this ticket" }),
    ).toBeTruthy();
  },
);

test("reading a ticket’s latest update preserves the unseen state of its idle Chat", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const tickets = paletteTickets();
  tickets[1] = { ...tickets[1]!, status: "In progress" };
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "idle-strip",
          title: "Finished Chat",
          unseen: true,
          links: [
            {
              kind: "ticket",
              id: "2",
              reference: "T-KQ2",
              title: "Focused Ticket",
              status: "Todo",
            },
          ],
        }),
      },
    ],
  });
  const open = vi.spyOn(client, "openChat");
  const update = {
    activity_id: "agent-update",
    editing_agent: "codex",
    brief: { text: "Kept the placeholder stable", truncated: false },
    reported_at: "2026-11-16T00:00:00Z",
    updated_at: "2026-11-16T00:00:00Z",
    supporting_document_id: null,
  };
  bridge.invoke.mockImplementation((command: string, args: unknown) =>
    command === "find_tickets"
      ? tickets
      : command === "show_ticket"
        ? tickets[1]
        : command === "latest_update"
          ? update
          : bridgeDefault(command, args as undefined),
  );
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /Focused Ticket/ }),
  );
  const card = await screen.findByRole("region", { name: "Latest update" });
  expect(
    await within(card).findByText("Kept the placeholder stable"),
  ).toBeTruthy();
  expect(open).not.toHaveBeenCalled();
  expect((await client.listChats("active"))[0]?.status.unseen).toBe(true);
});

test.each([null, "codex"])(
  "a Todo ticket leads with its latest report (attribution: %s)",
  async (editing_agent) => {
    const tickets = paletteTickets();
    const report = "Kept the description steady";
    const activity = {
      id: "update",
      ticket_id: tickets[1]!.id,
      editing_agent,
      brief: report,
      reported_at: "2026-11-16T00:00:00Z",
      updated_at: "2026-11-16T00:00:00Z",
      supporting_document_id: null,
    };
    bridge.invoke.mockImplementation((command: string, args: unknown) => {
      if (command === "find_tickets") return tickets;
      if (command === "show_ticket") return tickets[1];
      if (command === "latest_update")
        return {
          ...activity,
          activity_id: activity.id,
          brief: { text: report, truncated: false },
        };
      if (command === "activity_feed") return [{ type: "authored", activity }];
      if (command === "get_activity") return activity;
      return bridgeDefault(command, args as undefined);
    });
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: /Focused Ticket/ }),
    );
    await screen.findByRole("group", { name: "Ticket properties" });
    await vi.waitFor(() =>
      expect(
        screen.queryByRole("status", { name: "Loading ticket agent context" }),
      ).toBeNull(),
    );
    const card = within(
      await screen.findByRole("region", { name: "Latest update" }),
    );
    expect(await card.findByText(report)).toBeTruthy();
    expect(card.getByText(editing_agent ?? "You")).toBeTruthy();
    expect(card.getByRole("button", { name: "Reply" })).toBeTruthy();
    expect(
      await screen.findByRole("button", { name: /Latest update.*shown above/ }),
    ).toBeTruthy();
    expect(screen.getAllByText(report)).toHaveLength(1);
    expect(
      screen.queryByRole("button", {
        name: /^(Move to Done|Ask for a change)$/,
      }),
    ).toBeNull();
  },
);

test("palette orders Go to before Create and joins fuzzy Tickets, Documents and active Plans", async () => {
  const ticket = bulkTicket(1, { reference: "T-FV1", title: "Board geometry" });
  const doc = { id: "doc-board", heading: "Board handoff" };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets") return [ticket];
    if (command === "list_plans")
      return [
        { id: "plan-board", name: "Board polish", archived: false },
        { id: "plan-old", name: "Board retired", archived: true },
      ];
    if (command === "recent_documents") return [doc];
    if (command === "active_plan_counts")
      return {
        "plan-board": {
          todo: 2,
          in_progress: 1,
          in_review: 0,
          done: 2,
          canceled: 5,
          duplicate: 1,
        },
      };
    if (command === "sidebar_counts")
      return { unread_inbox: 0, ready: 7, in_progress: 1 };
    if (command === "document_tags") return [];
    if (command === "open_document" || command === "show_document")
      return {
        id: doc.id,
        title: doc.heading,
        body: "A board handoff.",
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
        trashed: false,
      };
    return bridgeDefault(command, args);
  });
  render(<App />);
  await screen.findByRole("button", { name: /Board geometry/ });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  const labels = screen
    .getAllByRole("option")
    .map((row) => row.getAttribute("data-value"));
  expect(labels.indexOf("inbox")).toBeLessThan(labels.indexOf("create-ticket"));
  expect(labels.filter((label) => label?.startsWith("create-"))).toEqual([
    "create-ticket",
    "create-capture",
    "create-chat",
    "create-plan",
  ]);
  expect(screen.getByRole("option", { name: /Ready/ }).textContent).toContain(
    "7 tickets",
  );
  fireEvent.change(input, { target: { value: "brd" } });
  expect(await screen.findByRole("option", { name: /T-FV1/ })).toBeTruthy();
  const documentResult = await screen.findByRole("option", {
    name: /Board handoff/,
  });
  expect(documentResult.querySelectorAll("mark").length).toBeGreaterThan(1);
  const plan = await screen.findByRole("option", { name: /Board polish/ });
  await vi.waitFor(() => expect(plan.textContent).toContain("2 of 5 done"));
  expect(screen.queryByRole("option", { name: /Board retired/ })).toBeNull();
  fireEvent.change(input, { target: { value: "T-FV" } });
  expect(await screen.findByRole("option", { name: /T-FV1/ })).toBeTruthy();
  expect(screen.queryByRole("option", { name: /Board handoff/ })).toBeNull();
  expect(screen.queryByRole("option", { name: /New ticket/ })).toBeNull();
  fireEvent.change(input, { target: { value: "> brd" } });
  expect(
    screen.queryByRole("option", { name: /Board handoff|Board polish|T-FV1/ }),
  ).toBeNull();
  fireEvent.change(input, { target: { value: "brd hnd" } });
  fireEvent.click(await screen.findByRole("option", { name: /Board handoff/ }));
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("open_document", {
      id: "doc-board",
    }),
  );
  expect(screen.queryByRole("dialog", { name: "Go anywhere" })).toBeNull();
});

test("palette opens a named active Plan through the workspace navigation", async () => {
  bridge.invoke.mockImplementation((command: string, args?: object) =>
    command === "list_plans"
      ? [{ id: "plan-board", name: "Board polish", archived: false }]
      : bridgeDefault(command, args),
  );
  render(<App />);
  await screen.findByRole("button", { name: "Artifacts" });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(input, { target: { value: "brd plsh" } });
  fireEvent.click(await screen.findByRole("option", { name: /Board polish/ }));
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("find_tickets", {
      filter: expect.objectContaining({ plan: "plan-board" }),
    }),
  );
  expect(screen.queryByRole("dialog", { name: "Go anywhere" })).toBeNull();
  expect(
    screen
      .getByRole("radio", { name: "Overview" })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test.each(["All tickets", "Plan"])(
  "pointer Status filter in %s commits after close and returns focus",
  async (scope) => {
    const user = userEvent.setup();
    const tickets = [
      bulkTicket(1, { title: "Todo pointer row", status: "Todo" }),
      bulkTicket(2, { title: "Done pointer row", status: "Done" }),
    ];
    bridge.invoke.mockImplementation((command: string, args?: object) => {
      if (command === "list_plans")
        return [{ id: "pointer-plan", name: "Pointer Plan", archived: false }];
      if (command === "show_plan") {
        const view = bridgeDefault(command, args) as { plan: object };
        return {
          ...view,
          plan: { ...view.plan, id: "pointer-plan", name: "Pointer Plan" },
          members: tickets,
        };
      }
      if (command === "find_tickets") {
        const status = (args as { filter: { status: string | null } }).filter
          .status;
        return status
          ? tickets.filter((ticket) => ticket.status === status)
          : tickets;
      }
      return bridgeDefault(command, args);
    });
    render(<App />);
    await screen.findByRole("button", { name: /Done pointer row/ });
    if (scope === "Plan") {
      await user.click(screen.getByRole("button", { name: "Pointer Plan" }));
      await user.click(
        await screen.findByRole("button", { name: "Plan actions" }),
      );
      await user.click(
        await screen.findByRole("menuitem", { name: "Filter and display…" }),
      );
    }
    const trigger = await screen.findByRole("button", { name: "Filters" });
    await user.click(trigger);
    await user.click(await screen.findByRole("menuitem", { name: /^Status/ }));
    await user.click(
      await screen.findByRole("menuitemradio", { name: /^Todo/ }),
    );
    const bar = await screen.findByLabelText("Active filters");
    expect(bar.textContent).toContain("StatusTodo");
    await vi.waitFor(() => {
      expect(
        screen.queryByRole("button", { name: /Done pointer row/ }),
      ).toBeNull();
      expect(screen.queryAllByRole("menu")).toHaveLength(0);
      expect(document.activeElement).toBe(trigger);
    });
    expect(bridge.invoke).toHaveBeenCalledWith("find_tickets", {
      filter: expect.objectContaining({ status: "Todo" }),
    });
  },
);

test.each(["All tickets", "Plan"])(
  "pointer Tags filter in %s keeps multiple checks staged until dismissal",
  async (scope) => {
    const user = userEvent.setup();
    const tickets = [
      bulkTicket(1, { title: "Both pointer tags", tags: ["board", "ui"] }),
      bulkTicket(2, { title: "Other pointer row", tags: [] }),
    ];
    bridge.invoke.mockImplementation((command: string, args?: object) => {
      if (command === "list_plans")
        return [{ id: "pointer-plan", name: "Pointer Plan", archived: false }];
      if (command === "show_plan") {
        const view = bridgeDefault(command, args) as { plan: object };
        return {
          ...view,
          plan: { ...view.plan, id: "pointer-plan", name: "Pointer Plan" },
          members: tickets,
        };
      }
      if (command === "ticket_tag_vocabulary")
        return tagVocabularyFixture("board", "ui");
      if (command === "find_tickets") {
        const { tag_ids } = (args as { filter: { tag_ids?: string[] } }).filter;
        return tag_ids?.length ? tickets.slice(0, 1) : tickets;
      }
      return bridgeDefault(command, args);
    });
    render(<App />);
    await screen.findByRole("button", { name: /Other pointer row/ });
    if (scope === "Plan") {
      await user.click(screen.getByRole("button", { name: "Pointer Plan" }));
      await user.click(
        await screen.findByRole("button", { name: "Plan actions" }),
      );
      await user.click(
        await screen.findByRole("menuitem", { name: "Filter and display…" }),
      );
    }
    const retained = await screen.findByRole("button", {
      name: /Other pointer row/,
    });
    const trigger = await screen.findByRole("button", { name: "Filters" });
    await user.click(trigger);
    await user.click(await screen.findByRole("menuitem", { name: /^Tags/ }));
    await user.click(
      await screen.findByRole("menuitemcheckbox", { name: "board" }),
    );
    await user.click(screen.getByRole("menuitemcheckbox", { name: "ui" }));
    expect(
      screen
        .getByRole("menuitemcheckbox", { name: "board" })
        .getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      screen
        .getByRole("menuitemcheckbox", { name: "ui" })
        .getAttribute("aria-checked"),
    ).toBe("true");
    expect(screen.queryByLabelText("Active filters")).toBeNull();
    expect(retained.isConnected).toBe(true);
    const latestRead = bridge.invoke.mock.calls
      .filter(([name]) => name === "find_tickets")
      .at(-1)?.[1];
    expect(latestRead).toMatchObject({ filter: { tags: [] } });
    expect(latestRead).not.toHaveProperty("filter.tag_ids");
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(
      screen.getByRole("menuitem", { name: /^Tags/ }),
    );
    expect(screen.queryByLabelText("Active filters")).toBeNull();
    await user.keyboard("{Escape}");
    const bar = await screen.findByLabelText("Active filters");
    expect(bar.textContent).toContain("Tagsboard and ui");
    await vi.waitFor(() => {
      expect(
        screen.queryByRole("button", { name: /Other pointer row/ }),
      ).toBeNull();
      expect(document.activeElement).toBe(trigger);
    });
    expect(bridge.invoke).toHaveBeenCalledWith("find_tickets", {
      filter: expect.objectContaining({ tags: [], tag_ids: ["board", "ui"] }),
    });
    await user.click(trigger);
    await user.click(screen.getByRole("menuitem", { name: /^Tags/ }));
    expect(
      screen
        .getByRole("menuitemcheckbox", { name: "board" })
        .getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      screen
        .getByRole("menuitemcheckbox", { name: "ui" })
        .getAttribute("aria-checked"),
    ).toBe("true");
  },
);

test.each(["ArrowLeft", "Escape"])(
  "a filter submenu stays dismissed after %s and an earlier hover timer",
  async (exitKey) => {
    bridge.invoke.mockImplementation((command: string, args?: object) => {
      if (command === "ticket_tag_vocabulary")
        return tagVocabularyFixture("board", "ui");
      if (command === "find_tickets")
        return [bulkTicket(1, { title: "Intent row" })];
      return bridgeDefault(command, args);
    });
    render(<App />);
    await screen.findByRole("button", { name: /Intent row/ });
    await userEvent.click(screen.getByRole("button", { name: "Filters" }));
    vi.useFakeTimers();
    try {
      const tags = screen.getByRole("menuitem", { name: "Tags" });
      fireEvent.pointerMove(tags, { pointerType: "mouse" });
      fireEvent.click(tags);
      fireEvent.keyDown(tags, { key: "ArrowRight" });
      const choice = screen.getByRole("menuitemcheckbox", { name: "board" });
      expect(document.activeElement).toBe(choice);
      fireEvent.keyDown(choice, { key: exitKey });
      expect(screen.queryByRole("menu", { name: "Tags" })).toBeNull();
      expect(document.activeElement).toBe(tags);
      fireEvent.keyDown(tags, { key: "ArrowLeft" });
      // The old hover timer must not reopen a submenu the person just left.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(101);
      });
      expect(screen.queryByRole("menu", { name: "Tags" })).toBeNull();
      expect(document.activeElement).toBe(tags);
      fireEvent.keyDown(tags, { key: "ArrowRight" });
      expect(screen.getByRole("menu", { name: "Tags" })).toBeTruthy();
      expect(document.activeElement).toBe(
        screen.getByRole("menuitemcheckbox", { name: "board" }),
      );
    } finally {
      vi.useRealTimers();
    }
  },
);

test("filter drafts keep every tag and Status when keyboard selection closes a pointer-opened menu", async ({
  onTestFinished,
}) => {
  // Only opening the list and applying the filters should trigger reads here.
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  const user = userEvent.setup();
  const tickets = [
    bulkTicket(1, {
      title: "Both draft tags",
      status: "Todo",
      tags: ["board", "ui"],
    }),
    bulkTicket(2, { title: "Other draft row", status: "Done", tags: [] }),
  ];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "ticket_tag_vocabulary")
      return tagVocabularyFixture("board", "ui");
    if (command === "find_tickets") {
      const filter = (
        args as { filter: { status: string | null; tag_ids?: string[] } }
      ).filter;
      return tickets.filter(
        (ticket) =>
          (!filter.status || ticket.status === filter.status) &&
          (filter.tag_ids ?? []).every((id) => ticket.tags.includes(id)),
      );
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  const retained = await screen.findByRole("button", {
    name: /Other draft row/,
  });
  const trigger = screen.getByRole("button", { name: "Filters" });
  await user.click(trigger);
  await user.click(screen.getByRole("menuitem", { name: /^Tags/ }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "board" }),
  );
  await user.click(screen.getByRole("menuitemcheckbox", { name: "ui" }));
  expect(screen.queryByLabelText("Active filters")).toBeNull();
  expect(retained.isConnected).toBe(true);
  // Move back to the parent dimension and choose Status with the keyboard.
  await user.keyboard("{ArrowLeft}{Home}{ArrowRight}{End}{Enter}");
  const bar = await screen.findByLabelText("Active filters");
  expect(bar.textContent).toContain("StatusDuplicate");
  // Both tags are checked below, even when the second chip overflows.
  expect(bar.textContent).toMatch(/Tagsboard and ui|\+1 more/);
  await waitFor(() => expect(screen.queryAllByRole("menu")).toHaveLength(0));
  expect(document.activeElement).toBe(trigger);
  await screen.findByText("No tickets match these filters");
  expect(
    screen.queryByRole("heading", { name: "Your workspace is ready" }),
  ).toBeNull();
  expect(
    screen.getByText("Remove a filter above to see more tickets."),
  ).toBeTruthy();
  expect(
    bridge.invoke.mock.calls
      .filter(([name]) => name === "find_tickets")
      .map(([, args]) => args),
  ).toEqual([
    expect.objectContaining({
      filter: expect.objectContaining({ status: null, tags: [] }),
    }),
    expect.objectContaining({
      filter: expect.objectContaining({
        status: "Duplicate",
        tags: [],
        tag_ids: ["board", "ui"],
      }),
    }),
  ]);
  await user.click(trigger);
  await user.click(screen.getByRole("menuitem", { name: /^Tags/ }));
  for (const tag of ["board", "ui"])
    expect(
      screen
        .getByRole("menuitemcheckbox", { name: tag })
        .getAttribute("aria-checked"),
    ).toBe("true");
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(
    screen.getByRole("menuitem", { name: /^Tags/ }),
  );
  await user.keyboard("{Escape}");
  await user.click(
    screen.getAllByRole("button", { name: "Clear filters" })[0]!,
  );
  await screen.findByRole("button", { name: /Other draft row/ });
  expect(screen.queryByLabelText("Active filters")).toBeNull();
});

test("filter checks stay staged until the menu closes, then the bar follows the header", async () => {
  const tickets = [
    bulkTicket(1, { title: "First retained row", tags: ["polish"] }),
    bulkTicket(2, { title: "Second retained row", tags: [] }),
  ];
  bridge.invoke.mockImplementation(
    (
      command: string,
      args?: {
        filter?: { tag_ids?: string[] };
        id?: string;
        reference?: string;
      },
    ) => {
      if (command === "find_tickets")
        return args?.filter?.tag_ids?.length ? tickets.slice(0, 1) : tickets;
      if (command === "ticket_tag_vocabulary")
        return tagVocabularyFixture("polish");
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const first = await screen.findByRole("button", {
    name: /First retained row/,
  });
  const second = await screen.findByRole("button", {
    name: /Second retained row/,
  });
  expect(screen.queryByLabelText("Active filters")).toBeNull();
  fireEvent.keyDown(screen.getByRole("button", { name: "Filters" }), {
    key: "Enter",
  });
  fireEvent.keyDown(await screen.findByRole("menuitem", { name: /^Tags/ }), {
    key: "ArrowRight",
  });
  fireEvent.click(
    await screen.findByRole("menuitemcheckbox", { name: "polish" }),
  );
  expect(screen.queryByLabelText("Active filters")).toBeNull();
  expect(first.isConnected).toBe(true);
  expect(second.isConnected).toBe(true);
  const latestRead = bridge.invoke.mock.calls
    .filter(([name]) => name === "find_tickets")
    .at(-1)?.[1];
  expect(latestRead).toMatchObject({ filter: { tags: [] } });
  expect(latestRead).not.toHaveProperty("filter.tag_ids");
  for (let step = 0; step < 3 && screen.queryAllByRole("menu").length; step++) {
    fireEvent.keyDown(document.activeElement ?? document.body, {
      key: "Escape",
    });
    await act(async () => {});
  }
  const bar = await screen.findByLabelText("Active filters");
  // The bar sits in its Expand, which follows the header.
  expect(
    bar
      .closest('[data-slot="expand"]')
      ?.previousElementSibling?.getAttribute("data-slot"),
  ).toBe("pane-header");
  await vi.waitFor(() =>
    expect(
      screen.queryByRole("button", { name: /Second retained row/ }),
    ).toBeNull(),
  );
  fireEvent.click(within(bar).getByRole("button", { name: "Clear filters" }));
  await screen.findByRole("button", { name: /Second retained row/ });
  expect(screen.queryByLabelText("Active filters")).toBeNull();
});
