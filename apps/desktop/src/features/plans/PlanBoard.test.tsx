// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import { preloadAllLazyViews } from "@/app/lazy-view";
import type { FindFilter, Ticket } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { clearWorkspaceFailure } from "@/lib/workspace-state";
import { deferred } from "@/lib/workspace-reads/test-support";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { chooseFilter } from "@/test/filters";
import { planFlowFixture } from "@/test/plan-work-fixture";
import { compactFixture } from "@/test/ticket-row-fixtures";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
beforeAll(async () => {
  await preloadAllLazyViews();
});
vi.mock("@tauri-apps/api/core", () => ({
  invoke: bridge.invoke,
}));
vi.mock("@uiw/react-codemirror", () => ({ default: () => null }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Object.defineProperty(window, "matchMedia", {
  value: () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }),
});
Element.prototype.scrollIntoView = () => {};

function ticket(id: number, status = "Todo", plan = "launch"): Ticket {
  return {
    id: String(id),
    reference: `T-KQ${id}`,
    title: `Ticket ${id}`,
    body: "",
    status,
    trashed: false,
    tags: [],
    project_id: id % 2 ? "alpha" : "beta",
    plan_id: plan,
    availability: status === "Todo" ? "Ready" : null,
    parent: null,
    children: [],
    prerequisites: [],
  };
}
let saved: Ticket[];
let plans: Plan[];
let change: number;
type BoardPage = {
  rows: ReturnType<typeof compactFixture>[];
  next_offset: number | null;
};
let readBoardOverride:
  ((filter: FindFilter) => Promise<BoardPage> | null) | null;
function matching(filter: FindFilter) {
  return saved.filter(
    (item) =>
      !item.trashed &&
      (!filter.plan || item.plan_id === filter.plan) &&
      (!filter.status || item.status === filter.status) &&
      (!filter.query || item.title.includes(filter.query)) &&
      (!filter.project || item.project_id === filter.project) &&
      (!filter.project_statuses?.length ||
        filter.project_statuses.includes(item.project_status?.id ?? "")) &&
      (!filter.unlinked || item.project_id === null) &&
      (!filter.availability || item.availability === filter.availability) &&
      (!filter.family || item.parent?.reference === filter.family) &&
      filter.tags.every((tag) => item.tags.includes(tag)),
  );
}
function counts(items: Ticket[]) {
  return {
    total: items.length,
    todo: items.filter((item) => item.status === "Todo").length,
    in_progress: items.filter((item) => item.status === "In progress").length,
    in_review: items.filter((item) => item.status === "In review").length,
    done: items.filter((item) => item.status === "Done").length,
    canceled: items.filter((item) => item.status === "Canceled").length,
    duplicate: items.filter((item) => item.status === "Duplicate").length,
  };
}
beforeEach(() => {
  vi.useFakeTimers();
  saved = [ticket(1), ticket(2, "Done"), ticket(3, "In review", "beta-plan")];
  plans = [
    {
      id: "launch",
      name: "Launch",
      archived: false,
      purpose: "Ship across projects",
    },
    {
      id: "beta-plan",
      name: "Next release",
      archived: false,
      purpose: "Prepare next release",
    },
  ];
  change = 0;
  readBoardOverride = null;
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        filter?: FindFilter;
        projection?: string;
        withContinuation?: boolean;
        reference?: string;
        id?: string;
        archived?: boolean | null;
      },
    ) => {
      if (command === "workspace_change_token") return change;
      if (command === "list_projects")
        return [
          { id: "alpha", name: "Alpha", path: "/alpha", paths: ["/alpha"] },
          { id: "beta", name: "Beta", path: "/beta", paths: ["/beta"] },
        ];
      if (command === "list_plans") return plans;
      if (command === "show_document")
        return {
          id: "spec",
          title: "Release specification",
          body: "",
          heading: "Release specification",
          updated_at: "2026-11-28T01:00:00Z",
          created_at: "2026-11-28T01:00:00Z",
          trashed: false,
        };
      if (command === "change_plan") {
        plans = plans.map((item) =>
          item.id === args?.id &&
          args.archived !== null &&
          args.archived !== undefined
            ? { ...item, archived: args.archived }
            : item,
        );
        return;
      }
      if (command === "show_plan") {
        const members = saved.filter(
          (item) => !item.trashed && item.plan_id === args?.id,
        );
        return {
          plan: {
            ...plans.find((item) => item.id === args?.id),
            spec_document_id: "spec",
          },
          members,
          counts: counts(members),
          documents: [
            { id: "spec", heading: "Release specification", trashed: false },
          ],
        };
      }
      if (command === "plan_dependency_graph")
        return {
          nodes: saved
            .filter((item) => !item.trashed && item.plan_id === args?.id)
            .slice(0, 1)
            .map((item) => ({ ...item, boundary: false })),
          edges: [],
          total_members: saved.filter(
            (item) => !item.trashed && item.plan_id === args?.id,
          ).length,
          max_nodes: 50,
          max_depth: 1,
          max_edges: 300,
          max_work: 3000,
          omitted_neighbors: false,
          omitted_edges: false,
          truncated: true,
        };
      if (command === "find_ticket_rows" && args?.filter) {
        const { offset, limit } = args.filter;
        if (limit > 50) throw new Error("Search batches must remain bounded");
        if (args.withContinuation) {
          const override = readBoardOverride?.(args.filter);
          if (override) return override;
        }
        const items = matching(args.filter);
        const end = offset + limit;
        const rows = items
          .slice(offset, end)
          .map((item) => compactFixture(item));
        return args.withContinuation
          ? { rows, next_offset: end < items.length ? end : null }
          : rows;
      }
      if (command === "find_tickets_with_updates" && args?.filter) {
        const { offset, limit } = args.filter;
        if (limit > 50) throw new Error("Search batches must remain bounded");
        const items = matching(args.filter).slice(offset, offset + limit);
        if (args.projection) return { items, omitted: false };
        return items.map((ticket) => ({ ticket, latest_update: null }));
      }
      if (command === "count_tickets" && args?.filter)
        return counts(matching(args.filter));
      if (command === "show_ticket")
        return saved.find((item) => item.reference === args?.reference);
      return bridgeDefault(command, args);
    },
  );
});

test("a Plan uses Workspace columns and counts independently of other Projects", async () => {
  const columns = [
    { id: "next", name: "Next", kind: "Todo", color: "teal", default: true },
    { id: "done", name: "Shipped", kind: "Done", color: "teal", default: true },
  ];
  saved = [
    ...Array.from({ length: 55 }, (_, index) => ({
      ...ticket(index + 1),
      project_status: columns[0]!,
    })),
    { ...ticket(201, "Done"), project_status: columns[1]! },
    ticket(202, "In review", "beta-plan"),
  ];
  const answer = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "workspace_status_columns") return columns;
    const filter: FindFilter | undefined = args?.filter;
    const shares = filter?.plan === "launch";
    const layout = shares
      ? { scope: "workspace", columns }
      : { scope: "kinds", columns: [] };
    if (command === "board_status_layout") return layout;
    if (command === "count_tickets" && filter && shares) {
      const found = matching(filter);
      return {
        ...counts(found),
        layout,
        project_statuses: Object.fromEntries(
          columns.map(({ id }) => [
            id,
            found.filter(({ project_status }) => project_status?.id === id)
              .length,
          ]),
        ),
        unmapped_statuses: counts([]),
      };
    }
    if (
      command === "find_ticket_rows" &&
      filter &&
      shares &&
      filter.board_unmapped_status
    )
      return args.withContinuation ? { rows: [], next_offset: null } : [];
    return answer(command, args);
  });
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  const next = within(screen.getByRole("region", { name: "Next column" }));
  expect(next.getAllByRole("button", { name: /^T-KQ\d+\D/ })).toHaveLength(50);
  fireEvent.click(next.getByRole("button", { name: "Show 5 more Next" }));
  await settle();
  expect(next.getAllByRole("button", { name: /^T-KQ\d+\D/ })).toHaveLength(55);
  expect(screen.queryByRole("region", { name: "Todo column" })).toBeNull();
  await chooseFilter("Status", "Shipped");
  await settle();
  expect(
    within(screen.getByRole("region", { name: "Shipped column" })).getByRole(
      "button",
      { name: /^T-KQ201/ },
    ),
  ).toBeTruthy();
  expect(next.queryByRole("button", { name: /^T-KQ1\D/ })).toBeNull();
  expect(await progressText("1 of 56 done")).toBeTruthy();

  await openPlan("Next release");
  await chooseView("Board");
  await settle();
  expect(screen.queryByRole("region", { name: "Next column" })).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "In review column" })).getByRole(
      "button",
      { name: /^T-KQ202/ },
    ),
  ).toBeTruthy();
});

test("workspace changes refresh Plan membership, status, counts, and readiness without replacing a selected ticket draft", async () => {
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^T-KQ1\D/ }));
  // The next workspace poll arrives while this newly typed draft is still unsaved.
  await settle(1900);
  fireEvent.change(await openTitleEditor(), {
    target: { value: "My unsaved title" },
  });
  await returnToBoard();
  saved = [
    { ...ticket(1, "Todo", "beta-plan"), title: "Changed elsewhere" },
    ticket(2, "In review"),
    ticket(3, "In review", "beta-plan"),
    {
      ...ticket(4),
      availability: "Blocked",
      prerequisites: [
        {
          reference: "T-KQ2",
          title: "Ticket 2",
          status: "In review",
          trashed: false,
          unresolved: true,
        },
      ],
    },
  ];
  change++;
  await settle(100);
  const board = within(
    screen.getByRole("region", { name: "Ticket status board" }),
  );
  expect(board.queryByRole("button", { name: /^T-KQ1\D/ })).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "In review column" })).getByRole(
      "button",
      { name: /^T-KQ2\D/ },
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("button", { name: /^T-KQ4\D/ })).getByText(
      "Blocked by T-KQ2",
    ),
  ).toBeTruthy();
  expect(await openTitleEditor()).toHaveProperty("value", "My unsaved title");
  await chooseView("Overview");
  expect(await progressText("0 of 2 done")).toBeTruthy();
});

test("Board and Flow show new tickets when their empty Plan summary cannot refresh", async () => {
  saved = [];
  let failPlanRead = false;
  const answer = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "show_plan" && args?.id === "launch" && failPlanRead)
      throw { code: "workspace_locked", message: "workspace busy" };
    if (command === "plan_flow" && args?.id === "launch")
      return planFlowFixture(saved, [
        saved.map((item) => item.reference),
        [],
        [],
      ]);
    return answer(command, args);
  });
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  expect(screen.getByText("No tickets yet")).toBeTruthy();

  saved = [ticket(4)];
  failPlanRead = true;
  change++;
  await settle(2000);
  await settle();

  const header = within(
    screen
      .getByRole("radiogroup", { name: "Plan view" })
      .closest<HTMLElement>(".plan-header")!,
  );
  expect(header.getByRole("button", { name: "Retry" })).toBeTruthy();
  const board = within(
    screen.getByRole("region", { name: "Ticket status board" }),
  );
  expect(board.getByRole("button", { name: /^T-KQ4\D/ })).toBeTruthy();
  expect(board.queryByText("No tickets yet")).toBeNull();

  await chooseView("Flow");
  await settle();
  const flow = within(screen.getByRole("region", { name: "Plan Flow" }));
  expect(flow.getByRole("button", { name: /^T-KQ4\D/ })).toBeTruthy();
  expect(flow.queryByText("No tickets yet")).toBeNull();
});

test("a delayed previous Plan response cannot replace the current Plan's Board or header", async () => {
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  const finishes: ((value: BoardPage) => void)[] = [];
  readBoardOverride = (filter) =>
    filter.plan === "launch" && filter.status === "Todo"
      ? new Promise((resolve) => {
          finishes.push(resolve);
        })
      : null;
  change++;
  await settle(2000);
  expect(finishes.length).toBeGreaterThan(0);
  await openPlan("Next release");
  await act(async () => {
    for (const finish of finishes)
      finish({ rows: [compactFixture(ticket(1))], next_offset: null });
  });
  expect(screen.getByRole("heading", { name: "Next release" })).toBeTruthy();
  expect(screen.getAllByText("Prepare next release").length).toBeGreaterThan(0);
  expect(await progressText("0 of 1 done")).toBeTruthy();
  await chooseView("Board");
  await settle();
  const board = within(
    screen.getByRole("region", { name: "Ticket status board" }),
  );
  expect(board.getByRole("button", { name: /^T-KQ3\D/ })).toBeTruthy();
  expect(board.queryByRole("button", { name: /^T-KQ1\D/ })).toBeNull();
});

test("archiving a Plan on Board preserves ticket editing and restricts Plan membership until reactivation", async () => {
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  await archivePlan();
  expect(
    screen.getByText("Archived", { selector: '[data-slot="badge"]' }),
  ).toBeTruthy();
  expect(
    screen.getByRole("radio", { name: "Board" }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(screen.queryByRole("button", { name: "Add tickets" })).toBeNull();
  expect(screen.queryByRole("button", { name: /^Edit purpose/ })).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Actions for Release specification" }),
  ).toBeNull();
  expect(
    screen.queryByRole("button", { name: /^Remove T-.* from Launch/ }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^T-KQ1\D/ }));
  await settle();
  const title = await openTitleEditor();
  expect(title).toHaveProperty("disabled", false);
  fireEvent.change(title, {
    target: { value: "Allowed ticket draft" },
  });
  await returnToBoard();
  await chooseView("List");
  await settle();
  expect(
    screen.queryByRole("button", { name: /^Remove T-.* from Launch/ }),
  ).toBeNull();
  await chooseView("Board");
  await settle();
  expect(await openTitleEditor()).toHaveProperty(
    "value",
    "Allowed ticket draft",
  );
  await returnToBoard();
  fireEvent.click(screen.getByRole("button", { name: "Reactivate" }));
  await settle();
  expect(
    screen.queryByText("Archived", { selector: '[data-slot="badge"]' }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: "Add tickets" })).toBeTruthy();
});

test("after reactivation, an external archive leaves the current Plan", async () => {
  render(<App />);
  await settle();
  await openPlan();
  await archivePlan();
  fireEvent.click(screen.getByRole("button", { name: "Reactivate" }));
  await settle();
  expect(screen.getByRole("button", { name: "Add tickets" })).toBeTruthy();

  plans = plans.map((plan) =>
    plan.id === "launch" ? { ...plan, archived: true } : plan,
  );
  change++;
  await settle(2000);
  expect(
    screen.getByRole("button", { name: "All tickets", current: "page" }),
  ).toBeTruthy();
});

test("archiving from Board keeps the Plan open when another Plan changes during the write", async () => {
  const archive = deferred<void>();
  const archiveToken = deferred<void>();
  let archiving = false;
  const answer = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "change_plan" && args?.archived) {
      await archive.promise;
      archiving = true;
    }
    if (command === "workspace_change_token" && archiving)
      await archiveToken.promise;
    return answer(command, args);
  });
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  await archivePlan();
  expect(bridge.invoke).toHaveBeenCalledWith("change_plan", {
    id: "launch",
    name: null,
    archived: true,
  });

  plans = plans.map((plan) =>
    plan.id === "beta-plan" ? { ...plan, name: "Renamed release" } : plan,
  );
  change++;
  await settle(2000);
  expect(screen.getByRole("button", { name: "Renamed release" })).toBeTruthy();

  // Let the archive response render before its write report refreshes the catalog.
  await act(async () => archive.resolve());
  await act(async () => archiveToken.resolve());
  await settle();
  expect(screen.getByRole("button", { name: "Reactivate" })).toBeTruthy();
  expect(
    screen.getByRole("radio", { name: "Board", checked: true }),
  ).toBeTruthy();
});

test("Plan ticket details retain their draft and return to the same Board position and card focus after Flow", async () => {
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  const board = screen.getByRole("region", { name: "Ticket status board" });
  board.scrollLeft = 420;
  const card = within(board).getByRole("button", { name: /^T-KQ1\D/ });
  card.focus();
  fireEvent.click(card);
  await settle();
  fireEvent.change(await openTitleEditor(), {
    target: { value: "Keep my Plan ticket draft" },
  });
  await returnToBoard();
  await chooseView("Flow");
  await settle();
  await chooseView("Board");
  await settle();
  expect(await openTitleEditor()).toHaveProperty(
    "value",
    "Keep my Plan ticket draft",
  );
  fireEvent.click(screen.getByRole("button", { name: "Close T-KQ1" }));
  await settle();
  expect(board.scrollLeft).toBe(420);
});
afterEach(() => {
  cleanup();
  clearWorkspaceFailure();
  vi.useRealTimers();
  bridge.invoke.mockReset();
  localStorage.clear();
  expect(unknownCommands.splice(0)).toEqual([]);
});
async function settle(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}
async function openTitleEditor() {
  await settle();
  return screen.getByRole("textbox", { name: "Title" });
}
async function returnToBoard() {
  // Plan Board stays visible beside the Plan's Tabs panel.
  await settle();
}
async function archivePlan() {
  fireEvent.keyDown(screen.getByRole("button", { name: "Plan actions" }), {
    key: "Enter",
  });
  await settle();
  // Archiving is reversible, so it acts at once (Undo on the status line).
  fireEvent.click(screen.getByRole("menuitem", { name: /^Archive Plan/ }));
  await settle();
}
async function openPlan(name = "Launch") {
  fireEvent.click(
    within(screen.getByRole("navigation", { name: "Plan scopes" })).getByRole(
      "button",
      { name: new RegExp(`^${name}(?: \\d+)?$`) },
    ),
  );
  await settle();
}
/** A ticket open beside the list folds the views into a menu. */
// Progress is in Plan Details (a column in a test window).
async function progressText(text: string) {
  if (!screen.queryByRole("complementary", { name: "Plan details" }))
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
  await settle();
  return within(
    screen.getByRole("complementary", { name: "Plan details" }),
  ).getByText(text);
}

async function chooseView(name: string) {
  const switcher = screen.queryByRole("radiogroup", { name: "Plan view" });
  if (switcher) {
    fireEvent.click(within(switcher).getByRole("radio", { name }));
    return;
  }
  const views = screen.getByRole("button", {
    name: /^(Overview|List|Board|Flow)$/,
  });
  fireEvent.keyDown(views, { key: "Enter" });
  await settle();
  fireEvent.click(screen.getByRole("menuitemradio", { name }));
}

test("Plans keep their header and remember List or Board without repeating the Overview", async () => {
  render(<App />);
  await settle();
  await openPlan();
  expect(
    screen
      .getByRole("radio", { name: "Overview" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(screen.getByText("Ship across projects")).toBeTruthy();
  // The Spec is the record column's (Files & Documents), not the head's.
  expect(await progressText("1 of 2 done")).toBeTruthy();
  await chooseView("Board");
  await settle();
  expect(
    screen.getByRole("region", { name: "Ticket status board" }),
  ).toBeTruthy();
  expect(screen.queryByText("Ship across projects")).toBeNull();
  expect(screen.getByRole("button", { name: "Add tickets" })).toBeTruthy();
  await chooseView("Flow");
  await settle();
  expect(
    screen.queryByRole("region", { name: "Ticket status board" }),
  ).toBeNull();
  expect(
    JSON.parse(localStorage.getItem("ticketd.preferences")!).ticketLayout,
  ).toBe("board");
  await openPlan("Next release");
  expect(
    screen
      .getByRole("radio", { name: "Overview" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  await chooseView("Board");
  await settle();
  expect(screen.getByRole("button", { name: /T-KQ3.*Ticket 3/ })).toBeTruthy();
});

test("the remembered List or Board preference survives a restart while Plans open on Overview", async () => {
  const first = render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  await chooseView("Flow");
  await settle();
  first.unmount();
  render(<App />);
  await settle();
  await openPlan();
  expect(
    screen
      .getByRole("radio", { name: "Overview" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    JSON.parse(localStorage.getItem("ticketd.preferences")!).ticketLayout,
  ).toBe("board");
  await chooseView("List");
  await settle();
  await chooseView("Flow");
  await settle();
  await chooseView("List");
  await settle();
  expect(
    screen.getByRole("radio", { name: "List" }).getAttribute("aria-checked"),
  ).toBe("true");
});

test("a cross-project Plan includes parent and subticket cards, pages columns independently, and keeps filtered counts distinct from Plan progress", async () => {
  saved = [
    ...Array.from({ length: 55 }, (_, index) => ticket(index + 1)),
    ticket(200, "Done"),
    ticket(201, "In review", "beta-plan"),
    { ...ticket(202), trashed: true },
  ];
  saved[1] = {
    ...ticket(2),
    parent: { reference: "T-KQ1", title: "Ticket 1", trashed: false },
  };
  render(<App />);
  await settle();
  await openPlan();
  await chooseView("Board");
  await settle();
  const board = screen.getByRole("region", { name: "Ticket status board" });
  const todo = within(screen.getByRole("region", { name: "Todo column" }));
  expect(
    within(board)
      .getAllByRole("heading")
      .map((item) => item.textContent),
  ).toEqual(["Todo", "In progress", "In review", "Done"]);
  // Canceled and Duplicate fold to headers that open them.
  expect(screen.getByRole("button", { name: /^Show Canceled/ })).toBeTruthy();
  expect(todo.getAllByRole("button", { name: /^T-/ })).toHaveLength(50);
  expect(todo.getByRole("button", { name: "Show 5 more Todo" })).toBeTruthy();
  const parent = todo.getByRole("button", { name: /^T-KQ1\D/ });
  const child = todo.getByRole("button", { name: /^T-KQ2\D/ });
  expect(within(parent).getByText("Alpha")).toBeTruthy();
  // One context item per card, as on a row (BD-07): the parent first.
  expect(within(child).getByText("Subticket of T-KQ1")).toBeTruthy();
  expect(within(child).queryByText("Beta")).toBeNull();
  expect(within(parent).queryByText("Launch")).toBeNull();
  expect(
    within(board).queryByRole("button", { name: /^T-KQ201\D/ }),
  ).toBeNull();
  expect(
    within(board).queryByRole("button", { name: /^T-KQ202\D/ }),
  ).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: /^T-KQ200\D/ },
    ),
  ).toBeTruthy();
  fireEvent.click(todo.getByRole("button", { name: /^Show \d+ more Todo$/ }));
  await settle();
  expect(todo.getAllByRole("button", { name: /^T-/ })).toHaveLength(55);
  expect(
    todo.queryByRole("button", { name: /^Show \d+ more Todo$/ }),
  ).toBeNull();
  await chooseFilter("Status", "Todo");
  await settle();
  expect(todo.getByLabelText("55 matching tickets")).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByLabelText(
      "0 matching tickets",
    ),
  ).toBeTruthy();
  await chooseView("Overview");
  expect(await progressText("1 of 56 done")).toBeTruthy();
  await chooseView("List");
  await settle();
  await chooseView("Board");
  await settle();
  expect(
    screen.getByRole("button", { name: "Remove Status filter" }),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByLabelText(
      "55 matching tickets",
    ),
  ).toBeTruthy();
});
