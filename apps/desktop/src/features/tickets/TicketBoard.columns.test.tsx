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
import type { FindFilter, ProjectStatusColumn, Ticket } from "@/lib/api/client";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { compactFixture } from "@/test/ticket-row-fixtures";

beforeAll(async () => {
  await preloadAllLazyViews();
});

const workspaceStatuses = vi.hoisted(() => {
  const kinds = ["Todo", "In progress", "In review", "Done"] as const;
  return Array.from({ length: 12 }, (_, index): ProjectStatusColumn => ({
    id: `s${index + 1}`,
    kind: kinds[index % kinds.length]!,
    name: `Stage ${index + 1}`,
    color: index === 6 ? "teal" : "neutral",
    default: index < kinds.length,
  }));
});

// This source uses plan_id to place cards; the Workspace statuses supply drop eligibility.
vi.mock("./board-columns", async (original) => {
  const actual = await original<typeof import("./board-columns")>();
  const source = {
    columns: workspaceStatuses,
    columnOf: (ticket: Ticket) => ticket.plan_id!,
    move: (ticket: Ticket, column: { id: string; kind: string }) => ({
      ...ticket,
      status: column.kind,
      plan_id: column.id,
    }),
    filterFor: (column: { id: string; kind: string }, filter: FindFilter) => ({
      ...filter,
      status: column.kind,
      plan: column.id,
    }),
    total: (_counts: unknown, column: { id: string }) =>
      saved.filter((ticket) => ticket.plan_id === column.id).length,
    recount: <T,>(counts: T) => counts,
  };
  return {
    ...actual,
    builtInBoardColumns: source,
    layoutBoardColumns: () => source,
  };
});
const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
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

let saved: Ticket[];
function ticket(n: number, column: string, status: string): Ticket {
  return {
    id: String(n),
    local_number: n,
    reference: `T-KQ${n}`,
    title: `Ticket ${n}`,
    body: "",
    status,
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: column,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  saved = [
    ticket(1, "s1", "Todo"),
    // Stage 2 holds more than one page.
    ...Array.from({ length: 60 }, (_, index) =>
      ticket(100 + index, "s2", "In progress"),
    ),
  ];
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        filter?: FindFilter;
        reference?: string;
        withContinuation?: boolean;
      },
    ) => {
      if (command === "workspace_change_token") return 0;
      if (command === "workspace_status_columns") return workspaceStatuses;
      if (command === "list_projects" || command === "list_plans") return [];
      const filter = args?.filter;
      if (command === "find_ticket_rows" && filter) {
        const all = saved.filter(
          (item) => !filter.plan || item.plan_id === filter.plan,
        );
        const rows = all
          .slice(filter.offset, filter.offset + filter.limit)
          .map((item) => compactFixture(item));
        const next = filter.offset + filter.limit;
        return args.withContinuation
          ? { rows, next_offset: all.length > next ? next : null }
          : rows;
      }
      if (command === "count_tickets")
        return {
          total: saved.length,
          todo: 1,
          in_progress: 60,
          in_review: 0,
          done: 0,
          canceled: 0,
          duplicate: 0,
        };
      if (command === "show_ticket")
        return saved.find((item) => item.reference === args?.reference);
      if (command === "change_ticket") {
        saved = saved.map((item) =>
          item.reference === args?.reference
            ? { ...item, plan_id: "s9" }
            : item,
        );
        return saved.find((item) => item.reference === args?.reference);
      }
      return bridgeDefault(command, args);
    },
  );
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  localStorage.clear();
  expect(unknownCommands.splice(0)).toEqual([]);
});
async function settle(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}
const column = (name: string) =>
  screen.getByRole("region", { name: `${name} column` });
const cards = (name: string) =>
  column(name).querySelectorAll("[data-board-reference]").length;

test("a Board of twelve columns pages, counts, folds and accepts a drop", async () => {
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  await settle();
  const board = screen.getByRole("region", { name: "Ticket status board" });
  const columns = [
    ...board.querySelectorAll<HTMLElement>("[data-board-status]"),
  ];
  expect(columns).toHaveLength(12);

  expect(
    within(column("Stage 2")).getByLabelText("60 matching tickets"),
  ).toBeTruthy();
  expect(cards("Stage 2")).toBe(50);
  fireEvent.click(
    within(column("Stage 2")).getByRole("button", { name: /Show 10 more/ }),
  );
  await settle();
  expect(cards("Stage 2")).toBe(60);

  fireEvent.click(screen.getByRole("button", { name: "Fold Stage 3" }));
  expect(
    screen.getByRole("button", { name: "Show Stage 3, 0 tickets" }),
  ).toBeTruthy();
  expect(cards("Stage 1")).toBe(1);

  expect(
    column("Stage 7").querySelector<SVGElement>(".status-glyph")!.style.color,
  ).toBe("var(--tag-teal-mark)");

  // Stage 9 has the kind of Stage 1, and is another column all the same.
  board.getBoundingClientRect = () => new DOMRect(0, 0, 3600, 600);
  columns.forEach((element, index) => {
    element.getBoundingClientRect = () => new DOMRect(index * 300, 0, 300, 600);
  });
  const card = screen.getByRole("button", { name: /T-KQ1\b.*Ticket 1/ });
  const pointer = { pointerId: 1, pointerType: "mouse", clientY: 100 };
  fireEvent.pointerDown(card, { ...pointer, button: 0, clientX: 100 });
  fireEvent.pointerMove(window, { ...pointer, clientX: 2500 });
  expect(screen.getByText("Drop to change status to Stage 9.")).toBeTruthy();
  fireEvent.pointerUp(window, { ...pointer, clientX: 2500 });
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith("change_ticket", {
    reference: "T-KQ1",
    patch: { status: "Todo", expected_status: "Todo" },
    requestId: expect.any(String),
  });
  expect(within(column("Stage 9")).getByText("Ticket 1")).toBeTruthy();
  expect(screen.getByText("Moved T-KQ1 to Stage 9")).toBeTruthy();
});
