// @vitest-environment jsdom
import { Profiler, memo, useEffect, useState } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Kept } from "@/components/layout/Kept";
import { WorkspaceSidebar } from "@/components/layout/WorkspaceSidebar";
import { useSidebarLists } from "@/components/layout/use-sidebar-lists";
import { rowTokens } from "@/components/ui/row-motion";
import { SidebarProvider } from "@/components/ui/sidebar";
import { StatusLineRegion } from "@/components/ui/status-line";
import { useTicketRuns } from "@/features/automations/use-ticket-runs";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import { useConflicts } from "@/features/sync-review/use-conflicts";
import { InboxAttentionProvider } from "@/features/tickets/inbox-attention";
import { TicketList } from "@/features/tickets/TicketList";
import type { RowScope } from "@/features/tickets/ticket-row";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import { usePullRequestAttention } from "@/features/tickets/use-pull-request-attention";
import type { Ticket } from "@/lib/api/client";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { frames } from "@/test/motion-clock";
import { createComponentDrawCounter } from "@/test/component-draws";
import { read } from "./catalog";
import { pollWorkspaceChanges } from "./change-signal";
import { fakeChangeSignal } from "./fake-signal";
import { ticketRead } from "./reads";
import { deferred } from "./test-support";
import { TestReads } from "./testing";
import { useRead } from "./use-read";
import { Visibility } from "./Visibility";
import { WorkspaceReads } from "./WorkspaceReads";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@/lib/api/workspace-id", () => ({
  readWorkspaceId: async () => "workspace",
}));

vi.mock("@/components/ui/row-motion", async (original) => {
  const actual = await original<typeof import("@/components/ui/row-motion")>();
  return { ...actual, rowTokens: vi.fn(actual.rowTokens) };
});

vi.mock("@/features/sync-status/SidebarSyncStatus", () => ({
  SidebarSyncStatus: () => null,
}));
vi.mock("@/components/layout/SidebarSettingsButton", () => ({
  SidebarSettingsButton: () => null,
}));

afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
  vi.mocked(rowTokens).mockClear();
  vi.restoreAllMocks();
});

const ticket = (index: number, overrides: Partial<Ticket> = {}): Ticket => ({
  id: String(index),
  trashed: false,
  reference: `T-KQ${index}`,
  title: `Ticket ${index}`,
  status: "Todo",
  body: "",
  tags: [],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  duplicate_of: null,
  duplicates: [],
  prerequisites: [],
  ...overrides,
});

const scope: RowScope = {
  showPlan: true,
  showProject: true,
  plans: [{ id: "p1", name: "Launch" }],
  projects: [{ id: "pr1", name: "Website" }],
};

test("an outside update that changes nothing on the Ticket list draws zero Ticket list rows", async () => {
  const until = new Date(Date.now() + 60_000).toISOString();
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "ticket_pull_request_attention")
      return [
        {
          reference: "T-KQ1",
          checks_failed_until: [until],
          changes_requested_until: [],
        },
      ];
    if (command === "inbox_attention")
      return {
        entries: [],
        reviews: [],
        reminders: [{ reference: "T-KQ1", due_at: "2020-01-01T00:00:00Z" }],
      };
    if (command === "sync_conflicts")
      return [
        {
          kind: "ticket",
          id: "2",
          reference: "T-KQ2",
          title: "Ticket 2",
          fields: ["status"],
          detected_at: "2026-11-11T18:41:00Z",
          read: false,
        },
      ];
    if (command === "ticket_tag_vocabulary")
      return { groups: [], tags: [], read_only: false };
    return [];
  });

  const signal = fakeChangeSignal();
  const tickets = [ticket(1), ticket(2), ticket(3), ticket(4), ticket(5)];
  let listDraws = 0;
  const onOpen = vi.fn();
  const onToggle = vi.fn();
  const bulkSelection: string[] = [];

  render(
    <TestReads signal={signal}>
      <InboxAttentionProvider>
        <Profiler
          id="ticket-list"
          onRender={() => {
            listDraws += 1;
          }}
        >
          <TicketList
            tickets={tickets}
            selected={null}
            onOpen={onOpen}
            bulkSelection={bulkSelection}
            onToggle={onToggle}
            selectable
            scope={scope}
          />
        </Profiler>
      </InboxAttentionProvider>
    </TestReads>,
  );

  await screen.findByRole("button", {
    name: /Ticket 1/,
    description: "Checks failed on 1 pull request.",
  });
  expect(await screen.findByText("Needs review")).toBeTruthy();

  bridge.invoke.mockClear();
  vi.mocked(rowTokens).mockClear();
  listDraws = 0;

  await act(async () => signal.change());

  expect(bridge.invoke.mock.calls.map(([command]) => command)).toEqual(
    expect.arrayContaining([
      "ticket_pull_request_attention",
      "inbox_attention",
      "sync_conflicts",
    ]),
  );
  expect(listDraws).toBe(0);
  expect(rowTokens).not.toHaveBeenCalled();
});

const filesPageRead = read({
  key: "outside-change-files",
  call: async () =>
    Array.from({ length: 12 }, (_, index) => ({
      id: `f-${index}`,
      name: `file-${index}.png`,
    })),
  failure: "load files",
});
const documentsPageRead = read({
  key: "outside-change-documents",
  call: async () =>
    Array.from({ length: 12 }, (_, index) => ({
      id: `d-${index}`,
      title: `Doc ${index}`,
    })),
  failure: "load documents",
});
const plansPageRead = read({
  key: "outside-change-plans",
  call: async () => ({ id: "p1", name: "Launch", todo: 2, done: 3 }),
  failure: "load plan",
});
const chatsPageRead = read({
  key: "outside-change-chats",
  call: async () =>
    Array.from({ length: 12 }, (_, index) => ({
      id: `c-${index}`,
      title: `Chat ${index}`,
    })),
  failure: "load chats",
});

type PageKey =
  "files" | "tickets" | "ticket" | "inbox" | "documents" | "plans" | "chats";

test("an outside update stays well below 10,000 component draws with Files, Ticket list, Ticket, Inbox, Documents, Plans, or Chats open", async () => {
  const until = new Date(Date.now() + 60_000).toISOString();
  let extraConflict = false;
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "ticket_pull_request_attention")
      return [
        {
          reference: "T-KQ1",
          checks_failed_until: [until],
          changes_requested_until: [],
        },
      ];
    if (command === "inbox_attention")
      return {
        entries: [],
        reviews: [],
        busy_tickets: ["T-KQ3"],
        closed_chat_tickets: ["T-KQ4"],
        closed_today_todos: ["closed-delegation"],
        open_today_ticket_todos: ["open-delegation"],
        reminders: [{ reference: "T-KQ1", due_at: "2020-01-01T00:00:00Z" }],
      };
    if (command === "sync_conflicts")
      return extraConflict
        ? [
            {
              kind: "ticket",
              id: "2",
              reference: "T-KQ2",
              title: "Ticket 2",
              fields: ["status"],
              detected_at: "2026-11-11T18:41:00Z",
              read: false,
            },
          ]
        : [];
    if (command === "ticket_tag_vocabulary")
      return { groups: [], tags: [], read_only: false };
    if (command === "active_plan_counts")
      return {
        p1: {
          todo: 2,
          in_progress: 0,
          in_review: 0,
          done: 3,
          canceled: 0,
          duplicate: 0,
        },
      };
    if (command === "show_ticket") return tickets[0];
    if (command === "automation_run_list_for_ticket") return [];
    return [];
  });

  const signal = fakeChangeSignal();
  const tickets = Array.from({ length: 15 }, (_, index) => ticket(index + 1));
  const plans = [{ id: "p1", name: "Launch", archived: false }];
  const projects: [] = [];
  const navigation = { kind: "all" as const, project: "all", plan: "" };
  const feature = { overview: NO_CHAT_OVERVIEW, requestChat: vi.fn() };
  const onOpen = vi.fn();
  const onToggle = vi.fn();
  const bulkSelection: string[] = [];
  const onOpenPalette = vi.fn();
  const onScope = vi.fn();
  const setCreating = vi.fn();
  const createTriggerRef = { current: null };
  const onError = vi.fn();
  const onProjectChange = async () => {};

  const counter = createComponentDrawCounter();

  const FilesPane = memo(function FilesPane() {
    const { value = [] } = useRead(filesPageRead, null);
    return (
      <section aria-label="Files pane">
        {value.map((f) => (
          <div key={f.id}>{f.name}</div>
        ))}
      </section>
    );
  });

  const InboxPane = memo(function InboxPane() {
    const attention = useInboxAttention();
    return (
      <section aria-label="Inbox pane">
        <span>Needs: {attention?.needsCount ?? 0}</span>
        {attention?.closedTodayTodos?.has("closed-delegation") &&
          attention.openTodayTicketTodos?.has("open-delegation") && (
            <span>Today targets loaded</span>
          )}
      </section>
    );
  });

  const DocumentsPane = memo(function DocumentsPane() {
    const { value = [] } = useRead(documentsPageRead, null);
    const { conflicts } = useConflicts();
    return (
      <section aria-label="Documents pane">
        <span>Conflicts: {conflicts.length}</span>
        {value.map((d) => (
          <div key={d.id}>{d.title}</div>
        ))}
      </section>
    );
  });

  const PlansPane = memo(function PlansPane() {
    const { value } = useRead(plansPageRead, null);
    const pr = usePullRequestAttention(tickets);
    return (
      <section aria-label="Plans pane">
        <span>{value ? `${value.done}/${value.todo + value.done}` : ""}</span>
        <span>PR: {pr.size}</span>
      </section>
    );
  });

  const ChatsPane = memo(function ChatsPane({ active }: { active: boolean }) {
    const { value = [] } = useRead(chatsPageRead, null);
    const runs = useTicketRuns("T-KQ1", active);
    return (
      <section aria-label="Chats pane">
        <span>Runs: {runs.runs.length}</span>
        {value.map((c) => (
          <div key={c.id}>{c.title}</div>
        ))}
      </section>
    );
  });

  const TicketDetailPane = memo(function TicketDetailPane({
    active,
  }: {
    active: boolean;
  }) {
    const { value } = useRead(ticketRead, "T-KQ1");
    const runs = useTicketRuns("T-KQ1", active);
    const { conflicts } = useConflicts();
    return (
      <section aria-label="Ticket detail pane">
        <span>{value?.title ?? ""}</span>
        <span>Runs: {runs.runs.length}</span>
        <span>Conflicts: {conflicts.length}</span>
      </section>
    );
  });

  const pages: PageKey[] = [
    "files",
    "tickets",
    "ticket",
    "inbox",
    "documents",
    "plans",
    "chats",
  ];

  const sidebarRead = { known: true, failure: null, retry: async () => {} };
  function Shell() {
    const [active, setActive] = useState<PageKey>("files");
    const lists = useSidebarLists();
    return (
      <StatusLineRegion>
        <SidebarProvider>
          <ChatFeatureContext value={feature as never}>
            <div role="toolbar" aria-label="Switch page">
              {pages.map((page) => (
                <button
                  key={page}
                  type="button"
                  onClick={() => setActive(page)}
                >
                  open-{page}
                </button>
              ))}
            </div>
            <Profiler id="sidebar" onRender={counter.onRender}>
              <WorkspaceSidebar
                view={
                  active === "files"
                    ? "attachments"
                    : active === "ticket"
                      ? "tickets"
                      : active
                }
                onOpenPalette={onOpenPalette}
                createDisabledReason={null}
                counts={null}
                lists={lists}
                projectRead={sidebarRead}
                planRead={sidebarRead}
                setView={vi.fn() as never}
                projects={projects}
                plans={plans}
                scope={onScope}
                setCreating={setCreating}
                createTriggerRef={createTriggerRef}
                navigation={navigation}
                onError={onError}
                onProjectChange={onProjectChange}
              />
            </Profiler>
            <Visibility hidden={active !== "files"}>
              <Kept shown={active === "files"}>
                <Profiler id="files" onRender={counter.onRender}>
                  <FilesPane />
                </Profiler>
              </Kept>
            </Visibility>
            <Visibility hidden={active !== "tickets"}>
              <Kept shown={active === "tickets"}>
                <Profiler id="tickets" onRender={counter.onRender}>
                  <TicketList
                    tickets={tickets}
                    selected={null}
                    onOpen={onOpen}
                    bulkSelection={bulkSelection}
                    onToggle={onToggle}
                    selectable
                    scope={scope}
                  />
                </Profiler>
              </Kept>
            </Visibility>
            <Visibility hidden={active !== "ticket"}>
              <Kept shown={active === "ticket"}>
                <Profiler id="ticket" onRender={counter.onRender}>
                  <TicketDetailPane active={active === "ticket"} />
                </Profiler>
              </Kept>
            </Visibility>
            <Visibility hidden={active !== "inbox"}>
              <Kept shown={active === "inbox"}>
                <Profiler id="inbox" onRender={counter.onRender}>
                  <InboxPane />
                </Profiler>
              </Kept>
            </Visibility>
            <Visibility hidden={active !== "documents"}>
              <Kept shown={active === "documents"}>
                <Profiler id="documents" onRender={counter.onRender}>
                  <DocumentsPane />
                </Profiler>
              </Kept>
            </Visibility>
            <Visibility hidden={active !== "plans"}>
              <Kept shown={active === "plans"}>
                <Profiler id="plans" onRender={counter.onRender}>
                  <PlansPane />
                </Profiler>
              </Kept>
            </Visibility>
            <Visibility hidden={active !== "chats"}>
              <Kept shown={active === "chats"}>
                <Profiler id="chats" onRender={counter.onRender}>
                  <ChatsPane active={active === "chats"} />
                </Profiler>
              </Kept>
            </Visibility>
          </ChatFeatureContext>
        </SidebarProvider>
      </StatusLineRegion>
    );
  }

  const { container } = render(
    <TestReads signal={signal}>
      <InboxAttentionProvider>
        <Shell />
      </InboxAttentionProvider>
    </TestReads>,
  );
  counter.attach(container);

  // Visit every page once so all six Kept panes are mounted and warm.
  for (const page of pages) {
    fireEvent.click(screen.getByRole("button", { name: `open-${page}` }));
    await act(async () => {});
  }
  const planScopes = within(
    screen.getByRole("navigation", { name: "Plan scopes" }),
  );
  expect(await planScopes.findByText("3/5")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "open-inbox" }));
  expect(
    await within(screen.getByRole("region", { name: "Inbox pane" })).findByText(
      "Today targets loaded",
    ),
  ).toBeTruthy();

  // For each open page, an unchanged outside update draws 0 unchanged regions (<< 10,000).
  for (const page of pages) {
    fireEvent.click(screen.getByRole("button", { name: `open-${page}` }));
    await frames(3);
    counter.reset();
    vi.mocked(rowTokens).mockClear();

    await act(async () => signal.change());

    expect(counter.total()).toBeLessThan(10_000);
    expect(counter.draws("sidebar")).toBe(0);
    expect(counter.draws("tickets")).toBe(0);
    if (page !== "ticket") expect(counter.draws("ticket")).toBe(0);
    expect(rowTokens).not.toHaveBeenCalled();
  }

  // With Files open, a real outside change (new conflict) stays far below 10,000 component draws
  // and does not redraw hidden Tickets, Ticket detail, Documents, or the unchanged Sidebar.
  fireEvent.click(screen.getByRole("button", { name: "open-files" }));
  await frames(3);
  counter.reset();
  extraConflict = true;
  await act(async () => signal.change());
  expect(counter.total()).toBeLessThan(10_000);
  expect(counter.draws("tickets")).toBe(0);
  expect(counter.draws("ticket")).toBe(0);
  expect(counter.draws("documents")).toBe(0);
  expect(counter.draws("sidebar")).toBe(0);

  // With Documents open, the conflict change redraws Documents while keeping unrelated regions at 0.
  fireEvent.click(screen.getByRole("button", { name: "open-documents" }));
  const docsPane = screen.getByRole("region", { name: "Documents pane" });
  await within(docsPane).findByText("Conflicts: 1");
  await frames(3);
  counter.reset();
  extraConflict = false;
  await act(async () => signal.change());
  await within(docsPane).findByText("Conflicts: 0");
  expect(counter.draws("documents")).toBeGreaterThan(0);
  expect(counter.total()).toBeLessThan(10_000);
  expect(counter.draws("tickets")).toBe(0);
  expect(counter.draws("ticket")).toBe(0);
  expect(counter.draws("sidebar")).toBe(0);
});

describe("startup and missing-baseline reconciliation", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  function mountViews(
    listSpec: ReturnType<typeof read<null, string>>,
    detailSpec: ReturnType<typeof read<null, string>>,
    readReminders: () => Promise<number>,
    extra?: {
      failingSpec: ReturnType<typeof read<null, string>>;
      onRetryReady?: (retry: () => Promise<void>) => void;
    },
  ) {
    function ListView() {
      const state = useRead(listSpec, null);
      return (
        <div data-testid="list">
          {state.value ?? ""}:{String(state.current)}
        </div>
      );
    }
    function DetailView() {
      const state = useRead(detailSpec, null);
      return (
        <div data-testid="detail">
          {state.value ?? ""}:{String(state.current)}
        </div>
      );
    }
    function InboxBadge() {
      const version = useWorkspaceChange();
      const [count, setCount] = useState<number | null>(null);
      useEffect(() => {
        let active = true;
        void readReminders().then((next) => {
          if (active) setCount(next);
        });
        return () => {
          active = false;
        };
      }, [version]);
      return <div data-testid="inbox">{count ?? ""}</div>;
    }
    function FailingView() {
      const state = useRead(extra!.failingSpec, null);
      useEffect(() => {
        extra?.onRetryReady?.(state.retry);
      }, [state.retry]);
      return (
        <div data-testid="failing">
          {state.status}:{state.value ?? ""}
        </div>
      );
    }
    return (
      <>
        <ListView />
        <DetailView />
        <InboxBadge />
        {extra && <FailingView />}
      </>
    );
  }

  test("shows an outside change during startup across List, Open Ticket and Inbox badge by the next poll, with one read each", async () => {
    const firstToken = deferred<number>();
    let dbToken = 0;
    let dbTitle = "Old";
    let dbReminders = 0;
    let listReads = 0;
    let detailReads = 0;
    let inboxReads = 0;
    let tokenCalls = 0;

    bridge.invoke.mockImplementation((command: string) => {
      if (command === "workspace_change_token") {
        tokenCalls += 1;
        return tokenCalls === 1 ? firstToken.promise : Promise.resolve(dbToken);
      }
      if (command === "list_titles") {
        listReads += 1;
        return Promise.resolve(dbTitle);
      }
      if (command === "show_detail") {
        detailReads += 1;
        return Promise.resolve(dbTitle);
      }
      if (command === "inbox_badge") {
        inboxReads += 1;
        return Promise.resolve(dbReminders);
      }
      return Promise.resolve(null);
    });

    const listSpec = read({
      key: "startup-list",
      call: () => bridge.invoke("list_titles") as Promise<string>,
      failure: "load list",
    });
    const detailSpec = read({
      key: "startup-detail",
      call: () => bridge.invoke("show_detail") as Promise<string>,
      failure: "load ticket",
    });
    const readReminders = () => bridge.invoke("inbox_badge") as Promise<number>;

    render(
      <WorkspaceReads>
        {mountViews(listSpec, detailSpec, readReminders)}
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    // Outside change commits before the first token poll answers.
    dbTitle = "New";
    dbReminders = 1;
    dbToken = 1;
    await act(async () => {
      firstToken.resolve(1);
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });

    expect(screen.getByTestId("list").textContent).toBe("New:true");
    expect(screen.getByTestId("detail").textContent).toBe("New:true");
    expect(screen.getByTestId("inbox").textContent).toBe("1");
    expect(listReads).toBe(1);
    expect(detailReads).toBe(1);
    expect(inboxReads).toBe(1);
  });

  test("makes no extra Workspace reads on a quiet startup", async () => {
    let listReads = 0;
    let detailReads = 0;
    let inboxReads = 0;
    bridge.invoke.mockImplementation((command: string) => {
      if (command === "workspace_change_token") return Promise.resolve(7);
      if (command === "list_titles") {
        listReads += 1;
        return Promise.resolve("Stable");
      }
      if (command === "show_detail") {
        detailReads += 1;
        return Promise.resolve("Stable");
      }
      if (command === "inbox_badge") {
        inboxReads += 1;
        return Promise.resolve(2);
      }
      return Promise.resolve(null);
    });

    const listSpec = read({
      key: "quiet-list",
      call: () => bridge.invoke("list_titles") as Promise<string>,
      failure: "load list",
    });
    const detailSpec = read({
      key: "quiet-detail",
      call: () => bridge.invoke("show_detail") as Promise<string>,
      failure: "load ticket",
    });
    const readReminders = () => bridge.invoke("inbox_badge") as Promise<number>;

    render(
      <WorkspaceReads>
        {mountViews(listSpec, detailSpec, readReminders)}
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });

    expect(screen.getByTestId("list").textContent).toBe("Stable:true");
    expect(screen.getByTestId("detail").textContent).toBe("Stable:true");
    expect(screen.getByTestId("inbox").textContent).toBe("2");
    expect(listReads).toBe(1);
    expect(detailReads).toBe(1);
    expect(inboxReads).toBe(1);
  });

  test("releases immediately on a failed first check and catches outside changes by the next poll", async () => {
    let dbToken = 0;
    let dbTitle = "Old";
    let dbReminders = 0;
    let tokenCalls = 0;
    bridge.invoke.mockImplementation((command: string) => {
      if (command === "workspace_change_token") {
        tokenCalls += 1;
        return tokenCalls === 1
          ? Promise.reject(new Error("offline"))
          : Promise.resolve(dbToken);
      }
      if (command === "list_titles") return Promise.resolve(dbTitle);
      if (command === "show_detail") return Promise.resolve(dbTitle);
      if (command === "inbox_badge") return Promise.resolve(dbReminders);
      return Promise.resolve(null);
    });

    const listSpec = read({
      key: "failed-first-list",
      call: () => bridge.invoke("list_titles") as Promise<string>,
      failure: "load list",
    });
    const detailSpec = read({
      key: "failed-first-detail",
      call: () => bridge.invoke("show_detail") as Promise<string>,
      failure: "load ticket",
    });
    const readReminders = () => bridge.invoke("inbox_badge") as Promise<number>;

    render(
      <WorkspaceReads>
        {mountViews(listSpec, detailSpec, readReminders)}
      </WorkspaceReads>,
    );
    // Releases immediately without waiting for the 100ms slow-check bound.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByTestId("list").textContent).toBe("Old:true");
    expect(screen.getByTestId("detail").textContent).toBe("Old:true");
    expect(screen.getByTestId("inbox").textContent).toBe("0");

    dbTitle = "New";
    dbReminders = 1;
    dbToken = 1;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });

    expect(screen.getByTestId("list").textContent).toBe("New:true");
    expect(screen.getByTestId("detail").textContent).toBe("New:true");
    expect(screen.getByTestId("inbox").textContent).toBe("1");
  });

  test("releases a slow first check after 100ms and catches outside changes when the delayed baseline lands", async () => {
    const firstToken = deferred<number>();
    let dbTitle = "Old";
    let dbReminders = 0;
    let tokenCalls = 0;
    bridge.invoke.mockImplementation((command: string) => {
      if (command === "workspace_change_token") {
        tokenCalls += 1;
        return tokenCalls === 1 ? firstToken.promise : Promise.resolve(1);
      }
      if (command === "list_titles") return Promise.resolve(dbTitle);
      if (command === "show_detail") return Promise.resolve(dbTitle);
      if (command === "inbox_badge") return Promise.resolve(dbReminders);
      return Promise.resolve(null);
    });

    const listSpec = read({
      key: "slow-first-list",
      call: () => bridge.invoke("list_titles") as Promise<string>,
      failure: "load list",
    });
    const detailSpec = read({
      key: "slow-first-detail",
      call: () => bridge.invoke("show_detail") as Promise<string>,
      failure: "load ticket",
    });
    const readReminders = () => bridge.invoke("inbox_badge") as Promise<number>;

    render(
      <WorkspaceReads>
        {mountViews(listSpec, detailSpec, readReminders)}
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(99);
    });
    expect(screen.queryByTestId("list")).toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(screen.getByTestId("list").textContent).toBe("Old:true");
    expect(screen.getByTestId("detail").textContent).toBe("Old:true");
    expect(screen.getByTestId("inbox").textContent).toBe("0");

    dbTitle = "New";
    dbReminders = 1;
    await act(async () => {
      firstToken.resolve(1);
      await vi.advanceTimersByTimeAsync(0);
    });

    expect(screen.getByTestId("list").textContent).toBe("New:true");
    expect(screen.getByTestId("detail").textContent).toBe("New:true");
    expect(screen.getByTestId("inbox").textContent).toBe("1");
  });

  test("does not auto-retry an idle failed read on a missing baseline, yet retries on a real token move or explicit Retry", async () => {
    let dbToken = 0;
    let dbTitle = "Old";
    let tokenCalls = 0;
    let failingCalls = 0;
    let retry!: () => Promise<void>;

    bridge.invoke.mockImplementation((command: string) => {
      if (command === "workspace_change_token") {
        tokenCalls += 1;
        return tokenCalls === 1
          ? Promise.reject(new Error("offline"))
          : Promise.resolve(dbToken);
      }
      if (command === "list_titles") return Promise.resolve(dbTitle);
      if (command === "show_detail") return Promise.resolve(dbTitle);
      if (command === "inbox_badge") return Promise.resolve(0);
      if (command === "failing_read") {
        failingCalls += 1;
        return failingCalls === 1
          ? Promise.reject(new Error("locked"))
          : Promise.resolve(`Recovered-${failingCalls}`);
      }
      return Promise.resolve(null);
    });

    const listSpec = read({
      key: "adr-list",
      call: () => bridge.invoke("list_titles") as Promise<string>,
      failure: "load list",
    });
    const detailSpec = read({
      key: "adr-detail",
      call: () => bridge.invoke("show_detail") as Promise<string>,
      failure: "load ticket",
    });
    const failingSpec = read({
      key: "adr-failing",
      call: () => bridge.invoke("failing_read") as Promise<string>,
      failure: "load failing",
    });

    render(
      <WorkspaceReads>
        {mountViews(
          listSpec,
          detailSpec,
          () => bridge.invoke("inbox_badge") as Promise<number>,
          { failingSpec, onRetryReady: (fn) => (retry = fn) },
        )}
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByTestId("failing").textContent).toBe("failed:");
    expect(failingCalls).toBe(1);

    // Recovered baseline after failed first poll reconciles healthy reads only.
    dbTitle = "New";
    dbToken = 1;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(screen.getByTestId("list").textContent).toBe("New:true");
    expect(screen.getByTestId("failing").textContent).toBe("failed:");
    expect(failingCalls).toBe(1);

    // A genuine token move retries the failed read.
    dbToken = 2;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(screen.getByTestId("failing").textContent).toBe("ready:Recovered-2");
    expect(failingCalls).toBe(2);

    await act(async () => {
      await retry();
    });
    expect(screen.getByTestId("failing").textContent).toBe("ready:Recovered-3");
    expect(failingCalls).toBe(3);
  });

  test("restarts an in-flight manual Retry when missing-baseline reconciliation fires", async () => {
    const retryRead = deferred<string>();
    let dbToken = 0;
    let dbTitle = "Old";
    let tokenCalls = 0;
    let failingCalls = 0;
    let retry!: () => Promise<void>;

    bridge.invoke.mockImplementation((command: string) => {
      if (command === "workspace_change_token") {
        tokenCalls += 1;
        return tokenCalls === 1
          ? Promise.reject(new Error("offline"))
          : Promise.resolve(dbToken);
      }
      if (command === "list_titles") return Promise.resolve(dbTitle);
      if (command === "show_detail") return Promise.resolve(dbTitle);
      if (command === "inbox_badge") return Promise.resolve(0);
      if (command === "failing_retry_inflight") {
        failingCalls += 1;
        if (failingCalls === 1) return Promise.reject(new Error("locked"));
        if (failingCalls === 2) return retryRead.promise;
        return Promise.resolve(dbTitle);
      }
      return Promise.resolve(null);
    });

    const listSpec = read({
      key: "retry-list",
      call: () => bridge.invoke("list_titles") as Promise<string>,
      failure: "load list",
    });
    const detailSpec = read({
      key: "retry-detail",
      call: () => bridge.invoke("show_detail") as Promise<string>,
      failure: "load ticket",
    });
    const failingSpec = read({
      key: "retry-inflight",
      call: () => bridge.invoke("failing_retry_inflight") as Promise<string>,
      failure: "load failing",
    });

    render(
      <WorkspaceReads>
        {mountViews(
          listSpec,
          detailSpec,
          () => bridge.invoke("inbox_badge") as Promise<number>,
          { failingSpec, onRetryReady: (fn) => (retry = fn) },
        )}
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByTestId("failing").textContent).toBe("failed:");

    let retryResolved = false;
    act(() => {
      void retry().then(() => {
        retryResolved = true;
      });
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(failingCalls).toBe(2);

    dbTitle = "New";
    dbToken = 1;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(failingCalls).toBe(3);

    await act(async () => {
      retryRead.resolve("Old");
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByTestId("failing").textContent).toBe("ready:New");
    expect(retryResolved).toBe(true);
  });

  test("catches outside changes after closing and reopening views sharing a change signal", async () => {
    const shared = pollWorkspaceChanges();
    const remountToken = deferred<number>();
    let dbToken = 0;
    let dbTitle = "Old";
    let dbInbox = 0;
    let tokenCalls = 0;
    bridge.invoke.mockImplementation((command: string) => {
      if (command === "workspace_change_token") {
        tokenCalls += 1;
        if (tokenCalls === 2) return remountToken.promise;
        return Promise.resolve(dbToken);
      }
      if (command === "list_titles") return Promise.resolve(dbTitle);
      if (command === "show_detail") return Promise.resolve(dbTitle);
      if (command === "inbox_badge") return Promise.resolve(dbInbox);
      return Promise.resolve(null);
    });

    const listSpec = read({
      key: "reopen-list",
      call: () => bridge.invoke("list_titles") as Promise<string>,
      failure: "load list",
    });
    const detailSpec = read({
      key: "reopen-detail",
      call: () => bridge.invoke("show_detail") as Promise<string>,
      failure: "load ticket",
    });
    const readReminders = () => bridge.invoke("inbox_badge") as Promise<number>;

    const first = render(
      <WorkspaceReads signal={shared}>
        {mountViews(listSpec, detailSpec, readReminders)}
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByTestId("list").textContent).toBe("Old:true");
    expect(screen.getByTestId("inbox").textContent).toBe("0");
    first.unmount();

    // Reopen while the new mount's first baseline poll is still pending.
    render(
      <WorkspaceReads signal={shared}>
        {mountViews(listSpec, detailSpec, readReminders)}
      </WorkspaceReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    dbTitle = "After reopen";
    dbInbox = 3;
    dbToken = 1;
    await act(async () => {
      remountToken.resolve(1);
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });

    expect(screen.getByTestId("list").textContent).toBe("After reopen:true");
    expect(screen.getByTestId("detail").textContent).toBe("After reopen:true");
    expect(screen.getByTestId("inbox").textContent).toBe("3");
  });
});
