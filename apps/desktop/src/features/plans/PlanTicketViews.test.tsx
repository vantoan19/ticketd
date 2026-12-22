// @vitest-environment jsdom
import { compactFixture } from "@/test/ticket-row-fixtures";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import type { Ticket } from "@/lib/api/client";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planFlowFixture, planWorkFixture } from "@/test/plan-work-fixture";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const plans = [
  { id: "p1", name: "Launch", archived: false, purpose: "" },
  { id: "p2", name: "Beta", archived: false, purpose: "" },
];
const projects = [
  { id: "web", name: "Website", path: "", paths: [] },
  { id: "api", name: "API", path: "", paths: [] },
];
const ticket = (
  reference: string,
  status: string,
  plan_id: string,
  details?: Partial<Ticket>,
): Ticket => ({
  id: reference,
  reference,
  title: `Title of ${reference}`,
  status,
  plan_id,
  body: "",
  trashed: false,
  tags: [],
  project_id: null,
  availability: null,
  prerequisites: [],
  parent: null,
  children: [],
  ...details,
});
let members: Ticket[];
const counts = (items: typeof members) => {
  const count = (status: string) =>
    items.filter((item) => item.status === status).length;
  return {
    total: items.length,
    todo: count("Todo"),
    in_progress: count("In progress"),
    in_review: count("In review"),
    done: count("Done"),
    canceled: count("Canceled"),
    duplicate: count("Duplicate"),
  };
};

beforeEach(() => {
  localStorage.clear();
  members = [
    ticket("T-KQ1", "Todo", "p1"),
    ticket("T-KQ2", "Done", "p1"),
    ticket("T-KQ3", "Done", "p2"),
  ];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        id?: string;
        reference?: string;
        filter?: { plan?: string; offset?: number; limit?: number };
        projection?: string;
      },
    ) => {
      const plan = args?.filter?.plan;
      const tickets = members.filter((item) => !plan || item.plan_id === plan);
      const offset = args?.filter?.offset ?? 0;
      const limit = args?.filter?.limit ?? tickets.length;
      const page = tickets.slice(offset, offset + limit);
      switch (command) {
        case "show_ticket":
          return members.find((item) => item.reference === args?.reference);
        case "list_plans":
          return plans;
        case "list_projects":
          return projects;
        case "show_plan": {
          const items = members.filter((item) => item.plan_id === args?.id);
          return {
            plan: plans.find((item) => item.id === args?.id),
            members: items,
            counts: counts(items),
            work: planWorkFixture(items),
          };
        }
        case "plan_flow": {
          const items = members.filter((item) => item.plan_id === args?.id);
          return planFlowFixture(
            items,
            [0, 1, 2].map((index) =>
              items.slice(index, index + 1).map((item) => item.reference),
            ),
          );
        }
        case "find_ticket_rows":
          return page.map((ticket) => compactFixture(ticket));
        case "find_tickets":
          return page;
        case "find_tickets_with_updates":
          return args?.projection
            ? { items: page, omitted: false }
            : page.map((ticket) => ({ ticket, latest_update: null }));
        case "count_tickets":
          return counts(tickets);
        default:
          return bridgeDefault(command, args);
      }
    },
  );
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  bridge.invoke.mockReset();
});

async function openPlan(name: string, view: "List" | "Flow" = "List") {
  const sidebar = await screen.findByRole("navigation", {
    name: "Plan scopes",
  });
  fireEvent.click(await within(sidebar).findByRole("button", { name }));
  const header = await screen.findByRole("radiogroup", { name: "Plan view" });
  fireEvent.click(within(header).getByRole("radio", { name: view }));
}

test.each([
  { foldDone: false, target: "the originating List row" },
  { foldDone: true, target: "Tabs after the originating List row is folded" },
])(
  "closing a reopened Plan ticket tab focuses $target",
  async ({ foldDone }) => {
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(480);
    render(<App />);
    await openPlan("Launch");
    const done = await screen.findByRole("button", { name: "Done 1 ticket" });
    if (foldDone) fireEvent.click(done);
    const reference = foldDone ? "T-KQ2" : "T-KQ1";
    const row = await screen.findByRole("button", {
      name: new RegExp(`Title of ${reference}`),
    });
    row.focus();
    fireEvent.keyDown(row, { key: "Enter" });

    fireEvent.click(
      await screen.findByRole("button", { name: "Back to Launch" }),
    );
    expect(document.activeElement).toBe(row);

    if (foldDone) {
      fireEvent.click(done);
      await vi.waitFor(() => expect(row.isConnected).toBe(false));
    }
    const toggle = screen.getByRole("button", { name: "Tabs" });
    toggle.focus();
    fireEvent.click(toggle);
    const close = await screen.findByRole("button", {
      name: `Close ${reference}`,
    });
    close.focus();
    fireEvent.click(close);

    await vi.waitFor(() =>
      expect(document.activeElement).toBe(foldDone ? toggle : row),
    );
  },
);

test("List folds Done by default and remembers the choice for each Plan across restarts", async () => {
  const first = render(<App />);
  await openPlan("Launch");
  expect(await screen.findByText("Title of T-KQ1")).toBeTruthy();
  const done = screen.getByRole("button", { name: "Done 1 ticket" });
  expect(done.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText("Title of T-KQ2")).toBeNull();

  fireEvent.click(done);
  expect(await screen.findByText("Title of T-KQ2")).toBeTruthy();
  expect(done.getAttribute("aria-expanded")).toBe("true");
  first.unmount();

  render(<App />);
  await openPlan("Beta");
  const betaDone = await screen.findByRole("button", { name: /^Done 1/ });
  expect(betaDone.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText("Title of T-KQ3")).toBeNull();

  await openPlan("Launch");
  expect(await screen.findByText("Title of T-KQ2")).toBeTruthy();
  const launchDone = screen.getByRole("button", { name: /^Done 1/ });
  fireEvent.click(launchDone);
  expect(launchDone.getAttribute("aria-expanded")).toBe("false");
});

test("List can expand Done for this session when storage is unavailable", async () => {
  localStorage.setItem("ticketd.preferences", "{}");
  render(<App />);
  await openPlan("Launch");
  const done = await screen.findByRole("button", { name: "Done 1 ticket" });
  const storage = vi
    .spyOn(Storage.prototype, "setItem")
    .mockImplementation(() => {
      throw new DOMException("Storage unavailable", "QuotaExceededError");
    });
  try {
    fireEvent.click(done);
    expect(await screen.findByText("Title of T-KQ2")).toBeTruthy();
    expect(
      await screen.findByText(/Could not remember the Done group/),
    ).toBeTruthy();

    await openPlan("Beta");
    const betaDone = await screen.findByRole("button", { name: /^Done 1/ });
    expect(betaDone.getAttribute("aria-expanded")).toBe("false");
    await openPlan("Launch");
    expect(await screen.findByText("Title of T-KQ2")).toBeTruthy();
  } finally {
    storage.mockRestore();
  }
});

test.each([
  { hasVisibleRow: true, targetName: "the next visible ticket" },
  { hasVisibleRow: false, targetName: "the list" },
])(
  "List pagination focuses $targetName when Done is folded",
  async ({ hasVisibleRow }) => {
    members = [
      ...Array.from({ length: 50 }, (_, index) =>
        ticket(`T-KQ${index + 1}`, "Todo", "p1"),
      ),
      ticket("T-KQ51", "Done", "p1"),
      ...(hasVisibleRow ? [ticket("T-KQ52", "Todo", "p1")] : []),
    ];
    render(<App />);
    await openPlan("Launch");
    const more = await screen.findByRole("button", {
      name: `Show ${hasVisibleRow ? 2 : 1} more tickets`,
    });
    const list = more.closest("section");
    expect(list).toBeTruthy();
    more.focus();
    fireEvent.click(more);

    const target = hasVisibleRow
      ? await screen.findByRole("button", { name: /Title of T-KQ52/ })
      : list;
    await vi.waitFor(() => expect(document.activeElement).toBe(target));
    expect(screen.queryByText("Title of T-KQ51")).toBeNull();
  },
);

test.each([
  {
    relation: "parent",
    shared: {
      parent: { reference: "T-KQ4", title: "Parent A", trashed: false },
    },
    other: {
      parent: { reference: "T-KQ5", title: "Parent B", trashed: false },
    },
    expected: ["Subticket of T-KQ4", "Subticket of T-KQ5"],
  },
  {
    relation: "project",
    shared: { project_id: "web" },
    other: { project_id: "api" },
    expected: ["Website", "API"],
  },
])(
  "List hides shared $relation labels and keeps them when rows differ",
  async ({ shared, other, expected }) => {
    members = [
      ticket("T-KQ1", "Todo", "p1", shared),
      ticket("T-KQ2", "Todo", "p1", shared),
      ticket("T-KQ6", "Todo", "p2", shared),
      ticket("T-KQ7", "Todo", "p2", other),
    ];
    render(<App />);
    await openPlan("Launch");
    const launch = await screen.findByRole("region", { name: "Launch" });
    expect(await within(launch).findByText("Title of T-KQ2")).toBeTruthy();
    expect(within(launch).queryAllByText(expected[0]!)).toHaveLength(0);

    await openPlan("Beta");
    const beta = await screen.findByRole("region", { name: "Beta" });
    expect(await within(beta).findByText("Title of T-KQ7")).toBeTruthy();
    for (const label of expected)
      expect(within(beta).getByText(label)).toBeTruthy();
  },
);

test("Flow names its first two columns and shows Later only when it has work", async () => {
  const blockedBy = (reference: string): Partial<Ticket> => ({
    availability: "Blocked",
    prerequisites: [
      {
        reference,
        title: `Title of ${reference}`,
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
    ],
  });
  members = [
    ticket("T-KQ1", "Todo", "p1"),
    ticket("T-KQ2", "Todo", "p1", blockedBy("T-KQ1")),
    ticket("T-KQ3", "Todo", "p2"),
    ticket("T-KQ4", "Todo", "p2", blockedBy("T-KQ3")),
    ticket("T-KQ5", "Todo", "p2", blockedBy("T-KQ4")),
  ];
  render(<App />);
  await openPlan("Launch", "Flow");
  let flow = await screen.findByRole("region", { name: "Plan Flow" });
  await within(flow).findByRole("button", { name: /T-KQ2/ });
  const headings = () =>
    within(flow)
      .getAllByRole("heading", { level: 2 })
      .map((item) => item.textContent);
  expect(headings()).toEqual(["Can start", "After one step"]);
  expect(
    within(within(flow).getByRole("region", { name: "Can start" })).getByRole(
      "button",
      { name: /T-KQ1/ },
    ),
  ).toBeTruthy();
  expect(
    within(
      within(flow).getByRole("region", { name: "After one step" }),
    ).getByRole("button", { name: /T-KQ2/ }),
  ).toBeTruthy();

  await openPlan("Beta", "Flow");
  flow = await screen.findByRole("region", { name: "Plan Flow" });
  const later = await within(flow).findByRole("region", { name: "Later" });
  expect(within(later).getByRole("button", { name: /T-KQ5/ })).toBeTruthy();
  expect(headings()).toEqual(["Can start", "After one step", "Later"]);
});
