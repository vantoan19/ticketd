// @vitest-environment jsdom
import { weekStart } from "./fields";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import type { FindFilter, Ticket } from "@/lib/api/client";
import { chooseFilter } from "@/test/filters";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { compactFixture } from "@/test/ticket-row-fixtures";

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

const field = (id: string, name: string, type: string) => ({
  id,
  name,
  type,
  on_cards: false,
  types: [],
  options: [],
});
const project = {
  id: "press",
  name: "Press kit",
  path: "/press",
  paths: ["/press"],
  fields: [
    field("publish", "Publish date", "date"),
    field("brief", "Brief", "link"),
  ],
};

const ticket = (n: number): Ticket => ({
  id: String(n),
  local_number: n,
  reference: `T-KQ${n}`,
  title: `Ticket ${n}`,
  body: "",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: "press",
  plan_id: null,
  availability: null,
  parent: null,
  children: [],
  prerequisites: [],
});

let listed: (typeof project)[];
beforeEach(() => {
  vi.useFakeTimers();
  listed = [project];
  bridge.invoke.mockReset();
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: { filter?: FindFilter; withContinuation?: boolean },
    ) => {
      if (command === "workspace_change_token") return 0;
      if (command === "list_projects") return listed;
      if (command === "list_plans") return [];
      if (command === "find_ticket_rows") {
        const sorted = args?.filter?.sort?.by === "publish";
        const rows = [1, 2].map((n) => ({
          ...compactFixture(ticket(n)),
          ...(sorted && n === 1 && { sort_value: "2026-12-04" }),
        }));
        return args?.withContinuation ? { rows, next_offset: null } : rows;
      }
      if (command === "count_tickets")
        return {
          total: 2,
          todo: 2,
          in_progress: 0,
          in_review: 0,
          done: 0,
          canceled: 0,
          duplicate: 0,
        };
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
async function settle(ms = 20) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}
const lastFilter = () =>
  (
    [...bridge.invoke.mock.calls]
      .reverse()
      .find(([command]: unknown[]) => command === "find_ticket_rows")![1] as {
      filter: FindFilter;
    }
  ).filter;
async function openProject() {
  render(<App />);
  await settle(0);
  fireEvent.click(screen.getByRole("button", { name: /^Press kit/ }));
  await settle();
}
async function chooseSort(name: string) {
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  await settle();
  fireEvent.click(screen.getByRole("combobox", { name: /^Sort by/ }));
  await settle();
  fireEvent.click(screen.getByRole("option", { name }));
  await settle();
}

test("a Project's list filters by its fields and shows the filter as a chip", async () => {
  await openProject();
  expect(lastFilter()).not.toHaveProperty("fields");

  await chooseFilter("Publish date", "This week");
  await settle();

  expect(lastFilter().fields).toEqual([
    {
      field: "publish",
      conditions: [{ is: "this_week", value: String(weekStart()) }],
    },
  ]);
  expect(
    screen.getByRole("button", { name: "Remove Publish date filter" }),
  ).toBeTruthy();
});

test("sorting by a field ends each row with its value, empty as a dash", async () => {
  await openProject();
  expect(lastFilter()).not.toHaveProperty("sort");

  await chooseSort("Publish date");

  expect(lastFilter().sort).toEqual({ by: "publish", descending: false });
  const rows = [...document.querySelectorAll(".ticket-row-time")].map(
    (element) => element.textContent,
  );
  expect(rows).toEqual([
    expect.stringContaining("Dec 4"),
    expect.stringContaining("—"),
  ]);
  // Links aren't sorted by.
  fireEvent.click(screen.getByRole("combobox", { name: /^Sort by/ }));
  await settle();
  expect(screen.queryByRole("option", { name: "Brief" })).toBeNull();
});

test("a saved order on a field that is gone says so and sorts nothing", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({
      ticketSort: {
        press: { by: "gone", name: "Budget", descending: false },
      },
    }),
  );
  await openProject();

  expect(lastFilter()).not.toHaveProperty("sort");
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  await settle();
  expect(
    screen.getByRole("combobox", { name: /^Sort by/ }).textContent,
  ).toContain("Budget (deleted)");
});
