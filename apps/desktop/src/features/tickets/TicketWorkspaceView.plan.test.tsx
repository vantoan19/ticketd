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
import { useEffect, useState } from "react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import type { PlaceStore } from "@/app/navigation";
import { writeDetailsPreference } from "@/features/tabs/record-tab-navigation";
import { mainObjectKey } from "@/features/tabs/tabs-storage";
import { setPreference } from "@/lib/preferences";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planWorkFixture } from "@/test/plan-work-fixture";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { useReplaced } from "@/lib/workspace-reads";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketWorkspaceView } from "./TicketWorkspaceView";
import { applyBoardScroll } from "./ticket-board-scroll";
import { useBulkEdit } from "./useBulkEdit";
import { useTicketWorkspace } from "./useTicketWorkspace";

// A Plan's list and header keep their state while the workspace changes shape
// (to the narrow layout) or is left and shown again.

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
beforeAll(async () => {
  await preloadAllLazyViews();
});
vi.mock("@tauri-apps/api/core", async () => ({
  invoke: (await import("@/test/ticket-row-fixtures")).withTicketRowFixtures(
    bridge.invoke,
  ),
}));

const plan = { id: "P-1", name: "Launch", archived: false, purpose: "" };
const ticket = {
  id: "1",
  reference: "T-KQ1",
  title: "First",
  body: "",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: plan.id,
  availability: "Ready",
  prerequisites: [],
  parent: null,
  children: [],
};
const counts = {
  total: 1,
  todo: 1,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};

/** The pane's own observers; many components watch their own sizes too. */
const observers: { report: (width: number) => void; target?: Element }[] = [];
const resize = (width: number) =>
  observers
    .filter((one) => one.target?.classList.contains("plan-workspace"))
    .forEach((one) => one.report(width));
let paneWidth = 1000;
const clientWidth = Object.getOwnPropertyDescriptor(
  HTMLElement.prototype,
  "clientWidth",
);
beforeEach(() => {
  // Design v4 opens a Plan's Details by default, which condenses the header's
  // view switch; these tests are about the page, so they start with it closed.
  for (const id of ["P-1", "P-2"])
    writeDetailsPreference(mainObjectKey("plan", id), false);
  Element.prototype.scrollIntoView = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => paneWidth,
  });
  vi.stubGlobal(
    "matchMedia",
    (query: string) =>
      ({
        matches: false,
        media: query,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }) as unknown as MediaQueryList,
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private entry: (typeof observers)[number];
      constructor(callback: ResizeObserverCallback) {
        this.entry = {
          report: (width) =>
            callback(
              [{ contentRect: { width } } as ResizeObserverEntry],
              this as unknown as ResizeObserver,
            ),
        };
        observers.push(this.entry);
      }
      observe(target: Element) {
        this.entry.target = target;
      }
      unobserve() {}
      disconnect() {}
    },
  );
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case "list_plans":
          return [plan];
        case "find_tickets_with_updates":
          return [{ ticket, latest_update: null }];
        case "show_ticket":
          return ticket;
        case "show_plan":
          return { plan, members: [ticket], documents: [], counts };
        default:
          return bridgeDefault(command, args);
      }
    },
  );
});
afterEach(() => {
  cleanup();
  if (clientWidth)
    Object.defineProperty(HTMLElement.prototype, "clientWidth", clientWidth);
  paneWidth = 1000;
  vi.unstubAllGlobals();
  localStorage.clear();
  observers.length = 0;
  bridge.invoke.mockReset();
});

function store(): PlaceStore {
  const kept = new Map<string, unknown>();
  return {
    recall: ((destination: string, key: string) =>
      kept.get(`${destination}/${key}`)) as PlaceStore["recall"],
    remember: (destination, key, value) =>
      void kept.set(`${destination}/${key}`, value),
    forget: (destination, key) => void kept.delete(`${destination}/${key}`),
  };
}

type Workspace = ReturnType<typeof useTicketWorkspace>;
const handle: {
  workspace?: Workspace;
  show?: (shown: boolean) => void;
  replaced?: () => Promise<void>;
} = {};
function Harness({ places }: { places: PlaceStore }) {
  const [shown, setShown] = useState(true);
  const replaced = useReplaced();
  const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
    places,
    active: shown,
  });
  useEffect(() => {
    handle.show = setShown;
    handle.replaced = replaced;
    handle.workspace = workspace;
  }, [workspace, replaced]);
  const bulk = useBulkEdit(() => workspace.refresh());
  return (
    <TicketWorkspaceView
      workspace={workspace}
      bulk={bulk}
      hidden={!shown}
      inboxTarget={null}
      onCreate={vi.fn()}
    />
  );
}
async function openPlan(places = store()) {
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => handle.workspace!.scope("all", "all", plan.id));
  act(() => handle.workspace!.setPlanView("tickets"));
}

test("a Plan's list comes back scrolled where it was left, when shown again with no new read", async () => {
  const places = store();
  places.remember("tickets", "all:all:P-1", {
    filters: {
      query: "",
      plan: plan.id,
      status: "",
      availability: "",
      tags: "",
      tagGroups: [],
      family: "",
      source: "all",
    },
    selected: null,
    expanded: false,
    scroll: 120,
    planView: "tickets",
  });
  await openPlan(places);
  await screen.findByRole("button", { name: /First/ });
  const rows = () => document.querySelector(".ticket-scroll") as HTMLElement;

  act(() => handle.show!(false));
  rows().scrollTop = 0;
  // Choosing the Plan again from the sidebar shows the workspace once more.
  act(() => {
    handle.show!(true);
    handle.workspace!.scope("all", "all", plan.id);
  });
  expect(rows().scrollTop).toBe(120);
});

test("a Plan header's unfinished rename survives the workspace folding to its narrow layout", async () => {
  await openPlan();
  await screen.findByRole("button", { name: /First/ });
  act(() => handle.workspace!.open("T-KQ1"));
  // With a ticket open beside the list, the header is the list pane's first row.
  await waitFor(() =>
    expect(document.querySelector(".ticket-list [data-slot=pane-header]")).toBe(
      document.querySelector("[data-slot=pane-header]"),
    ),
  );
  fireEvent.keyDown(document.body, { key: "F2" });
  const field = await screen.findByRole("textbox", { name: "Plan name" });
  fireEvent.change(field, { target: { value: "Launch, half typed" } });
  expect(document.querySelector(".ticket-list")?.contains(field)).toBe(true);

  act(() => {
    paneWidth = 700;
    resize(700);
  });
  await waitFor(() =>
    expect(
      document.querySelector(".ticket-workspace")?.hasAttribute("data-narrow"),
    ).toBe(true),
  );
  // In narrow mode the open ticket replaces the Plan, so the Plan header does
  // not stack above it; returning to the Plan brings the header back with the
  // unfinished rename intact.
  expect(screen.queryByRole("textbox", { name: "Plan name" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Back to Launch" }));
  const kept = (await screen.findByRole("textbox", {
    name: "Plan name",
  })) as HTMLInputElement;
  expect(document.querySelector(".ticket-list")?.contains(kept)).toBe(false);
  expect(kept.value).toBe("Launch, half typed");
});

const second = { ...plan, id: "P-2", name: "Ship" };
/** Two Plans, each answering for its own tickets. */
function twoPlans() {
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      // A real read takes a moment, which is what lets a loading list be seen.
      if (command === "find_tickets_with_updates")
        await new Promise((resolve) => setTimeout(resolve, 5));
      if (command === "list_plans") return [plan, second];
      if (command === "show_plan") {
        const id = (args as { id: string }).id;
        return {
          plan: id === second.id ? second : plan,
          members: [ticket],
          documents: [],
          counts,
        };
      }
      return base(command, args);
    },
  );
}

test("each Plan keeps its own List or Board choice", async () => {
  twoPlans();
  render(
    <TestReads>
      <Harness places={store()} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(2));
  const board = () =>
    screen.queryByRole("region", { name: "Ticket status board" });
  const choose = (view: string) =>
    fireEvent.click(screen.getByRole("radio", { name: view }));

  act(() => handle.workspace!.scope("all", "all", plan.id));
  choose("Board");
  await waitFor(() => expect(board()).not.toBeNull());
  act(() => handle.workspace!.scope("all", "all", second.id));
  choose("List");
  await screen.findByRole("button", { name: /First/ });
  expect(board()).toBeNull();

  // Back in the first Plan, the Board is as it was left, not the last choice made.
  act(() => handle.workspace!.scope("all", "all", plan.id));
  await waitFor(() => expect(board()).not.toBeNull());
});

test("a Plan's Overview beside an open ticket wears the compact header over its own pane", async () => {
  await openPlan();
  act(() => handle.workspace!.setPlanView("overview"));
  await screen.findByRole("radiogroup", { name: "Plan view" });
  act(() => handle.workspace!.open("T-KQ1"));
  const overview = () => document.querySelector(".plan-overview");
  await waitFor(() =>
    expect(
      overview()?.querySelector(
        ":scope > .plan-header [data-slot=pane-header]",
      ),
    ).not.toBeNull(),
  );
  expect(screen.queryByRole("radiogroup", { name: "Plan view" })).toBeNull();
  const views = within(overview() as HTMLElement).getByRole("button", {
    name: "Overview",
  });
  expect(views.getAttribute("aria-haspopup")).toBe("menu");
});

test("a Plan's Board, Overview and open ticket keep their scroll through a visit elsewhere", async () => {
  twoPlans();
  render(
    <TestReads>
      <Harness places={store()} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(2));
  // A scope's first load is not the person's scrolling: let it finish.
  const loaded = () =>
    act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 30));
    });
  // jsdom lays nothing out: scrolling is whatever a test sets.
  const scrolled = (selector: string, top: number, left = 0) => {
    const node = document.querySelector<HTMLElement>(selector)!;
    node.scrollTop = top;
    node.scrollLeft = left;
    fireEvent.scroll(node);
  };

  // Board: across, and a column's own.
  act(() => handle.workspace!.scope("all", "all", plan.id));
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  await screen.findByRole("region", { name: "Ticket status board" });
  await loaded();
  scrolled(".ticket-board", 0, 220);
  scrolled('[data-board-status="Todo"] .board-column-body', 90);

  // Overview.
  act(() => handle.workspace!.scope("all", "all", second.id));
  await screen.findByRole("radiogroup", { name: "Plan view" });
  await waitFor(() =>
    expect(document.querySelector(".plan-overview-column")).not.toBeNull(),
  );
  await loaded();
  scrolled(".plan-overview-scroll", 310);

  // The open ticket's reading position.
  act(() => handle.workspace!.open("T-KQ1"));
  await screen.findByRole("heading", { name: "T-KQ1" });
  await loaded();
  scrolled(".detail-scroll", 450);

  // Away to the first Plan and back.
  act(() => handle.workspace!.scope("all", "all", plan.id));
  await screen.findByRole("region", { name: "Ticket status board" });
  await loaded();
  expect(document.querySelector<HTMLElement>(".ticket-board")!.scrollLeft).toBe(
    220,
  );
  expect(
    document.querySelector<HTMLElement>(
      '[data-board-status="Todo"] .board-column-body',
    )!.scrollTop,
  ).toBe(90);

  act(() => handle.workspace!.scope("all", "all", second.id));
  await screen.findByRole("heading", { name: "T-KQ1" });
  await waitFor(() =>
    expect(
      document.querySelector<HTMLElement>(".detail-scroll")!.scrollTop,
    ).toBe(450),
  );
  act(() => handle.workspace!.setPlanView("overview"));
  await waitFor(() =>
    expect(
      document.querySelector<HTMLElement>(".plan-overview-scroll")!.scrollTop,
    ).toBe(310),
  );
});

test("a jump to a ticket on a page not yet loaded loads pages until its row is listed, then scrolls to it", async () => {
  const many = Array.from({ length: 120 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Row ${index + 1}`,
    plan_id: null,
  }));
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "find_tickets_with_updates") {
        const { filter } = args as {
          filter: { offset: number; limit: number };
        };
        return many
          .slice(filter.offset, filter.offset + filter.limit)
          .map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") return { ...counts, total: many.length };
      return base(command, args);
    },
  );
  const scrolled = vi.fn();
  Element.prototype.scrollIntoView = scrolled;
  render(
    <TestReads>
      <Harness places={store()} />
    </TestReads>,
  );
  await waitFor(() =>
    expect(
      document.querySelector('[data-ticket-reference="T-KQ1"]'),
    ).not.toBeNull(),
  );
  act(() => void handle.workspace!.jump("T-KQ120", false));
  const row = await waitFor(() => {
    const found = document.querySelector('[data-ticket-reference="T-KQ120"]');
    expect(found).not.toBeNull();
    return found;
  });
  await waitFor(() => expect(scrolled.mock.contexts).toContain(row));
  expect(handle.workspace!.reveal).toBeNull();

  // A ticket no page lists ends the search and clears the request.
  act(() => void handle.workspace!.jump("T-KQ999", false));
  await waitFor(() => expect(handle.workspace!.reveal).toBeNull());
});

test("applyBoardScroll resets columns omitted from the saved snapshot to zero", () => {
  const board = document.createElement("div");
  board.innerHTML = `
    <div data-board-status="Todo"><div class="board-column-body"></div></div>
    <div data-board-status="In progress"><div class="board-column-body"></div></div>
  `;
  const todo = board.querySelector<HTMLElement>(
    '[data-board-status="Todo"] .board-column-body',
  )!;
  const progress = board.querySelector<HTMLElement>(
    '[data-board-status="In progress"] .board-column-body',
  )!;
  todo.scrollTop = 140;
  progress.scrollTop = 80;

  applyBoardScroll(board, { left: 20, columns: { Todo: 50 } });
  expect(board.scrollLeft).toBe(20);
  expect(todo.scrollTop).toBe(50);
  expect(progress.scrollTop).toBe(0);
});

test("returning to a Plan Overview whose content is already loaded keeps its remembered scroll", async () => {
  const places = store();
  places.remember("tickets", "all:all:P-1", {
    filters: {
      query: "",
      plan: plan.id,
      status: "",
      availability: "",
      tags: "",
      tagGroups: [],
      family: "",
      source: "all",
    },
    selected: null,
    expanded: false,
    scroll: 0,
    planView: "overview",
    overview: 260,
  });
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => handle.workspace!.scope("all", "all", plan.id));
  await waitFor(() =>
    expect(document.querySelector(".plan-overview-scroll")).not.toBeNull(),
  );
  const overview = () =>
    document.querySelector<HTMLElement>(".plan-overview-scroll")!;
  await waitFor(() => expect(overview().scrollTop).toBe(260));

  // Hide and show the workspace again while the Overview stays loaded.
  act(() => handle.show!(false));
  overview().scrollTop = 0;
  act(() => {
    handle.show!(true);
    handle.workspace!.scope("all", "all", plan.id);
  });
  await waitFor(() => expect(overview().scrollTop).toBe(260));
  expect(places.recall("tickets", "all:all:P-1")?.overview).toBe(260);
});

test("a ticket scope keeps its loaded page count when left and restored", async () => {
  const many = Array.from({ length: 120 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Row ${index + 1}`,
    plan_id: null,
  }));
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "find_tickets_with_updates") {
        const { filter } = args as {
          filter: { offset: number; limit: number };
        };
        return many
          .slice(filter.offset, filter.offset + filter.limit)
          .map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") return { ...counts, total: many.length };
      return base(command, args);
    },
  );
  const places = store();
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() =>
    expect(handle.workspace?.tickets.length).toBeGreaterThanOrEqual(50),
  );
  act(() => handle.workspace!.showMore());
  await waitFor(() => expect(handle.workspace?.tickets.length).toBe(100));
  expect(places.recall("tickets", "all:all:")?.pages).toBe(2);

  // Switch to Trash and wait for its rows to replace the 100 All tickets rows.
  act(() => handle.workspace!.scope("trash"));
  await waitFor(() => {
    expect(handle.workspace?.trash).toBe(true);
    expect(handle.workspace?.tickets.length).toBe(0);
  });
  bridge.invoke.mockClear();
  act(() => handle.workspace!.scope("all"));
  await waitFor(() => {
    expect(handle.workspace?.pages).toBe(2);
    expect(handle.workspace?.tickets.length).toBe(100);
  });
  await act(async () => signal.change());
  await waitFor(() => {
    expect(bridge.invoke).toHaveBeenCalledWith(
      "find_tickets_with_updates",
      expect.objectContaining({
        filter: expect.objectContaining({ offset: 50 }),
      }),
    );
    expect(handle.workspace?.tickets.length).toBe(100);
  });
});

test("pending jump filter checks do not overwrite newer filter edits, another selection, or a later jump's reveal", async () => {
  const tickets = [
    { ...ticket, id: "1", reference: "T-KQ1", title: "First", plan_id: null },
    { ...ticket, id: "2", reference: "T-KQ2", title: "Second", plan_id: null },
  ];
  const pendingMeta: Array<() => void> = [];
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_ticket") {
        const ref = (args as { reference: string }).reference;
        return tickets.find((item) => item.reference === ref) ?? ticket;
      }
      if (command === "find_tickets_with_updates") {
        if (args?.projection === "metadata") {
          await new Promise<void>((resolve) => pendingMeta.push(resolve));
          return { items: [], omitted: false };
        }
        return tickets.map((item) => ({ ticket: item, latest_update: null }));
      }
      return base(command, args);
    },
  );
  const places = store();
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.tickets.length).toBe(2));
  act(() => handle.workspace!.setStatus("Done"));
  await waitFor(() => expect(handle.workspace?.status).toBe("Done"));

  // Start a jump to T-KQ1, then change status to "In progress" while checks wait.
  act(() => void handle.workspace!.jump("T-KQ1", false));
  await waitFor(() => expect(pendingMeta.length).toBe(1));
  act(() => handle.workspace!.setStatus("In progress"));
  act(() => pendingMeta.shift()!());
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
  expect(handle.workspace?.status).toBe("In progress");

  // Start a jump to T-KQ1, then select T-KQ2 while checks wait: filters stay untouched.
  act(() => void handle.workspace!.jump("T-KQ1", false));
  await waitFor(() => expect(pendingMeta.length).toBe(1));
  act(() => handle.workspace!.setSelected("T-KQ2"));
  act(() => pendingMeta.shift()!());
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
  expect(handle.workspace?.status).toBe("In progress");
  expect(handle.workspace?.selected).toBe("T-KQ2");
});

test("when a later jump's filter check finishes before an earlier one, the earlier check finishing resumes paging to reveal the later ticket", async () => {
  const many = Array.from({ length: 120 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Row ${index + 1}`,
    plan_id: null,
  }));
  const pending = new Map<string, () => void>();
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_ticket") {
        const ref = (args as { reference: string }).reference;
        return many.find((item) => item.reference === ref) ?? ticket;
      }
      if (command === "find_tickets_with_updates") {
        if (args?.projection === "metadata") {
          const ids = args.ids as string[];
          await new Promise<void>((resolve) => pending.set(ids[0]!, resolve));
          // Neither jump's ticket is hidden by the status filter.
          const found = many.find((item) => item.id === ids[0]);
          return { items: found ? [found] : [], omitted: false };
        }
        const { filter } = args as {
          filter: { offset: number; limit: number };
        };
        return many
          .slice(filter.offset, filter.offset + filter.limit)
          .map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") return { ...counts, total: many.length };
      return base(command, args);
    },
  );
  render(
    <TestReads>
      <Harness places={store()} />
    </TestReads>,
  );
  await waitFor(() =>
    expect(handle.workspace?.tickets.length).toBeGreaterThanOrEqual(50),
  );
  act(() => handle.workspace!.setStatus("Todo"));
  await waitFor(() => expect(handle.workspace?.status).toBe("Todo"));

  // Jump 1 (id "10") starts, then Jump 2 (id "120", on page 3) starts.
  act(() => void handle.workspace!.jump("T-KQ10", false));
  await waitFor(() => expect(pending.has("10")).toBe(true));
  act(() => void handle.workspace!.jump("T-KQ120", false));
  await waitFor(() => expect(pending.has("120")).toBe(true));

  // Jump 2's check finishes FIRST while Jump 1's check is still pending.
  act(() => pending.get("120")!());
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 15));
  });

  // Jump 1's stale check finishes LAST: paging must resume to reveal T-KQ120.
  act(() => pending.get("10")!());
  await waitFor(() =>
    expect(
      document.querySelector('[data-ticket-reference="T-KQ120"]'),
    ).not.toBeNull(),
  );
  await waitFor(() => expect(handle.workspace!.reveal).toBeNull());
});

test("Plan Flow keeps its selected card and scroll across switching Plans without opening a ticket", async () => {
  const planB = { id: "P-2", name: "Beta", archived: false, purpose: "" };
  const flowTicket = { ...ticket, reference: "T-KQ1", title: "Ready step" };
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "list_plans") return [plan, planB];
      if (command === "show_plan") {
        const id = (args as { id: string }).id;
        return {
          plan: id === planB.id ? planB : plan,
          members: id === planB.id ? [] : [flowTicket],
          documents: [],
          counts,
        };
      }
      if (command === "plan_flow") {
        const id = (args as { id: string }).id;
        return {
          omitted: false,
          members: id === planB.id ? [] : [flowTicket],
          work: {
            lanes: id === planB.id ? [[], [], []] : [["T-KQ1"], [], []],
            edges: [],
            undrawn: 0,
            tickets:
              id === planB.id
                ? {}
                : { "T-KQ1": { waits_on: [], blocks: [], cycle: false } },
          },
        };
      }
      return base(command, args);
    },
  );
  const places = store();
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(2));
  act(() => {
    handle.workspace!.scope("all", "all", plan.id);
    handle.workspace!.setPlanView("dependencies");
  });
  const card = await screen.findByRole("button", { name: /^T-KQ1 Ready step/ });
  fireEvent.click(card);
  expect(card.getAttribute("aria-pressed")).toBe("true");
  expect(handle.workspace?.selected).toBeNull();

  const scroller = document.querySelector<HTMLElement>(".plan-map-scroll")!;
  scroller.scrollTop = 185;
  fireEvent.scroll(scroller);
  expect(places.recall("tickets", `all:all:${plan.id}`)?.flow).toEqual({
    selected: "T-KQ1",
    scroll: 185,
  });

  // Switch to Plan B, then return to Plan A: Flow card and scroll come back,
  // and no ticket opens.
  act(() => handle.workspace!.scope("all", "all", planB.id));
  await waitFor(() => expect(handle.workspace?.navigation.plan).toBe(planB.id));
  act(() => handle.workspace!.scope("all", "all", plan.id));
  const restoredCard = await screen.findByRole("button", {
    name: /^T-KQ1 Ready step/,
  });
  await waitFor(() => {
    expect(restoredCard.getAttribute("aria-pressed")).toBe("true");
    expect(
      document.querySelector<HTMLElement>(".plan-map-scroll")!.scrollTop,
    ).toBe(185);
  });
  expect(handle.workspace?.selected).toBeNull();
});

test("palette jump while All tickets uses Board pages the target column and scrolls the card into view", async () => {
  const many = Array.from({ length: 80 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Todo card ${index + 1}`,
    status: "Todo",
    plan_id: null,
  }));
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_ticket") {
        const ref = (args as { reference: string }).reference;
        return many.find((item) => item.reference === ref) ?? many[0]!;
      }
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as {
          filter: { status?: string | null; offset?: number; limit?: number };
        };
        const matching = filter.status
          ? many.filter((item) => item.status === filter.status)
          : many;
        const slice = matching.slice(
          filter.offset ?? 0,
          (filter.offset ?? 0) + (filter.limit ?? 50),
        );
        return command === "find_tickets"
          ? slice
          : slice.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as { filter?: { status?: string | null } };
        const count =
          !filter?.status || filter.status === "Todo" ? many.length : 0;
        return { ...counts, total: count, todo: count };
      }
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "board");
  try {
    render(
      <TestReads>
        <Harness places={store()} />
      </TestReads>,
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ1"]'),
      ).not.toBeNull(),
    );
    expect(
      document.querySelector('[data-board-reference="T-KQ75"]'),
    ).toBeNull();

    const scrollSpy = vi.mocked(Element.prototype.scrollIntoView);
    scrollSpy.mockClear();

    act(() => void handle.workspace!.jump("T-KQ75", false));
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ75"]'),
      ).not.toBeNull(),
    );
    await waitFor(() => expect(handle.workspace!.reveal).toBeNull());
    const card = document.querySelector('[data-board-reference="T-KQ75"]');
    expect(scrollSpy.mock.contexts).toContain(card);
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("Board scope restores its loaded column extent before applying saved scroll offsets", async () => {
  const many = Array.from({ length: 120 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Todo card ${index + 1}`,
    status: "Todo",
    plan_id: null,
  }));
  const base = bridge.invoke.getMockImplementation()!;
  let holdSecondPage = false;
  let secondPageRequested = false;
  let releaseSecondPage: (() => void) | null = null;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as {
          filter: {
            status?: string | null;
            availability?: string | null;
            offset?: number;
            limit?: number;
          };
        };
        const pool = filter.availability === "Ready" ? [] : many;
        const matching = filter.status
          ? pool.filter((item) => item.status === filter.status)
          : pool;
        if (
          holdSecondPage &&
          filter.status === "Todo" &&
          (filter.offset ?? 0) === 50
        ) {
          secondPageRequested = true;
          await new Promise<void>((resolve) => {
            releaseSecondPage = resolve;
          });
        }
        const slice = matching.slice(
          filter.offset ?? 0,
          (filter.offset ?? 0) + (filter.limit ?? 50),
        );
        return command === "find_tickets"
          ? slice
          : slice.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as {
          filter?: { status?: string | null; availability?: string | null };
        };
        const poolCount = filter?.availability === "Ready" ? 0 : many.length;
        const count =
          !filter?.status || filter.status === "Todo" ? poolCount : 0;
        return { ...counts, total: count, todo: count };
      }
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "board");
  try {
    const places = store();
    render(
      <TestReads>
        <Harness places={places} />
      </TestReads>,
    );
    await waitFor(() =>
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.tickets.length,
      ).toBe(50),
    );
    await act(async () => {
      await handle.workspace!.board.loadMore("Todo");
    });
    await waitFor(() =>
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.tickets.length,
      ).toBe(100),
    );
    await waitFor(() =>
      expect(places.recall("tickets", "all:all:")?.board?.limits).toEqual({
        Todo: 100,
      }),
    );

    const todoBody = document.querySelector<HTMLElement>(
      '[data-board-status="Todo"] .board-column-body',
    )!;
    todoBody.scrollTop = 640;
    fireEvent.scroll(todoBody);
    expect(places.recall("tickets", "all:all:")?.board).toEqual({
      left: 0,
      columns: { Todo: 640 },
      limits: { Todo: 100 },
    });

    // Switch to another Board scope (Ready), verify warm cache return, then reset
    // cold cache while away so returning to All tickets restores both pages before 640.
    act(() => handle.workspace!.scope("ready"));
    await waitFor(() =>
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.tickets.length,
      ).toBe(0),
    );
    await act(async () => {
      await handle.replaced!();
    });
    const writes: number[] = [];
    let currentTop = 0;
    Object.defineProperty(todoBody, "scrollTop", {
      configurable: true,
      get: () => currentTop,
      set: (value: number) => {
        writes.push(value);
        currentTop = value;
      },
    });
    holdSecondPage = true;
    act(() => handle.workspace!.scope("all"));
    await waitFor(() => expect(secondPageRequested).toBe(true));
    expect(writes).not.toContain(640);
    expect(
      handle.workspace?.board.columns.find((c) => c.status === "Todo")?.tickets
        .length,
    ).toBeLessThan(100);

    act(() => releaseSecondPage?.());
    await waitFor(() => {
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.tickets.length,
      ).toBe(100);
      expect(todoBody.scrollTop).toBe(640);
    });
    expect(writes).toContain(640);
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("narrow Board jump defers scrolling until the board becomes visible again", async () => {
  const many = Array.from({ length: 80 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Narrow card ${index + 1}`,
    status: "Todo",
    plan_id: null,
  }));
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_ticket")
        return (
          many.find((item) => item.reference === args?.reference) ?? ticket
        );
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as {
          filter: { status?: string | null; offset?: number; limit?: number };
        };
        const matching = filter.status
          ? many.filter((item) => item.status === filter.status)
          : many;
        const slice = matching.slice(
          filter.offset ?? 0,
          (filter.offset ?? 0) + (filter.limit ?? 50),
        );
        return command === "find_tickets"
          ? slice
          : slice.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as { filter?: { status?: string | null } };
        const count =
          !filter?.status || filter.status === "Todo" ? many.length : 0;
        return { ...counts, total: count, todo: count };
      }
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "board");
  try {
    render(
      <TestReads>
        <Harness places={store()} />
      </TestReads>,
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ1"]'),
      ).not.toBeNull(),
    );
    act(() => resize(480));
    const scrollSpy = vi.mocked(Element.prototype.scrollIntoView);
    scrollSpy.mockClear();

    act(() => void handle.workspace!.jump("T-KQ75", false));
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ75"]'),
      ).not.toBeNull(),
    );
    // While the stacked detail hides the board, reveal stays pending and does not scroll.
    expect(handle.workspace!.reveal).toBe("T-KQ75");
    const card = document.querySelector('[data-board-reference="T-KQ75"]');
    expect(scrollSpy.mock.contexts).not.toContain(card);

    // Closing the ticket reveals the board and scrolls the target card into view.
    act(() => handle.workspace!.setSelected(null));
    await waitFor(() => expect(handle.workspace!.reveal).toBeNull());
    expect(scrollSpy.mock.contexts).toContain(card);
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("Board keeps a folded column's saved scroll offset across scrolls and restores it on unfold", async () => {
  const canceled = {
    ...ticket,
    id: "c1",
    reference: "T-KQ9",
    title: "Canceled card",
    status: "Canceled",
    plan_id: null,
  };
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as { filter: { status?: string | null } };
        const pool = [ticket, canceled];
        const matching = filter.status
          ? pool.filter((item) => item.status === filter.status)
          : pool;
        return command === "find_tickets"
          ? matching
          : matching.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as { filter?: { status?: string | null } };
        const todo = !filter?.status || filter.status === "Todo" ? 1 : 0;
        const canceled =
          !filter?.status || filter.status === "Canceled" ? 1 : 0;
        return { ...counts, total: todo + canceled, todo, canceled };
      }
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "board");
  try {
    const places = store();
    render(
      <TestReads>
        <Harness places={places} />
      </TestReads>,
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ1"]'),
      ).not.toBeNull(),
    );
    // Unfold Canceled, scroll it to 310, then switch to List and back to Board
    // so Board remounts with Canceled folded again.
    fireEvent.click(screen.getByRole("button", { name: /^Show Canceled/i }));
    const initialCanceledBody = await waitFor(() => {
      const body = document.querySelector<HTMLElement>(
        '[data-board-status="Canceled"] .board-column-body',
      );
      expect(body).not.toBeNull();
      return body!;
    });
    initialCanceledBody.scrollTop = 310;
    fireEvent.scroll(initialCanceledBody);
    expect(places.recall("tickets", "all:all:")?.board?.columns).toEqual({
      Canceled: 310,
    });

    act(() => setPreference("ticketLayout", "list"));
    await waitFor(() =>
      expect(document.querySelector(".ticket-board")).toBeNull(),
    );
    act(() => setPreference("ticketLayout", "board"));
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ1"]'),
      ).not.toBeNull(),
    );
    // Canceled is folded on remount; scrolling Todo must preserve Canceled's saved offset.
    expect(
      document.querySelector(
        '[data-board-status="Canceled"] .board-column-body',
      ),
    ).toBeNull();
    const todoBody = document.querySelector<HTMLElement>(
      '[data-board-status="Todo"] .board-column-body',
    )!;
    todoBody.scrollTop = 120;
    fireEvent.scroll(todoBody);
    expect(places.recall("tickets", "all:all:")?.board?.columns).toEqual({
      Todo: 120,
      Canceled: 310,
    });

    // Unfolding Canceled restores its saved offset.
    fireEvent.click(screen.getByRole("button", { name: /^Show Canceled/i }));
    await waitFor(() =>
      expect(
        document.querySelector<HTMLElement>(
          '[data-board-status="Canceled"] .board-column-body',
        )?.scrollTop,
      ).toBe(310),
    );
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("Board keeps saved column extent and delays scroll restore when a column read fails until Retry succeeds", async () => {
  const many = Array.from({ length: 120 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Retry card ${index + 1}`,
    status: "Todo",
    plan_id: null,
  }));
  let failTodoPage2 = false;
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as {
          filter: {
            status?: string | null;
            availability?: string | null;
            offset?: number;
            limit?: number;
          };
        };
        if (
          failTodoPage2 &&
          filter.status === "Todo" &&
          (filter.offset ?? 0) === 50
        )
          throw { code: "failed", message: "transient error" };
        const pool = filter.availability === "Ready" ? [] : many;
        const matching = filter.status
          ? pool.filter((item) => item.status === filter.status)
          : pool;
        const slice = matching.slice(
          filter.offset ?? 0,
          (filter.offset ?? 0) + (filter.limit ?? 50),
        );
        return command === "find_tickets"
          ? slice
          : slice.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as {
          filter?: { status?: string | null; availability?: string | null };
        };
        const poolCount = filter?.availability === "Ready" ? 0 : many.length;
        const count =
          !filter?.status || filter.status === "Todo" ? poolCount : 0;
        return { ...counts, total: count, todo: count };
      }
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "board");
  try {
    const places = store();
    render(
      <TestReads>
        <Harness places={places} />
      </TestReads>,
    );
    await waitFor(() =>
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.tickets.length,
      ).toBe(50),
    );
    await act(async () => {
      await handle.workspace!.board.loadMore("Todo");
    });
    const todoBody = document.querySelector<HTMLElement>(
      '[data-board-status="Todo"] .board-column-body',
    )!;
    todoBody.scrollTop = 640;
    fireEvent.scroll(todoBody);

    act(() => handle.workspace!.scope("ready"));
    await waitFor(() =>
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.tickets.length,
      ).toBe(0),
    );
    await act(async () => {
      await handle.replaced!();
    });
    todoBody.scrollTop = 0;
    failTodoPage2 = true;
    act(() => handle.workspace!.scope("all"));
    await screen.findByText(/Couldn’t load Todo\./i);
    // Saved limit stays 100 and scroll offset is not prematurely applied to the failed column.
    expect(places.recall("tickets", "all:all:")?.board?.limits).toEqual({
      Todo: 100,
    });
    expect(todoBody.scrollTop).toBe(0);

    // Retry fetches all 100 cards and restores 640 once loaded.
    failTodoPage2 = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.tickets.length,
      ).toBe(100);
      expect(todoBody.scrollTop).toBe(640);
    });
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("Board jump re-checks status when jumping to the same ticket after it moved columns", async () => {
  const todos = Array.from({ length: 80 }, (_, index) => ({
    ...ticket,
    id: `t-${index + 1}`,
    reference: `T-KQ${index + 1}`,
    title: `Todo ${index + 1}`,
    status: "Todo",
    plan_id: null,
  }));
  const inProgress = Array.from({ length: 80 }, (_, index) => ({
    ...ticket,
    id: `p-${index + 1}`,
    reference: `T-IP${index + 1}`,
    title: `Progress ${index + 1}`,
    status: "In progress",
    plan_id: null,
  }));
  let moved = false;
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      const target = {
        ...todos[74]!,
        status: moved ? "In progress" : "Todo",
      };
      if (command === "show_ticket")
        return args?.reference === "T-KQ75" ? target : ticket;
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as {
          filter: { status?: string | null; offset?: number; limit?: number };
        };
        const pool =
          filter.status === "Todo"
            ? moved
              ? todos.filter((item) => item.reference !== "T-KQ75")
              : todos
            : filter.status === "In progress"
              ? moved
                ? [...inProgress, target]
                : inProgress
              : [];
        const slice = pool.slice(
          filter.offset ?? 0,
          (filter.offset ?? 0) + (filter.limit ?? 50),
        );
        return command === "find_tickets"
          ? slice
          : slice.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as { filter?: { status?: string | null } };
        const todo =
          !filter?.status || filter.status === "Todo" ? (moved ? 79 : 80) : 0;
        const inProgressCount =
          !filter?.status || filter.status === "In progress"
            ? moved
              ? 81
              : 80
            : 0;
        return {
          ...counts,
          total: todo + inProgressCount,
          todo,
          in_progress: inProgressCount,
        };
      }
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "board");
  try {
    render(
      <TestReads>
        <Harness places={store()} />
      </TestReads>,
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ1"]'),
      ).not.toBeNull(),
    );
    act(() => void handle.workspace!.jump("T-KQ75", false));
    await waitFor(() =>
      expect(
        document.querySelector(
          '[data-board-status="Todo"] [data-board-reference="T-KQ75"]',
        ),
      ).not.toBeNull(),
    );
    await waitFor(() => expect(handle.workspace!.reveal).toBeNull());

    // Move T-KQ75 to an unloaded slot in In progress, refresh, and jump to T-KQ75 again.
    moved = true;
    await act(async () => {
      await handle.workspace!.board.refresh();
    });
    expect(
      document.querySelector('[data-board-reference="T-KQ75"]'),
    ).toBeNull();
    act(() => void handle.workspace!.jump("T-KQ75", false));
    await waitFor(() =>
      expect(
        document.querySelector(
          '[data-board-status="In progress"] [data-board-reference="T-KQ75"]',
        ),
      ).not.toBeNull(),
    );
    await waitFor(() => expect(handle.workspace!.reveal).toBeNull());
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("switching to Plan Flow highlights the open ticket and Escape closes it from the Flow pane unless hidden", async () => {
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "plan_flow")
        return {
          omitted: false,
          members: [ticket],
          work: {
            lanes: [["T-KQ1"], [], []],
            edges: [],
            undrawn: 0,
            tickets: { "T-KQ1": { waits_on: [], blocks: [], cycle: false } },
          },
        };
      return base(command, args);
    },
  );
  const places = store();
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => {
    handle.workspace!.scope("all", "all", plan.id);
    handle.workspace!.setSelected("T-KQ1");
    handle.workspace!.setPlanView("dependencies");
  });
  const card = await screen.findByRole("button", { name: /First/ });
  expect(card.getAttribute("aria-pressed")).toBe("true");
  expect(handle.workspace?.selected).toBe("T-KQ1");

  // While the workspace is hidden, Escape does not close the ticket behind it.
  act(() => handle.show!(false));
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(handle.workspace?.selected).toBe("T-KQ1");

  // Visible again: Escape from the Flow pane (outside #detail) closes the ticket.
  act(() => handle.show!(true));
  fireEvent.keyDown(card, { key: "Escape" });
  await waitFor(() => expect(handle.workspace?.selected).toBeNull());
  expect(card.getAttribute("aria-pressed")).toBe("true");
  // Closing gives the keyboard back to its card.
  expect(document.activeElement).toBe(card);
});

test("narrow Plan view switch after returning from a ticket stays on the chosen view instead of reopening the ticket", async () => {
  paneWidth = 480;
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "plan_flow")
        return {
          omitted: false,
          members: [ticket],
          work: {
            lanes: [["T-KQ1"], [], []],
            edges: [],
            undrawn: 0,
            tickets: { "T-KQ1": { waits_on: [], blocks: [], cycle: false } },
          },
        };
      return base(command, args);
    },
  );
  const places = store();
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => {
    resize(480);
    handle.workspace!.scope("all", "all", plan.id);
    handle.workspace!.setSelected("T-KQ1");
  });
  const workspace = () =>
    document.querySelector<HTMLElement>(".ticket-workspace")!;
  await waitFor(() => {
    expect(workspace().hasAttribute("data-narrow")).toBe(true);
    expect(workspace().classList.contains("narrow-detail")).toBe(true);
  });

  // Return to Plan Overview: the ticket stays remembered but no longer covers the Plan.
  fireEvent.click(screen.getByRole("button", { name: "Back to Launch" }));
  await waitFor(() =>
    expect(workspace().classList.contains("narrow-detail")).toBe(false),
  );

  // Switching to Flow in narrow mode must show Flow, not jump back to the old ticket.
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  await screen.findByRole("region", { name: "Plan Flow" });
  expect(workspace().classList.contains("narrow-detail")).toBe(false);
});

test("narrow List jump defers scrolling until the list becomes visible again", async () => {
  const many = Array.from({ length: 10 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `List row ${index + 1}`,
    status: "Todo",
    plan_id: null,
  }));
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_ticket")
        return (
          many.find((item) => item.reference === args?.reference) ?? ticket
        );
      if (command === "find_tickets" || command === "find_tickets_with_updates")
        return command === "find_tickets"
          ? many
          : many.map((item) => ({ ticket: item, latest_update: null }));
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "list");
  render(
    <TestReads>
      <Harness places={store()} />
    </TestReads>,
  );
  await screen.findByText("List row 9");
  act(() => resize(480));
  const scrollSpy = vi.mocked(Element.prototype.scrollIntoView);
  scrollSpy.mockClear();

  act(() => void handle.workspace!.jump("T-KQ9", false));
  await waitFor(() => expect(handle.workspace!.selected).toBe("T-KQ9"));
  expect(handle.workspace!.reveal).toBe("T-KQ9");
  expect(scrollSpy).not.toHaveBeenCalled();

  act(() => handle.workspace!.setSelected(null));
  await waitFor(() => expect(handle.workspace!.reveal).toBeNull());
  expect(scrollSpy).toHaveBeenCalled();
});

test("Board keeps user scroll made during Retry of a populated column", async () => {
  const many = Array.from({ length: 10 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Todo ${index + 1}`,
    status: "Todo",
    plan_id: null,
  }));
  let holdRefresh = false;
  let releaseRefresh: (() => void) | null = null;
  let refreshStarted = false;
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as { filter: { status?: string | null } };
        if (holdRefresh && filter.status === "Todo") {
          refreshStarted = true;
          await new Promise<void>((resolve) => {
            releaseRefresh = resolve;
          });
        }
        const matching = !filter.status || filter.status === "Todo" ? many : [];
        return command === "find_tickets"
          ? matching
          : matching.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as { filter?: { status?: string | null } };
        const count =
          !filter?.status || filter.status === "Todo" ? many.length : 0;
        return { ...counts, total: count, todo: count };
      }
      return base(command, args);
    },
  );
  setPreference("ticketLayout", "board");
  try {
    const places = store();
    render(
      <TestReads>
        <Harness places={places} />
      </TestReads>,
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-board-reference="T-KQ1"]'),
      ).not.toBeNull(),
    );
    const todoBody = document.querySelector<HTMLElement>(
      '[data-board-status="Todo"] .board-column-body',
    )!;
    todoBody.scrollTop = 640;
    fireEvent.scroll(todoBody);
    expect(places.recall("tickets", "all:all:")?.board?.columns.Todo).toBe(640);

    // Start refresh while Todo remains populated; user scrolls to 800 mid-refresh.
    holdRefresh = true;
    act(() => void handle.workspace!.refresh());
    await waitFor(() => expect(refreshStarted).toBe(true));
    todoBody.scrollTop = 800;
    fireEvent.scroll(todoBody);
    expect(places.recall("tickets", "all:all:")?.board?.columns.Todo).toBe(800);

    act(() => releaseRefresh?.());
    await waitFor(() =>
      expect(
        handle.workspace?.board.columns.find((c) => c.status === "Todo")
          ?.loading,
      ).toBe(false),
    );
    expect(todoBody.scrollTop).toBe(800);
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("returning to a Plan on Flow restores its Board scroll when switching to Board", async () => {
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "plan_flow")
        return {
          omitted: false,
          members: [ticket],
          work: {
            lanes: [["T-KQ1"], [], []],
            edges: [],
            undrawn: 0,
            tickets: { "T-KQ1": { waits_on: [], blocks: [], cycle: false } },
          },
        };
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const { filter } = args as { filter: { status?: string | null } };
        const matching =
          !filter.status || filter.status === "Todo" ? [ticket] : [];
        return command === "find_tickets"
          ? matching
          : matching.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const { filter } = args as { filter?: { status?: string | null } };
        const count = !filter?.status || filter.status === "Todo" ? 1 : 0;
        return { ...counts, total: count, todo: count };
      }
      return base(command, args);
    },
  );
  const places = store();
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => handle.workspace!.scope("all", "all", plan.id));
  fireEvent.click(await screen.findByRole("radio", { name: "Board" }));
  await waitFor(() =>
    expect(
      document.querySelector('[data-board-reference="T-KQ1"]'),
    ).not.toBeNull(),
  );
  const todoBody = document.querySelector<HTMLElement>(
    '[data-board-status="Todo"] .board-column-body',
  )!;
  todoBody.scrollTop = 640;
  fireEvent.scroll(todoBody);

  // Switch to Flow, leave the Plan, then return to the Plan (which opens on Flow).
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  await screen.findByRole("region", { name: "Plan Flow" });
  act(() => handle.workspace!.scope("all"));
  await waitFor(() => expect(handle.workspace?.navigation.plan).toBe(""));
  act(() => handle.workspace!.scope("all", "all", plan.id));
  await screen.findByRole("region", { name: "Plan Flow" });
  // Wait for Board columns behind Flow to settle, and reset hidden scrollTop to 0 (simulating browser).
  await waitFor(() =>
    expect(
      handle.workspace?.board.columns.some((column) => column.loading),
    ).toBe(false),
  );
  const hiddenTodoBody = document.querySelector<HTMLElement>(
    '[data-board-status="Todo"] .board-column-body',
  )!;
  hiddenTodoBody.scrollTop = 0;

  // Switching from Flow to Board must restore 640 even though no new read runs.
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  await waitFor(() =>
    expect(
      document.querySelector<HTMLElement>(
        '[data-board-status="Todo"] .board-column-body',
      )?.scrollTop,
    ).toBe(640),
  );
});

/** The Plan answers with its Overview's work, so the rail has ticket rows. */
function withWork() {
  const base = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) =>
      command === "show_plan"
        ? {
            plan,
            members: [ticket],
            documents: [],
            counts,
            work: planWorkFixture([ticket]),
          }
        : base(command, args),
  );
}

test("a Plan's Overview is one column with a Plan | Tickets switch, and the rail alone beside an open ticket", async () => {
  withWork();
  await openPlan();
  act(() => handle.workspace!.setPlanView("overview"));
  const rail = await screen.findByRole("complementary", {
    name: "Plan tickets",
  });
  // The record is not on show yet: it is built right after the tickets.
  const column = await screen.findByTestId("plan-record-column");
  expect(rail.contains(column)).toBe(false);
  expect(
    document.querySelector(".plan-overview")?.getAttribute("data-layout"),
  ).toBe("single");
  // Plan updates and files belong to the column; the rail lists tickets only.
  expect(within(rail).queryByRole("heading", { name: "Files" })).toBeNull();

  fireEvent.click(
    (await within(rail).findAllByRole("button", { name: /First/ }))[0]!,
  );
  await waitFor(() =>
    expect(screen.queryByTestId("plan-record-column")).toBeNull(),
  );
  expect(
    document.querySelector(".plan-overview")?.getAttribute("data-layout"),
  ).toBe("navigator");
  expect(
    within(document.querySelector<HTMLElement>(".plan-overview")!).getByRole(
      "complementary",
      { name: "Plan tickets" },
    ),
  ).toBeTruthy();
});

test("a narrow Overview switches between Plan and Tickets, and an opened ticket wears its way back", async () => {
  paneWidth = 480;
  withWork();
  render(
    <TestReads>
      <Harness places={store()} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => {
    resize(480);
    handle.workspace!.scope("all", "all", plan.id);
    handle.workspace!.setPlanView("overview");
  });
  const tickets = await screen.findByRole("radio", { name: /^Tickets/ });
  expect(screen.getByRole("radio", { name: /^Plan$/ })).toBeTruthy();
  fireEvent.click(tickets);
  const rail = document.querySelector<HTMLElement>(".plan-overview-rail")!;
  await waitFor(() => expect(rail.hasAttribute("hidden")).toBe(false));
  fireEvent.click(
    (await within(rail).findAllByRole("button", { name: /First/ }))[0]!,
  );
  const back = await screen.findByRole("button", { name: "Back to Launch" });
  fireEvent.click(back);
  await screen.findByRole("radio", { name: /^Tickets/ });
  expect(document.querySelector(".plan-overview")).not.toBeNull();
});
