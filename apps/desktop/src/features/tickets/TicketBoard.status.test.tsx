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
import {
  bridgeDefault,
  sidebarCountsFixture,
  unknownCommands,
} from "@/test/bridge-defaults";
import { compactFixture } from "@/test/ticket-row-fixtures";
import { deferred } from "@/lib/workspace-reads/test-support";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
beforeAll(async () => {
  await preloadAllLazyViews();
});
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

const status = (name: string, kind: string, isDefault = true) => ({
  id: name.toLowerCase(),
  name,
  kind,
  color: "teal",
  default: isDefault,
});
const statuses = [
  status("Idea", "Todo"),
  status("Drafting", "In progress"),
  status("Scheduled", "In progress", false),
  status("Published", "Done"),
];
const project = {
  id: "press",
  name: "Press kit",
  path: "/press",
  paths: ["/press"],
  statuses,
};

const vault = { id: "vault", name: "Vault", path: "/vault", paths: ["/vault"] };

let saved: Ticket[];
let workspaceConfigured: boolean;
let sharingProject: boolean;
let sharingAll: boolean;
let readWorkspaceStatuses: () => typeof statuses | Promise<typeof statuses>;
function ticket(n: number, kind: string, own?: string): Ticket {
  const named = statuses.find((item) => item.name === own);
  return {
    id: String(n),
    local_number: n,
    reference: `T-KQ${n}`,
    title: `Ticket ${n}`,
    body: "",
    status: kind,
    ...(named && {
      project_status: { id: named.id, name: named.name, color: named.color },
    }),
    trashed: false,
    tags: [],
    project_id: workspaceConfigured && !sharingProject ? null : "press",
    plan_id: null,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
  };
}
const matching = (filter: FindFilter) =>
  saved.filter(
    (item) =>
      (!filter.project || item.project_id === filter.project) &&
      (!filter.unlinked || item.project_id === null) &&
      (!filter.status || item.status === filter.status) &&
      (!filter.project_statuses?.length ||
        filter.project_statuses.includes(item.project_status?.id ?? "")) &&
      (!filter.board_unmapped_status ||
        !statuses.some(({ id }) => id === item.project_status?.id)),
  );
function counts(filter: FindFilter) {
  const found = matching(filter);
  const of = (kind: string) =>
    found.filter((item) => item.status === kind).length;
  return {
    total: found.length,
    todo: of("Todo"),
    in_progress: of("In progress"),
    in_review: of("In review"),
    done: of("Done"),
    canceled: 0,
    duplicate: 0,
    ...((sharingAll || filter.project || filter.unlinked) && {
      project_statuses: Object.fromEntries(
        statuses.map((item) => [
          item.id,
          found.filter((one) => one.project_status?.id === item.id).length,
        ]),
      ),
    }),
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  workspaceConfigured = false;
  sharingProject = false;
  sharingAll = false;
  readWorkspaceStatuses = () => (workspaceConfigured ? statuses : []);
  saved = [ticket(1, "In progress", "Drafting"), ticket(2, "In review")];
  bridge.invoke.mockReset();
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        filter?: FindFilter;
        reference?: string;
        withContinuation?: boolean;
        patch?: { status: string; project_status?: string };
      },
    ) => {
      if (command === "workspace_change_token") return 0;
      if (command === "sidebar_counts") return sidebarCountsFixture(saved);
      if (command === "workspace_status_columns")
        return readWorkspaceStatuses();
      if (command === "board_status_layout" && sharingAll)
        return { scope: "workspace", columns: statuses };
      if (command === "list_projects")
        return [
          sharingProject
            ? {
                ...project,
                name: "Sharing Project",
                statuses: [],
                status_source: "workspace",
              }
            : workspaceConfigured
              ? { ...project, statuses: [] }
              : project,
          sharingAll ? { ...vault, status_source: "workspace" } : vault,
        ];
      if (command === "list_plans") return [];
      const filter = args?.filter;
      if (command === "find_ticket_rows" && filter) {
        const rows = matching(filter).map((item) => ({
          ...compactFixture(item),
          project_status: item.project_status,
        }));
        return args.withContinuation ? { rows, next_offset: null } : rows;
      }
      if (command === "count_tickets" && filter) return counts(filter);
      const found = saved.find((item) => item.reference === args?.reference);
      if (command === "show_ticket") return found;
      if (command === "change_ticket" && found) {
        const patch = args!.patch!;
        const own = statuses.find((item) =>
          patch.project_status
            ? item.id === patch.project_status
            : item.kind === patch.status && item.default,
        );
        const next = ticket(found.local_number!, patch.status, own?.name);
        saved = saved.map((item) => (item === found ? next : item));
        return next;
      }
      if (command === "create_ticket") return ticket(3, "In progress");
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
const columnNames = () =>
  [...document.querySelectorAll("[data-board-status]")].map((element) =>
    element.getAttribute("aria-label")!.replace(/ column$/, ""),
  );
const changes = () =>
  bridge.invoke.mock.calls
    .filter(([command]) => command === "change_ticket")
    .map(([, args]) => (args as { patch: object }).patch);

async function openBoard() {
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  await settle();
}
/** Holds T-KQ1 over the named column, the columns side by side 300 px wide. */
function hold(name: string) {
  const board = screen.getByRole("region", { name: "Ticket status board" });
  board.getBoundingClientRect = () => new DOMRect(0, 0, 3600, 600);
  [...board.querySelectorAll<HTMLElement>("[data-board-status]")].forEach(
    (element, index) => {
      element.getBoundingClientRect = () =>
        new DOMRect(index * 300, 0, 300, 600);
    },
  );
  const card = screen.getByRole("button", { name: /T-KQ1\b.*Ticket 1/ });
  const pointer = { pointerId: 1, pointerType: "mouse", clientY: 100 };
  const clientX = columnNames().indexOf(name) * 300 + 100;
  fireEvent.pointerDown(card, { ...pointer, button: 0, clientX: 100 });
  fireEvent.pointerMove(window, { ...pointer, clientX });
  return async () => {
    fireEvent.pointerUp(window, { ...pointer, clientX });
    await settle(20);
  };
}

const scopes = ["Press kit", "No project", "Sharing Project", "All tickets"];
test.each(scopes)("the %s Board uses named statuses", async (scope) => {
  if (scope !== "Press kit") {
    sharingAll = scope === "All tickets";
    sharingProject = scope === "Sharing Project" || sharingAll;
    workspaceConfigured = true;
    saved = [ticket(1, "In progress", "Drafting"), ticket(2, "In review")];
    if (scope === "Sharing Project")
      saved.push({ ...ticket(3, "In progress", "Drafting"), project_id: null });
  }
  await openBoard();
  fireEvent.click(
    screen.getByRole("button", { name: new RegExp(`^${scope}`) }),
  );
  await settle(20);

  // In review has no status of its own: it has a column while a ticket is there.
  expect(columnNames()).toEqual([
    "Idea",
    "Drafting",
    "Scheduled",
    "In review",
    "Published",
    "Canceled",
    "Duplicate",
  ]);
  expect(
    within(column("Drafting")).getByLabelText("1 matching tickets"),
  ).toBeTruthy();
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "workspace_status_columns",
    ),
  ).toHaveLength(1);
  // The column names say the status, so the cards don't.
  expect(document.querySelector(".board-card-own")).toBeNull();

  await hold("Scheduled")();
  expect(changes()).toEqual([
    {
      status: "In progress",
      expected_status: "In progress",
      project_status: "scheduled",
      expected_project_status: "drafting",
    },
  ]);
  expect(within(column("Scheduled")).getByText("Ticket 1")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await settle(20);
  expect(changes()[1]).toEqual({
    status: "In progress",
    expected_status: "In progress",
    project_status: "drafting",
    expected_project_status: "scheduled",
  });
  expect(within(column("Drafting")).getByText("Ticket 1")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Add Scheduled ticket" }));
  await settle(20);
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("Scheduled")).toBeTruthy();
  fireEvent.change(within(dialog).getByRole("textbox", { name: "Title" }), {
    target: { value: "Plan the sale" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: /^Create/ }));
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith(
    "create_ticket",
    expect.objectContaining({
      status: "In progress",
      projectStatus: "scheduled",
      projectId: scope === "No project" || sharingAll ? null : "press",
    }),
  );
});

test("No project waits for Workspace statuses and retries after a failed read", async () => {
  workspaceConfigured = true;
  saved = [ticket(1, "In progress", "Drafting")];
  const pending = deferred<typeof statuses>();
  readWorkspaceStatuses = vi
    .fn(async () => statuses)
    .mockImplementationOnce(() => pending.promise);
  await openBoard();
  fireEvent.click(screen.getByRole("button", { name: "No project" }));
  await settle(20);
  expect(columnNames()).toEqual([]);
  expect(bridge.invoke.mock.calls).not.toContainEqual([
    "find_ticket_rows",
    expect.objectContaining({
      withContinuation: true,
      filter: expect.objectContaining({ unlinked: true }),
    }),
  ]);

  pending.reject(new Error("The status catalog is temporarily unavailable"));
  await settle(20);
  expect(screen.getByText(/Couldn.t load Workspace statuses/)).toBeTruthy();
  expect(columnNames()).toEqual([]);
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle(20);
  expect(within(column("Drafting")).getByText("Ticket 1")).toBeTruthy();
});

test.each(["Project", "Workspace"])(
  "a mixed Board shows the %s status and drop target",
  async (owner) => {
    if (owner === "Workspace") {
      workspaceConfigured = true;
      saved = [
        ticket(1, "In progress", "Drafting"),
        { ...ticket(2, "In review"), project_id: "vault" },
      ];
    }
    await openBoard();
    expect(columnNames()).toEqual([
      "Todo",
      "In progress",
      "In review",
      "Done",
      "Canceled",
      "Duplicate",
    ]);
    const own = () =>
      [...document.querySelectorAll(".board-card-own")].map(
        (element) => element.textContent,
      );
    expect(own()).toEqual(["Drafting"]);

    const drop = hold("Done");
    expect(own()).toContain("Drafting → Published");
    expect(
      screen.getByText("Drop to change status to Published."),
    ).toBeTruthy();
    await drop();
    expect(changes()).toEqual([
      {
        status: "Done",
        expected_status: "In progress",
        expected_project_status: "drafting",
      },
    ]);
    // Undo restores the status the ticket left, not the kind's default.
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await settle(20);
    expect(changes()[1]).toEqual({
      status: "In progress",
      expected_status: "Done",
      project_status: "drafting",
      expected_project_status: "published",
    });
  },
);

test("the card’s status menu offers Workspace statuses for a ticket without a Project", async () => {
  workspaceConfigured = true;
  saved = [ticket(1, "In progress", "Drafting")];
  await openBoard();
  fireEvent.keyDown(
    screen.getByRole("button", { name: /^Change status of T-KQ1/ }),
    { key: "Enter" },
  );
  await settle(20);
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Scheduled" }));
  await settle(20);
  expect(changes()).toEqual([
    {
      status: "In progress",
      expected_status: "In progress",
      project_status: "scheduled",
      expected_project_status: "drafting",
    },
  ]);
});

test.each([
  ["several Projects", false],
  ["one Project", true],
  ["sharing Projects", false],
])(
  "S and a number move a card within its kind on the Board of %s",
  async (scope, one) => {
    if (scope === "sharing Projects") {
      workspaceConfigured = true;
      sharingProject = true;
      sharingAll = true;
    }
    await import("@/app/CommandPalette"); // loaded before S, as the app's warm-up does
    await openBoard();
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await settle(500);
    if (one) {
      fireEvent.click(screen.getByRole("button", { name: /^Press kit/ }));
      await settle(20);
    }
    const card = screen.getByRole("button", { name: /T-KQ1\b.*Ticket 1/ });
    card.focus();
    fireEvent.keyDown(card, { key: "s" });
    await settle(20);
    const choices = screen
      .getAllByRole("option")
      .map((option) => option.textContent ?? "");
    const number =
      choices.findIndex((name) => name.startsWith("Scheduled")) + 1;
    fireEvent.keyDown(screen.getByRole("combobox"), { key: String(number) });
    await settle(20);
    expect(changes()).toEqual([
      {
        status: "In progress",
        project_status: "scheduled",
        expected_project_status: "drafting",
      },
    ]);
  },
);

test("a kept draft of another Project sends no status of the column's", async () => {
  saved.push({ ...ticket(4, "Todo"), project_id: "vault" });
  await openBoard();
  fireEvent.click(screen.getByRole("button", { name: /^Vault/ }));
  await settle(20);
  fireEvent.click(screen.getByRole("button", { name: "Add Todo ticket" }));
  await settle(20);
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Plan the sale" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await settle(1000);

  fireEvent.click(screen.getByRole("button", { name: /^Press kit/ }));
  await settle(20);
  fireEvent.click(screen.getByRole("button", { name: "Add Scheduled ticket" }));
  await settle(20);
  const dialog = screen.getByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name: /^Create/ }));
  await settle(20);
  const sent = bridge.invoke.mock.calls.find(
    ([command]) => command === "create_ticket",
  )![1] as Record<string, unknown>;
  expect(sent).toMatchObject({ status: "In progress", projectId: "vault" });
  expect(sent.projectStatus).toBeUndefined();
});

async function openPressBoard() {
  await openBoard();
  fireEvent.click(screen.getByRole("button", { name: /^Press kit/ }));
  await settle(20);
}
/** Answers the bridge as before, except where `answer` says. */
function answering(
  answer: (command: string, filter?: FindFilter) => Promise<unknown> | null,
) {
  const usual = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    (command: string, args?: { filter?: FindFilter }) =>
      answer(command, args?.filter) ?? usual(command, args),
  );
}
const unanswered = (command: string) =>
  command === "change_ticket" ? new Promise<never>(() => {}) : null;

test("Filters counts a Project's own statuses on its Board", async () => {
  await openPressBoard();
  const flush = () => settle(20);
  fireEvent.keyDown(screen.getByRole("button", { name: /^Filters/ }), {
    key: "Enter",
  });
  await flush();
  fireEvent.keyDown(screen.getByRole("menuitem", { name: /^Status/ }), {
    key: "ArrowRight",
  });
  await flush();
  expect(
    screen.getByRole("menuitemradio", { name: /^Drafting/ }).textContent,
  ).toBe("Drafting1");
});

test("a column that failed to load stays, with its Retry", async () => {
  answering((command, filter) =>
    command === "find_ticket_rows" && filter?.status === "In review"
      ? Promise.reject({ code: "failed", message: "no" })
      : null,
  );
  // Its count is unknown, too: the counts fail with it.
  answering((command) =>
    command === "count_tickets"
      ? Promise.reject({ code: "failed", message: "no" })
      : null,
  );
  await openPressBoard();
  expect(
    within(column("In review")).getByRole("button", { name: /Retry/ }),
  ).toBeTruthy();
});

test("a card moved across kinds drops the status it left at once", async () => {
  answering(unanswered);
  await openBoard();
  await hold("Done")();
  expect(within(column("Done")).getByText("Ticket 1")).toBeTruthy();
  expect(column("Done").querySelector(".board-card-own")).toBeNull();
});

test("on a sorted Board a moved card stands first until the column is read", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({
      ticketSort: { press: { by: "due", name: "Due", descending: false } },
    }),
  );
  saved.push(ticket(5, "In progress", "Scheduled"));
  answering((command) =>
    command === "list_projects"
      ? Promise.resolve([
          {
            ...project,
            fields: [
              {
                id: "due",
                name: "Due",
                type: "date",
                on_cards: false,
                types: [],
                options: [],
              },
            ],
          },
          vault,
        ])
      : unanswered(command),
  );
  await openPressBoard();
  await hold("Scheduled")();
  const cards = [
    ...column("Scheduled").textContent!.matchAll(/Ticket \d/g),
  ].map(([name]) => name);
  expect([...new Set(cards)]).toEqual(["Ticket 1", "Ticket 5"]);
});

test("a waiting ticket has one lane even when a workflow has a step of the same name", async () => {
  const useFixture = bridge.invoke.getMockImplementation()!;
  const waiting = {
    id: "3e080ae5-dc6d-57cf-af73-01430aa6bbdb",
    name: "Needs info",
    kind: "Todo",
    color: "orange",
    default: false,
  };
  const custom = { ...waiting, id: "custom-question", color: "teal" };
  saved = [
    { ...ticket(1, "Todo"), project_status: waiting },
    { ...ticket(2, "Todo"), project_status: custom },
  ];
  const layout = {
    scope: "kinds",
    columns: [],
    filter_statuses: [custom],
    waiting,
  };
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "board_status_layout") return layout;
    if (command === "count_tickets")
      return {
        ...counts((args as { filter: FindFilter }).filter),
        layout,
        project_statuses: { [waiting.id]: 1, [custom.id]: 1 },
      };
    if (command === "find_ticket_rows") {
      const { filter, withContinuation } = args as {
        filter: FindFilter & { board_kind?: string };
        withContinuation?: boolean;
      };
      if (filter.board_kind) {
        const rows = matching(filter)
          .filter(
            (row) =>
              row.status === filter.board_kind &&
              row.project_status?.id !== waiting.id,
          )
          .map((item) => ({
            ...compactFixture(item),
            project_status: item.project_status,
          }));
        return withContinuation ? { rows, next_offset: null } : rows;
      }
    }
    return useFixture(command, args);
  });
  await openBoard();
  expect(
    within(column("Todo")).getByRole("button", { name: /T-KQ2\b.*Ticket 2/ }),
  ).toBeTruthy();
  expect(
    within(column("Todo")).queryByRole("button", { name: /T-KQ1\b.*Ticket 1/ }),
  ).toBeNull();
  expect(
    within(column("Needs info")).getByRole("button", {
      name: /T-KQ1\b.*Ticket 1/,
    }),
  ).toBeTruthy();
  expect(
    within(column("Needs info")).queryByRole("button", {
      name: /Add Needs info ticket/,
    }),
  ).toBeNull();
});
