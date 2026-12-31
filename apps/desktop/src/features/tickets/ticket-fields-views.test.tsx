// @vitest-environment jsdom
import * as fields from "./fields";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import { preloadAllLazyViews } from "@/app/lazy-view";
import type {
  FindFilter,
  ProjectFieldOverride,
  Ticket,
} from "@/lib/api/client";
import { chooseFilter } from "@/test/filters";
import {
  bridgeDefault,
  sidebarCountsFixture,
  unknownCommands,
} from "@/test/bridge-defaults";
import { compactFixture } from "@/test/ticket-row-fixtures";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

beforeAll(async () => {
  await preloadAllLazyViews();
});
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

let listed: (typeof project & { field_overrides?: ProjectFieldOverride[] })[];
let workspaceColumns: ReturnType<typeof field>[];
let tickets: Ticket[];
beforeEach(() => {
  vi.useFakeTimers();
  listed = [project];
  workspaceColumns = [];
  tickets = [ticket(1), ticket(2)];
  bridge.invoke.mockReset();
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: { filter?: FindFilter; withContinuation?: boolean },
    ) => {
      if (command === "workspace_change_token") return 0;
      if (command === "sidebar_counts") return sidebarCountsFixture(tickets);
      if (command === "list_projects") return listed;
      if (command === "workspace_field_columns") return workspaceColumns;
      if (command === "list_plans") return [];
      if (command === "find_ticket_rows") {
        const sorted = args?.filter?.sort?.by === "publish";
        const rows = tickets.map((item) => ({
          ...compactFixture(item),
          ...(sorted &&
            item.local_number === 1 && { sort_value: "2026-12-04" }),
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
      conditions: [{ is: "this_week", value: String(fields.weekStart()) }],
    },
  ]);
  expect(
    screen.getByRole("button", { name: "Remove Publish date filter" }),
  ).toBeTruthy();
});

test.each(["All tickets", "No project"])(
  "Workspace fields filter and sort %s",
  async (scope) => {
    workspaceColumns = [field("workspace-date", "Shared due date", "date")];
    listed = [
      {
        ...project,
        field_overrides: [{ id: "workspace-date", excluded: true }],
      },
    ];
    if (scope === "No project")
      tickets = tickets.map((item) => ({ ...item, project_id: null }));
    render(<App />);
    await settle(0);
    if (scope === "No project") {
      fireEvent.click(screen.getByRole("button", { name: "No project" }));
      await settle();
    }
    await chooseFilter("Shared due date", "This week");
    await settle();
    expect(lastFilter().fields).toEqual([
      {
        field: "workspace-date",
        conditions: [{ is: "this_week", value: String(fields.weekStart()) }],
      },
    ]);
    await chooseSort("Shared due date");
    expect(lastFilter().sort).toEqual({
      by: "workspace-date",
      descending: false,
    });
  },
);

test.each(["Project tickets", "All tickets"])(
  "a name collision identifies both fields when filtering and sorting %s",
  async (scope) => {
    workspaceColumns = [field("shared-date", "PUBLISH DATE", "date")];
    if (scope === "Project tickets") await openProject();
    else {
      render(<App />);
      await settle(0);
    }
    await chooseFilter("Publish date · Press kit", "This week");
    await settle();
    expect(lastFilter().fields).toEqual([
      {
        field: "publish",
        conditions: [{ is: "this_week", value: String(fields.weekStart()) }],
      },
    ]);
    await chooseSort("PUBLISH DATE · Workspace");
    expect(lastFilter().sort).toEqual({
      by: "shared-date",
      descending: false,
    });
  },
);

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
  // A screen reader hears whose value it is.
  expect(rows).toEqual([
    expect.stringContaining("Publish date: Dec 4"),
    expect.stringContaining("Publish date: Empty"),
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

/** The Press kit with more, and an assigned Agent on each ticket. */
function assigned(
  more: object[],
  agent: { available: boolean },
  values: Ticket["fields"] = [],
) {
  listed = [{ ...project, fields: [...project.fields, ...(more as [])] }];
  const usual = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: { filter?: FindFilter; withContinuation?: boolean },
    ) => {
      if (command === "agent_list") return [];
      if (command === "ticket_tag_vocabulary")
        return {
          groups: [{ id: "area", name: "Area" }],
          tags: [{ id: "docs", name: "docs", group_id: "area" }],
          read_only: false,
        };
      if (command !== "find_ticket_rows") return usual(command, args);
      const found = (args?.filter?.status ?? "Todo") === "Todo";
      const rows = (found ? [1, 2] : []).map((n) =>
        compactFixture({
          ...ticket(n),
          fields: values,
          assigned_agent: {
            id: "folio",
            name: "Folio",
            handle: "folio",
            avatar: "",
            ...agent,
          },
        }),
      );
      return args?.withContinuation ? { rows, next_offset: null } : rows;
    },
  );
}
async function board() {
  // The menu stays open after a choice in it.
  if (!screen.queryByRole("radio", { name: "Board" })) {
    fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
    await settle();
  }
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  await settle();
}
/** Opens a field's submenu and asks it for a day. */
async function askDay(item: "Before…" | "After…", day: string) {
  const press = async (name: RegExp, key: string) => {
    fireEvent.keyDown(
      screen.queryByRole("menuitem", { name }) ??
        screen.getByRole("button", { name }),
      { key },
    );
    await settle();
  };
  await press(/^Filters/, "Enter");
  await press(/^Publish date/, "ArrowRight");
  fireEvent.click(screen.getByRole("menuitem", { name: item }));
  await settle();
  const box = screen.getByRole("textbox", { name: "Date" });
  fireEvent.change(box, { target: { value: day } });
  fireEvent.keyDown(box, { key: "Enter" });
  await settle();
  for (let open = 0; open < 3; open++) {
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await settle();
  }
}

test("a sorted Board is filtered by a field's days and by Empty", async () => {
  await openProject();
  await chooseSort("Publish date");
  await board();

  await askDay("Before…", "2026-12-31");
  await askDay("After…", "2026-12-01");
  await chooseFilter("Publish date", "Empty");
  await settle();

  expect(lastFilter()).toMatchObject({
    sort: { by: "publish", descending: false },
    fields: [
      {
        field: "publish",
        conditions: [
          { is: "before", value: "2026-12-31" },
          { is: "after", value: "2026-12-01" },
          { is: "empty", value: "" },
        ],
      },
    ],
  });
});

test("fields stand after the tag groups, and a removed Agent can still be chosen", async () => {
  assigned([field("agent", "Agent", "agent")], { available: false });
  await openProject();
  fireEvent.keyDown(screen.getByRole("button", { name: /^Filters/ }), {
    key: "Enter",
  });
  await settle();
  const names = screen.getAllByRole("menuitem").map((item) => item.textContent);
  const at = (name: string) => names.findIndex((one) => one?.startsWith(name));
  expect(at("Area")).toBeGreaterThan(-1);
  expect(at("Publish date")).toBeGreaterThan(at("Area"));
  expect(at("Tags")).toBeGreaterThan(at("Agent"));
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await settle();

  await chooseFilter("Agent", "Folio \\(unavailable\\)");
  await settle();
  expect(lastFilter().fields).toEqual([
    { field: "agent", conditions: [{ is: "equals", value: "folio" }] },
  ]);
});

test.each([
  ["on", true, 2],
  ["off", false, 0],
])(
  "with the Agent field's Show on cards %s, a card has its face or not",
  async (_, on_cards, faces) => {
    assigned([{ ...field("agent", "Agent", "agent"), on_cards }], {
      available: true,
    });
    await openProject();
    await board();
    expect(document.querySelectorAll(".board-card-agent")).toHaveLength(faces);
  },
);

test("cards use Workspace fields and Workspace Agent visibility when the Project has no local Agent field", async () => {
  workspaceColumns = [
    { ...field("area", "Area", "text"), on_cards: true },
    field("workspace-agent", "Agent", "agent"),
  ];
  assigned([], { available: true }, [
    { id: "area", name: "Area", type: "text", value: "Print studio" },
  ]);
  await openProject();
  await board();
  expect(screen.getAllByText("Print studio")).toHaveLength(2);
  expect(document.querySelectorAll(".board-card-agent")).toHaveLength(0);
});

test("opening the Board resolves Workspace field placements once for a Project's cards", async () => {
  workspaceColumns = [{ ...field("area", "Area", "text"), on_cards: true }];
  assigned([], { available: true }, [
    { id: "area", name: "Area", type: "text", value: "Print studio" },
  ]);
  listed = listed.map((item) => ({
    ...item,
    field_overrides: [{ id: "area", excluded: false, position: 20 }],
  }));
  render(<App />);
  await settle();
  const resolve = vi.spyOn(fields, "withWorkspaceFields");
  try {
    await board();
    expect(screen.getAllByText("Print studio")).toHaveLength(2);
    expect(
      resolve.mock.calls.filter(([, , project]) => project === "Press kit")
        .length,
    ).toBeLessThanOrEqual(1);
  } finally {
    resolve.mockRestore();
  }
});

test.each([
  { excluded: false, privateOnCards: null, faces: 2 },
  { excluded: true, privateOnCards: null, faces: 0 },
  { excluded: true, privateOnCards: true, faces: 2 },
  { excluded: true, privateOnCards: false, faces: 0 },
])(
  "Board avatars respect Agent placement ($excluded, $privateOnCards)",
  async ({ excluded, privateOnCards, faces }) => {
    assigned(
      privateOnCards === null
        ? []
        : [
            {
              ...field("private-agent", "Agent", "agent"),
              on_cards: privateOnCards,
            },
          ],
      { available: true },
    );
    if (excluded) {
      workspaceColumns = [
        { ...field("workspace-agent", "Agent", "agent"), on_cards: true },
      ];
      listed = listed.map((item) => ({
        ...item,
        field_overrides: [{ id: "workspace-agent", excluded: true }],
      }));
    }
    await openProject();
    await board();
    expect(document.querySelectorAll(".board-card-agent")).toHaveLength(faces);
  },
);
