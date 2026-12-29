// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import type { StatusCounts, Ticket } from "@/lib/api/client";
import { bridgeDefault } from "@/test/bridge-defaults";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { setPreference } from "@/lib/preferences";
import { TicketBoard } from "./TicketBoard";
import { TicketList } from "./TicketList";
import { TicketListPane } from "./TicketListPane";
import type { RowScope } from "./ticket-row";
import { useBulkEdit } from "./useBulkEdit";
import { useTicketWorkspace } from "./useTicketWorkspace";

const bridge = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", async () => ({
  invoke: (await import("@/test/ticket-row-fixtures")).withTicketRowFixtures(
    bridge.invoke,
  ),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: bridge.listen }));

const ticket = (n: number, overrides: Partial<Ticket> = {}): Ticket => ({
  id: String(n),
  trashed: false,
  reference: `T-KQ${n}`,
  title: `Ticket ${n}`,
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

const tickets = (count: number) =>
  Array.from({ length: count }, (_, index) => ticket(index + 1));

const scope: RowScope = {
  showPlan: true,
  showProject: true,
  plans: [],
  projects: [],
};

const countsOf = (rows: Ticket[]): StatusCounts => ({
  total: rows.length,
  todo: rows.filter((row) => row.status === "Todo").length,
  in_progress: rows.filter((row) => row.status === "In progress").length,
  in_review: rows.filter((row) => row.status === "In review").length,
  done: rows.filter((row) => row.status === "Done").length,
  canceled: rows.filter((row) => row.status === "Canceled").length,
  duplicate: rows.filter((row) => row.status === "Duplicate").length,
});

let reducedMotion = false;
let resizeCallbacks: { target: Element; callback: ResizeObserverCallback }[] =
  [];
let rafQueue: { id: number; callback: FrameRequestCallback }[] = [];
let nextRafId = 1;

const stepFrames = async (count = 1) => {
  for (let i = 0; i < count; i++) {
    const batch = rafQueue.splice(0);
    await act(async () => {
      for (const frame of batch) frame.callback(performance.now());
    });
  }
};

beforeEach(() => {
  reducedMotion = false;
  resizeCallbacks = [];
  rafQueue = [];
  nextRafId = 1;
  bridge.listen.mockResolvedValue(() => {});
  vi.stubGlobal(
    "matchMedia",
    (query: string) =>
      ({
        matches: query.includes("prefers-reduced-motion") && reducedMotion,
        media: query,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }) as unknown as MediaQueryList,
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private callback: ResizeObserverCallback;
      constructor(callback: ResizeObserverCallback) {
        this.callback = callback;
      }
      observe(target: Element) {
        resizeCallbacks.push({ target, callback: this.callback });
      }
      unobserve() {}
      disconnect() {}
    },
  );
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    const id = nextRafId++;
    rafQueue.push({ id, callback });
    return id;
  });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => {
    rafQueue = rafQueue.filter((item) => item.id !== id);
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  bridge.invoke.mockReset();
  bridge.listen.mockReset();
});

test("jump-loaded rows mount at settled height immediately while normal new rows still animate space", () => {
  const page0 = tickets(5);
  const view = render(
    <MotionProvider>
      <TestReads>
        <TicketList
          tickets={page0}
          selected={null}
          onOpen={vi.fn()}
          bulkSelection={[]}
          onToggle={vi.fn()}
          selectable
          scope={scope}
          visible
          reveal="T-KQ12"
          onRevealed={vi.fn()}
        />
      </TestReads>
    </MotionProvider>,
  );

  // Jump adds rows 6..12 while reveal is active: no height: 0px entry animation.
  const page0And1 = tickets(12);
  view.rerender(
    <MotionProvider>
      <TestReads>
        <TicketList
          tickets={page0And1}
          selected="T-KQ12"
          onOpen={vi.fn()}
          bulkSelection={[]}
          onToggle={vi.fn()}
          selectable
          scope={scope}
          visible
          reveal="T-KQ12"
          onRevealed={vi.fn()}
        />
      </TestReads>
    </MotionProvider>,
  );

  const jumpRow = screen.getByText("Ticket 12").closest("li")!;
  expect(jumpRow.style.height).not.toBe("0px");

  // Once reveal clears, a normal newly added row still mounts with height: 0px for arrival.
  const withCreated = [...page0And1, ticket(13)];
  view.rerender(
    <MotionProvider>
      <TestReads>
        <TicketList
          tickets={withCreated}
          selected="T-KQ12"
          onOpen={vi.fn()}
          bulkSelection={[]}
          onToggle={vi.fn()}
          selectable
          scope={scope}
          visible
          reveal={null}
          onRevealed={vi.fn()}
        />
      </TestReads>
    </MotionProvider>,
  );

  const normalNewRow = screen.getByText("Ticket 13").closest("li")!;
  expect(normalNewRow.style.height).toBe("0px");
});

test.each([
  { name: "normal motion", reduced: false },
  { name: "reduced motion", reduced: true },
])(
  "post-layout reveal adjusts past sticky header and content-visibility drift ($name)",
  async ({ reduced }) => {
    reducedMotion = reduced;
    const rows = tickets(30);
    const onRevealed = vi.fn();

    let scrollTopValue = 0;
    let driftApplied = false;
    const rowTopDocument = () => (driftApplied ? 1560 : 1480);
    const rowHeight = 56;
    const headerHeight = 44;

    const view = render(
      <MotionProvider>
        <TestReads>
          <div className="ticket-scroll">
            <TicketList
              tickets={rows}
              selected="T-KQ30"
              onOpen={vi.fn()}
              bulkSelection={[]}
              onToggle={vi.fn()}
              selectable
              scope={scope}
              grouping={{ counts: countsOf(rows) }}
              visible
              reveal={null}
              onRevealed={onRevealed}
            />
          </div>
        </TestReads>
      </MotionProvider>,
    );

    const scroller = document.querySelector<HTMLElement>(".ticket-scroll")!;
    const header = document.querySelector<HTMLElement>(".ticket-group-header")!;
    const targetRow = screen.getByText("Ticket 30").closest("button")!;

    Object.defineProperty(scroller, "clientHeight", {
      configurable: true,
      get: () => 200,
    });
    Object.defineProperty(scroller, "clientWidth", {
      configurable: true,
      get: () => 400,
    });
    Object.defineProperty(scroller, "scrollHeight", {
      configurable: true,
      get: () => 2200,
    });
    Object.defineProperty(scroller, "scrollTop", {
      configurable: true,
      get: () => scrollTopValue,
      set: (value: number) => {
        scrollTopValue = Math.max(0, value);
      },
    });
    scroller.getBoundingClientRect = () =>
      ({
        top: 0,
        bottom: 200,
        left: 0,
        right: 400,
        width: 400,
        height: 200,
      }) as DOMRect;
    header.getBoundingClientRect = () =>
      ({
        top: 0,
        bottom: headerHeight,
        left: 0,
        right: 400,
        width: 400,
        height: headerHeight,
      }) as DOMRect;
    targetRow.getBoundingClientRect = () => {
      const top = rowTopDocument() - scrollTopValue;
      return {
        top,
        bottom: top + rowHeight,
        left: 0,
        right: 400,
        width: 400,
        height: rowHeight,
      } as DOMRect;
    };
    targetRow.scrollIntoView = vi.fn(() => {
      // Simulate initial synchronous scrollIntoView landing under the sticky header!
      scrollTopValue = rowTopDocument() - 10;
    });

    view.rerender(
      <MotionProvider>
        <TestReads>
          <div className="ticket-scroll">
            <TicketList
              tickets={rows}
              selected="T-KQ30"
              onOpen={vi.fn()}
              bulkSelection={[]}
              onToggle={vi.fn()}
              selectable
              scope={scope}
              grouping={{ counts: countsOf(rows) }}
              visible
              reveal="T-KQ30"
              onRevealed={onRevealed}
            />
          </div>
        </TestReads>
      </MotionProvider>,
    );

    // After first frame, targetRow is under the sticky header (top 10 < 44), so onRevealed MUST NOT fire yet.
    await stepFrames(1);
    expect(onRevealed).not.toHaveBeenCalled();

    // Simulate content-visibility layout expansion shifting upstream rows by +80px before confirmation finishes.
    driftApplied = true;
    await act(async () => {
      for (const entry of resizeCallbacks) {
        entry.callback([], {} as ResizeObserver);
      }
    });
    await stepFrames(1);
    expect(onRevealed).not.toHaveBeenCalled();

    // Allow post-layout verification frames to settle; row ends completely inside [44, 200] and onRevealed fires.
    await stepFrames(3);
    const finalRect = targetRow.getBoundingClientRect();
    expect(finalRect.top).toBeGreaterThanOrEqual(headerHeight);
    expect(finalRect.bottom).toBeLessThanOrEqual(200);
    expect(onRevealed).toHaveBeenCalledTimes(1);
  },
);

test("manual scrolling during post-layout confirmation cancels reveal without forcing scroll back", async () => {
  const rows = tickets(30);
  const onRevealed = vi.fn();
  let scrollTopValue = 0;

  const view = render(
    <MotionProvider>
      <TestReads>
        <div className="ticket-scroll">
          <TicketList
            tickets={rows}
            selected="T-KQ30"
            onOpen={vi.fn()}
            bulkSelection={[]}
            onToggle={vi.fn()}
            selectable
            scope={scope}
            visible
            reveal={null}
            onRevealed={onRevealed}
          />
        </div>
      </TestReads>
    </MotionProvider>,
  );

  const scroller = document.querySelector<HTMLElement>(".ticket-scroll")!;
  const targetRow = screen.getByText("Ticket 30").closest("button")!;
  Object.defineProperty(scroller, "clientHeight", {
    configurable: true,
    get: () => 200,
  });
  Object.defineProperty(scroller, "clientWidth", {
    configurable: true,
    get: () => 400,
  });
  Object.defineProperty(scroller, "scrollHeight", {
    configurable: true,
    get: () => 2200,
  });
  Object.defineProperty(scroller, "scrollTop", {
    configurable: true,
    get: () => scrollTopValue,
    set: (value: number) => {
      scrollTopValue = Math.max(0, value);
    },
  });
  scroller.getBoundingClientRect = () =>
    ({
      top: 0,
      bottom: 200,
      left: 0,
      right: 400,
      width: 400,
      height: 200,
    }) as DOMRect;
  targetRow.getBoundingClientRect = () => {
    const top = 1480 - scrollTopValue;
    return {
      top,
      bottom: top + 52,
      left: 0,
      right: 400,
      width: 400,
      height: 52,
    } as DOMRect;
  };
  targetRow.scrollIntoView = vi.fn(() => {
    scrollTopValue = 1332;
  });

  view.rerender(
    <MotionProvider>
      <TestReads>
        <div className="ticket-scroll">
          <TicketList
            tickets={rows}
            selected="T-KQ30"
            onOpen={vi.fn()}
            bulkSelection={[]}
            onToggle={vi.fn()}
            selectable
            scope={scope}
            visible
            reveal="T-KQ30"
            onRevealed={onRevealed}
          />
        </div>
      </TestReads>
    </MotionProvider>,
  );

  await stepFrames(1);
  expect(onRevealed).not.toHaveBeenCalled();

  // User wheels back to top manually mid-reveal.
  fireEvent.wheel(scroller, { deltaY: -120 });
  scrollTopValue = 20;
  fireEvent.scroll(scroller);

  await stepFrames(4);
  expect(scrollTopValue).toBe(20);
  expect(onRevealed).toHaveBeenCalledTimes(1);
});

test("manual scrolling during paging in TicketListPane cancels jump without fetching more pages", async () => {
  const signal = fakeChangeSignal();
  const requestedOffsets: number[] = [];
  const allRows = Array.from({ length: 150 }, (_, i) => ticket(i + 1));
  const pendingPage1 = deferred<{ ticket: Ticket; latest_update: null }[]>();

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      const { filter } = args as { filter: { offset: number; limit: number } };
      requestedOffsets.push(filter.offset);
      if (filter.offset === 50) return pendingPage1.promise;
      return allRows
        .slice(filter.offset, filter.offset + filter.limit)
        .map((item) => ({ ticket: item, latest_update: null }));
    }
    if (command === "count_tickets") return countsOf(allRows);
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  let workspaceRef: ReturnType<typeof useTicketWorkspace> | null = null;
  function Host() {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn());
    const bulk = useBulkEdit(vi.fn());
    workspaceRef = workspace;
    const listRef = { current: null };
    return (
      <>
        <output aria-label="reveal-ref">{workspace.reveal ?? "none"}</output>
        <TicketListPane
          workspace={workspace}
          bulk={bulk}
          listRef={listRef}
          planState={{ pending: false, apply: vi.fn() } as never}
          onOpen={vi.fn()}
          onCreate={vi.fn()}
        />
      </>
    );
  }

  render(
    <MotionProvider>
      <TestReads signal={signal}>
        <Host />
      </TestReads>
    </MotionProvider>,
  );

  await act(async () => {
    await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  expect(requestedOffsets).toEqual([0]);

  await act(async () => {
    workspaceRef!.jump("T-KQ120", false);
  });
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("T-KQ120");
  expect(requestedOffsets).toEqual([0, 50]);

  const scroller = document.querySelector<HTMLElement>(".ticket-scroll")!;
  fireEvent.wheel(scroller, { deltaY: -40 });
  fireEvent.scroll(scroller);

  expect(screen.getByLabelText("reveal-ref").textContent).toBe("none");

  await act(async () => {
    pendingPage1.resolve(
      allRows
        .slice(50, 100)
        .map((item) => ({ ticket: item, latest_update: null })),
    );
  });
  expect(requestedOffsets).toEqual([0, 50]);
});

test("Board card reveal confirms visibility inside its column body after layout and cancels on manual scroll", async () => {
  setPreference("ticketLayout", "board");
  const rows = tickets(15);
  const onRevealed = vi.fn();
  let colScrollTop = 0;

  const mockWorkspace = {
    layout: "board" as const,
    statusLayout: { ready: true, failure: null, retry: vi.fn() },
    selected: "T-KQ15",
    tags: "",
    tagVocabulary: undefined,
    plans: [],
    projects: [],
    navigation: { kind: "all" as const, project: "all", plan: "" },
    filter: "all",
    query: "",
    plan: "",
    status: "",
    tagGroups: [],
    availability: "",
    family: "",
    source: "all",
    trash: false,
    rememberBoard: vi.fn(),
    boardScroll: () => undefined,
    settleScroll: () => 0,
    setSelected: vi.fn(),
    statusAction: {
      choose: vi.fn(),
      pending: new Set(),
      moves: new Map(),
      failures: {},
      notice: "",
      noticeUndo: undefined,
      dismissNotice: vi.fn(),
      review: null,
      returnFocus: vi.fn(),
      cancelReview: vi.fn(),
      confirmLeave: vi.fn(),
      completeDuplicate: vi.fn(),
      reconcileDuplicate: vi.fn(),
      retry: vi.fn(),
      dismissFailure: vi.fn(),
    },
    board: {
      key: "all",
      fresh: new Set<string>(),
      refresh: vi.fn(),
      loadMore: vi.fn(),
      matches: vi.fn(),
      confirmTicket: vi.fn(),
      placeTicket: vi.fn(),
      columns: [
        "In progress",
        "In review",
        "Todo",
        "Done",
        "Canceled",
        "Duplicate",
      ].map((status) => ({
        status,
        tickets: status === "Todo" ? rows : [],
        total: status === "Todo" ? rows.length : 0,
        loading: false,
        error: "",
      })),
    },
  } as unknown as ReturnType<typeof useTicketWorkspace>;

  const boardView = render(
    <MotionProvider>
      <TestReads>
        <TicketBoard
          workspace={mockWorkspace}
          onOpen={vi.fn()}
          visible
          reveal={null}
          onRevealed={onRevealed}
        />
      </TestReads>
    </MotionProvider>,
  );

  const colBody = document.querySelector<HTMLElement>(
    '[data-board-status="Todo"] .board-column-body',
  )!;
  const card = document.querySelector<HTMLElement>(
    '[data-board-reference="T-KQ15"]',
  )!;
  Object.defineProperty(colBody, "clientHeight", {
    configurable: true,
    get: () => 200,
  });
  Object.defineProperty(colBody, "clientWidth", {
    configurable: true,
    get: () => 260,
  });
  Object.defineProperty(colBody, "scrollHeight", {
    configurable: true,
    get: () => 1200,
  });
  Object.defineProperty(colBody, "scrollTop", {
    configurable: true,
    get: () => colScrollTop,
    set: (value: number) => {
      colScrollTop = Math.max(0, value);
    },
  });
  colBody.getBoundingClientRect = () =>
    ({
      top: 0,
      bottom: 200,
      left: 0,
      right: 260,
      width: 260,
      height: 200,
    }) as DOMRect;
  card.getBoundingClientRect = () => {
    const top = 900 - colScrollTop;
    return {
      top,
      bottom: top + 84,
      left: 0,
      right: 250,
      width: 250,
      height: 84,
    } as DOMRect;
  };
  card.scrollIntoView = vi.fn(() => {
    // Initially undershoots leaving bottom past 200 (top = 140, bottom = 224).
    colScrollTop = 760;
  });

  boardView.rerender(
    <MotionProvider>
      <TestReads>
        <TicketBoard
          workspace={mockWorkspace}
          onOpen={vi.fn()}
          visible
          reveal="T-KQ15"
          onRevealed={onRevealed}
        />
      </TestReads>
    </MotionProvider>,
  );

  // Not revealed yet because card bottom (224) exceeds column body bottom (200)!
  await stepFrames(1);
  expect(onRevealed).not.toHaveBeenCalled();

  // After post-layout adjustment and settled frames, card is completely inside [0, 200] and onRevealed fires.
  await stepFrames(3);
  const settledRect = card.getBoundingClientRect();
  expect(settledRect.top).toBeGreaterThanOrEqual(0);
  expect(settledRect.bottom).toBeLessThanOrEqual(200);
  expect(onRevealed).toHaveBeenCalledTimes(1);
});

test("does not render No tickets in an unsettled Board column whose total is null", () => {
  const mockWorkspace = {
    layout: "board" as const,
    statusLayout: { ready: true, failure: null, retry: vi.fn() },
    selected: null,
    tags: "",
    tagVocabulary: undefined,
    plans: [],
    projects: [],
    navigation: { kind: "all" as const, project: "all", plan: "" },
    filter: "all",
    query: "",
    plan: "",
    status: "",
    tagGroups: [],
    availability: "",
    family: "",
    source: "all",
    trash: false,
    rememberBoard: vi.fn(),
    boardScroll: () => undefined,
    loading: false,
    error: "",
    tickets: [],
    counts: null,
    refresh: vi.fn(),
    settleScroll: () => 0,
    setSelected: vi.fn(),
    statusAction: {
      choose: vi.fn(),
      pending: new Set(),
      moves: new Map(),
      failures: {},
      notice: "",
      noticeUndo: undefined,
      dismissNotice: vi.fn(),
      review: null,
      returnFocus: vi.fn(),
      cancelReview: vi.fn(),
      confirmLeave: vi.fn(),
      completeDuplicate: vi.fn(),
      reconcileDuplicate: vi.fn(),
      retry: vi.fn(),
      dismissFailure: vi.fn(),
    },
    board: {
      key: "all",
      fresh: new Set<string>(),
      refresh: vi.fn(),
      loadMore: vi.fn(),
      matches: vi.fn(),
      confirmTicket: vi.fn(),
      placeTicket: vi.fn(),
      columns: [
        "In progress",
        "In review",
        "Todo",
        "Done",
        "Canceled",
        "Duplicate",
      ].map((status) => ({
        status,
        tickets: [],
        total: status === "Todo" ? null : 0,
        loading: false,
        error: "",
      })),
    },
  } as unknown as ReturnType<typeof useTicketWorkspace>;

  render(
    <MotionProvider>
      <TestReads>
        <TicketBoard
          workspace={mockWorkspace}
          onOpen={vi.fn()}
          visible
          reveal={null}
          onRevealed={vi.fn()}
        />
      </TestReads>
    </MotionProvider>,
  );

  const todoCol = screen.getByRole("region", { name: "Todo column" });
  expect(todoCol.textContent).not.toContain("No tickets");
  const inProgressCol = screen.getByRole("region", {
    name: "In progress column",
  });
  expect(inProgressCol.textContent).toContain("No tickets");
});
