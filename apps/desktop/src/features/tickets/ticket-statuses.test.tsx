// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import { preloadAllLazyViews } from "@/app/lazy-view";
import type { FindFilter, Ticket } from "@/lib/api/client";
import { EVERYDAY_WORKFLOW_ID } from "@/lib/api/workflow-contract";
import { deferred } from "@/lib/workspace-reads/test-support";
import {
  bridgeDefault,
  sidebarCountsFixture,
  unknownCommands,
} from "@/test/bridge-defaults";
import { compactFixture } from "@/test/ticket-row-fixtures";
import { chooseFilter } from "@/test/filters";
import { openMenu, openNewTicket } from "@/app/app-test-harness";
import { ReceiptRow } from "@/features/chats/ReceiptRow";
import { changeLine } from "@/features/chats/model";
import { TicketNavigation } from "@/features/tickets/navigation";
import { summarize } from "./inboxModel";

// Named statuses outside their Board.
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
let workspaceStatuses: typeof statuses;
let sharingProject: boolean;
let builtInProject: boolean;
let retainedStatusNames: Record<string, string>;
let sharedBoard: boolean;
let boardScope: string;
let vaultArchived: boolean;
let token = 0;
let failStatusCatalog: boolean;
let pendingCatalog: Promise<void> | undefined;
let failLayout: boolean;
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
    project_id: "press",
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
        !workspaceStatuses.some(({ id }) => id === item.project_status?.id)),
  );
function kindCounts(items: Ticket[]) {
  const of = (kind: string) =>
    items.filter((item) => item.status === kind).length;
  return {
    total: items.length,
    todo: of("Todo"),
    in_progress: of("In progress"),
    in_review: of("In review"),
    done: of("Done"),
    canceled: 0,
    duplicate: 0,
  };
}
function counts(filter: FindFilter) {
  const found = matching(filter);
  return {
    ...kindCounts(found),
    ...(sharedBoard &&
      !filter.project &&
      !filter.unlinked && {
        layout: { scope: boardScope, columns: workspaceStatuses },
        unmapped_statuses: kindCounts(
          found.filter(
            ({ project_status }) =>
              !workspaceStatuses.some(({ id }) => id === project_status?.id),
          ),
        ),
      }),
    ...((filter.project || filter.unlinked || sharedBoard) && {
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
  project.statuses = statuses;
  workspaceStatuses = [];
  sharingProject = false;
  builtInProject = false;
  retainedStatusNames = {};
  sharedBoard = false;
  boardScope = "workspace";
  vaultArchived = false;
  failStatusCatalog = false;
  pendingCatalog = undefined;
  failLayout = false;
  saved = [
    ticket(1, "In progress", "Drafting"),
    ticket(2, "In review"),
    ticket(3, "In progress", "Scheduled"),
    ticket(4, "Todo", "Idea"),
  ];
  bridge.invoke.mockReset();
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        filter?: FindFilter;
        reference?: string;
        withContinuation?: boolean;
        patch?: { status: string; project_status?: string };
        references?: string[];
        status?: string;
        projectId?: string | null;
      },
    ) => {
      if (command === "workspace_change_token") return token;
      if (command === "sidebar_counts") return sidebarCountsFixture(saved);
      if (command === "workspace_status_columns") {
        if (failStatusCatalog) throw new Error("Catalog unavailable");
        if (pendingCatalog) await pendingCatalog;
        return workspaceStatuses;
      }
      if (command === "board_status_layout") {
        if (failLayout) throw new Error("Layout unavailable");
        return sharedBoard
          ? { scope: boardScope, columns: workspaceStatuses }
          : { scope: "kinds", columns: [] };
      }
      if (command === "list_projects")
        return [
          sharingProject
            ? {
                ...project,
                statuses: [],
                status_source: "workspace",
                retained_status_names: retainedStatusNames,
              }
            : builtInProject
              ? { ...project, statuses: [], status_source: "built_in" }
              : project,
          vaultArchived
            ? { ...vault, archived: true, status_source: "private" }
            : sharedBoard
              ? { ...vault, status_source: "workspace" }
              : vault,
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
        if (!patch.status) {
          const moved = { ...found, project_id: "vault" };
          delete moved.project_status;
          saved = saved.map((item) => (item === found ? moved : item));
          return moved;
        }
        const own = statuses.find((item) =>
          patch.project_status
            ? item.id === patch.project_status
            : item.kind === patch.status && item.default,
        );
        const next = {
          ...ticket(found.local_number!, patch.status, own?.name),
          project_id: found.project_id,
        };
        saved = saved.map((item) => (item === found ? next : item));
        return next;
      }
      if (command === "create_ticket")
        return {
          ...ticket(6, "In progress", "Scheduled"),
          project_id: args?.projectId ?? null,
        };
      if (command === "find_tickets_with_updates") return [];
      if (command === "bulk_status")
        return saved.filter((item) =>
          args!.references!.includes(item.reference),
        );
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
const changes = () =>
  bridge.invoke.mock.calls
    .filter(([command]) => command === "change_ticket")
    .map(([, args]) => (args as { patch: object }).patch);
const open = async (project?: RegExp) => {
  render(<App />);
  await settle();
  if (project) fireEvent.click(screen.getByRole("button", { name: project }));
  await settle(20);
};
const scopes = ["Press kit", "No project", "Sharing Project"];
function statusScope(scope: string) {
  if (scope !== "Press kit") {
    project.statuses = [];
    workspaceStatuses = statuses;
    sharingProject = scope === "Sharing Project";
    if (!sharingProject)
      saved = saved.map((item) => ({ ...item, project_id: null }));
  }
  return sharingProject ? /^Press kit/ : new RegExp(`^${scope}`);
}
const groups = () =>
  [...document.querySelectorAll(".ticket-group-header")].map((element) =>
    element.textContent!.replace(/\d.*$/, ""),
  );
const ownWords = () =>
  [...document.querySelectorAll(".ticket-row-own")].map(
    (element) => element.textContent,
  );

test.each(scopes)("the %s list groups by named status", async (scope) => {
  await open(statusScope(scope));
  expect(groups()).toEqual(["Drafting", "Scheduled", "In review", "Idea"]);
  // The headers say the status, so the rows don't.
  expect(ownWords()).toEqual([]);
});

test("a list of several Projects groups by kind and names a differing status after the title", async () => {
  await open();
  expect(ownWords().sort()).toEqual(["Drafting", "Idea", "Scheduled"]);
});

test("All tickets shares named groups and exposes its exact status filter", async () => {
  sharingProject = true;
  sharedBoard = true;
  workspaceStatuses = statuses;
  await open();

  expect(groups()).toEqual(["Drafting", "Scheduled", "In review", "Idea"]);
  expect(ownWords()).toEqual([]);
  await chooseFilter("Status", "Scheduled");
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith(
    "find_ticket_rows",
    expect.objectContaining({
      filter: expect.objectContaining({ project_statuses: ["scheduled"] }),
    }),
  );
  expect(document.querySelectorAll("[data-ticket-reference]")).toHaveLength(1);

  // A Project keeps the built-ins. The exact filter stays visible but stops
  // narrowing results until every Project shares the Workspace statuses again.
  sharedBoard = false;
  token++;
  await settle(2100);
  const chips = screen.getByLabelText("Active filters");
  expect(chips.textContent).toContain("Scheduled");
  expect(chips.textContent).toContain("Unavailable in this view");
  expect(document.querySelectorAll("[data-ticket-reference]")).toHaveLength(4);
  expect(groups()).toEqual(["In progress", "In review", "Todo"]);
  sharedBoard = true;
  token++;
  await settle(2100);
  expect(screen.getByLabelText("Active filters").textContent).not.toContain(
    "Unavailable in this view",
  );
  expect(document.querySelectorAll("[data-ticket-reference]")).toHaveLength(1);
});

test("a list on one Workflow's steps offers no Add where the ticket could not start", async () => {
  sharingProject = true;
  sharedBoard = true;
  boardScope = "workflow";
  workspaceStatuses = statuses;
  await open();

  expect(groups()).toContain("Scheduled");
  expect(
    screen.queryByRole("button", { name: "Add Scheduled ticket" }),
  ).toBeNull();
});

test.each(["private", "built-in", "Workspace"])(
  "a Project's saved status pauses after switching to %s and resumes when reopened",
  async (destination) => {
    const privateStatus = destination === "Workspace";
    const workspaceChoices = statuses.map((item) => ({
      ...item,
      id: `workspace-${item.id}`,
    }));
    workspaceStatuses = workspaceChoices;
    sharingProject = !privateStatus;
    const original = saved;
    const shared = original.map((item) =>
      item.project_status
        ? {
            ...item,
            project_status: {
              ...item.project_status,
              id: `workspace-${item.project_status.id}`,
            },
          }
        : item,
    );
    saved = privateStatus ? original : shared;
    await open(/^Press kit/);
    await chooseFilter("Status", "Scheduled");
    await settle(20);
    const rows = () => document.querySelectorAll("[data-ticket-reference]");
    expect(rows()).toHaveLength(1);

    sharingProject = privateStatus;
    builtInProject = destination === "built-in";
    retainedStatusNames = privateStatus ? { scheduled: "Scheduled" } : {};
    saved = privateStatus ? shared : original;
    token++;
    await settle(2100);
    const chips = screen.getByLabelText("Active filters");
    expect(chips.textContent).toContain("Scheduled");
    expect(chips.textContent).toContain("Unavailable in this view");
    expect(rows()).toHaveLength(4);

    fireEvent.click(screen.getByRole("button", { name: /^Vault/ }));
    await settle(20);
    fireEvent.click(screen.getByRole("button", { name: /^Press kit/ }));
    await settle(20);
    expect(screen.getByLabelText("Active filters").textContent).toContain(
      "Unavailable in this view",
    );
    sharingProject = !privateStatus;
    builtInProject = false;
    saved = privateStatus ? original : shared;
    token++;
    await settle(2100);
    expect(screen.getByLabelText("Active filters").textContent).not.toContain(
      "Unavailable in this view",
    );
    expect(rows()).toHaveLength(1);
  },
);

test("the sharing All tickets Board moves and creates tickets by exact status", async () => {
  sharingProject = true;
  sharedBoard = true;
  workspaceStatuses = statuses;
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  await open();
  const scheduled = () =>
    within(screen.getByRole("region", { name: "Scheduled column" }));
  expect(scheduled().getByRole("button", { name: /^T-KQ3/ })).toBeTruthy();
  expect(scheduled().queryByRole("button", { name: /^T-KQ1/ })).toBeNull();

  const mover = screen.getByRole("button", { name: /^Change status of T-KQ1/ });
  fireEvent.keyDown(mover, { key: "Enter" });
  await settle(20);
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Scheduled" }));
  await settle(20);
  expect(changes()[0]).toMatchObject({
    status: "In progress",
    project_status: "scheduled",
    expected_project_status: "drafting",
  });
  expect(scheduled().getByRole("button", { name: /^T-KQ1/ })).toBeTruthy();

  fireEvent.click(
    scheduled().getByRole("button", { name: "Add Scheduled ticket" }),
  );
  await settle(20);
  const dialog = within(screen.getByRole("dialog", { name: "New ticket" }));
  expect(
    dialog.getByRole("button", { name: "Status: Scheduled" }),
  ).toBeTruthy();
  fireEvent.change(dialog.getByRole("textbox", { name: "Title" }), {
    target: { value: "Prepare the reel" },
  });
  fireEvent.click(dialog.getByRole("button", { name: "Create ticket" }));
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith(
    "create_ticket",
    expect.objectContaining({
      title: "Prepare the reel",
      projectId: null,
      status: "In progress",
      projectStatus: "scheduled",
    }),
  );
});

test("a sharing All Board keeps archived private tickets in their fallback column", async () => {
  sharingProject = true;
  sharedBoard = true;
  vaultArchived = true;
  workspaceStatuses = statuses;
  saved.push({
    ...ticket(5, "In progress"),
    project_id: vault.id,
    project_status: { id: "private-writing", name: "Writing", color: "teal" },
  });
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  await open();
  const fallback = within(
    screen.getByRole("region", { name: "In progress column" }),
  );
  expect(fallback.getAllByRole("button", { name: /^T-KQ\d+\D/ })).toHaveLength(
    1,
  );
  expect(
    within(fallback.getByRole("button", { name: /^T-KQ5\D/ })).getByText(
      "Writing",
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Drafting column" })).getByRole(
      "button",
      { name: /^T-KQ1\D/ },
    ),
  ).toBeTruthy();
  expect(
    fallback.queryByRole("button", { name: "Add In progress ticket" }),
  ).toBeNull();

  const board = screen.getByRole("region", { name: "Ticket status board" });
  board.getBoundingClientRect = () => new DOMRect(0, 0, 3600, 600);
  const columns = [
    ...board.querySelectorAll<HTMLElement>("[data-board-status]"),
  ];
  columns.forEach((element, index) => {
    element.getBoundingClientRect = () => new DOMRect(index * 300, 0, 300, 600);
  });
  const from = within(
    screen.getByRole("region", { name: "Drafting column" }),
  ).getByRole("button", { name: /^T-KQ1\D/ });
  const pointer = { pointerId: 1, pointerType: "mouse", clientY: 100 };
  const targetX =
    100 +
    columns.indexOf(
      screen.getByRole("region", { name: "In progress column" }),
    ) *
      300;
  fireEvent.pointerDown(from, { ...pointer, button: 0, clientX: 100 });
  fireEvent.pointerMove(window, { ...pointer, clientX: targetX });
  expect(fallback.getByText("Can't move here")).toBeTruthy();
  fireEvent.pointerUp(window, { ...pointer, clientX: targetX });
  await settle(20);
  expect(changes()).toEqual([]);

  fireEvent.keyDown(screen.getByRole("button", { name: "Filters" }), {
    key: "Enter",
  });
  fireEvent.keyDown(screen.getByRole("menuitem", { name: /^Status/ }), {
    key: "ArrowRight",
  });
  const option = screen.getByRole("menuitemradio", { name: /^In progress/ });
  expect(option.textContent).toBe("In progress (all statuses)3");
  fireEvent.click(option);
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith(
    "count_tickets",
    expect.objectContaining({
      filter: expect.objectContaining({ status: "In progress" }),
    }),
  );
  expect(
    within(board).getAllByRole("button", { name: /^T-KQ\d+\D/ }),
  ).toHaveLength(3);
});

test.each(scopes)(
  "a ticket in %s changes and undoes named status",
  async (scope) => {
    await open(statusScope(scope));
    fireEvent.click(
      document.querySelector<HTMLElement>(`[data-ticket-reference="T-KQ1"]`)!,
    );
    await settle(20);
    fireEvent.click(screen.getByRole("button", { name: "Status: Drafting" }));
    await settle(20);
    expect(
      screen.getAllByRole("option").map((option) => option.textContent),
    ).toEqual(
      expect.arrayContaining(["Idea", "Drafting", "Scheduled", "Published"]),
    );
    // Its own status is the one marked.
    expect(
      screen.getByRole("option", { name: "Drafting" }).innerHTML,
    ).toContain("choice-check");
    fireEvent.click(screen.getByRole("option", { name: "Scheduled" }));
    await settle(20);
    // The same kind, another status: still a change.
    expect(changes()[0]).toMatchObject({
      status: "In progress",
      project_status: "scheduled",
      expected_project_status: "drafting",
    });
    expect(
      screen.getByRole("button", { name: "Status: Scheduled" }),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await settle(20);
    expect(changes()[1]).toMatchObject({
      status: "In progress",
      project_status: "drafting",
      expected_project_status: "scheduled",
    });
  },
);

test.each(scopes)("bulk edit in %s offers named statuses", async (scope) => {
  await open(statusScope(scope));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ4" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Scheduled" }));
  await settle(20);
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "bulk_status"),
  ).toHaveLength(1);
  expect(bridge.invoke).toHaveBeenCalledWith(
    "bulk_status",
    expect.objectContaining({
      references: ["T-KQ1", "T-KQ4"],
      status: "In progress",
      projectStatus: "scheduled",
      expected: { "T-KQ1": "drafting", "T-KQ4": "idea" },
    }),
  );
});

test("tickets of several Projects are offered the kinds", async () => {
  saved.push({ ...ticket(5, "Todo"), project_id: "vault" });
  await open();
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ5" }));
  openMenu("Status of selected tickets");
  expect(screen.queryByRole("menuitem", { name: "Scheduled" })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: "In review" }));
  await settle(20);
  const [, args] = bridge.invoke.mock.calls.find(
    ([command]) => command === "bulk_status",
  )!;
  expect(args).toMatchObject({
    references: ["T-KQ1", "T-KQ5"],
    status: "In review",
    expected: { "T-KQ1": "drafting" },
  });
  expect(args).not.toHaveProperty("projectStatus");
});

test("bulk edit offers exact Workspace statuses across sharing scopes", async () => {
  sharingProject = true;
  workspaceStatuses = statuses;
  saved[3] = { ...saved[3]!, project_id: null };
  await open();
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ4" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Scheduled" }));
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith(
    "bulk_status",
    expect.objectContaining({
      references: ["T-KQ1", "T-KQ4"],
      status: "In progress",
      projectStatus: "scheduled",
      expected: { "T-KQ1": "drafting", "T-KQ4": "idea" },
    }),
  );
});

test("a draft keeps its exact Workspace status when given a sharing Project", async () => {
  sharingProject = true;
  workspaceStatuses = statuses;
  await open();
  await openNewTicket();
  const dialog = within(screen.getByRole("dialog", { name: "New ticket" }));
  fireEvent.click(dialog.getByRole("button", { name: "Status: Idea" }));
  await settle(20);
  fireEvent.click(screen.getByRole("option", { name: "Scheduled" }));
  await settle(20);
  fireEvent.click(dialog.getByRole("button", { name: "Project: No project" }));
  await settle(20);
  fireEvent.click(screen.getByRole("option", { name: "Press kit" }));
  await settle(20);
  expect(
    dialog.getByRole("button", { name: "Status: Scheduled" }),
  ).toBeTruthy();
});

test.each([
  ["Press kit", false],
  ["No project", false],
  ["Press kit", true],
  ["No project", true],
] as const)(
  "a new ticket in %s uses its named status (from All tickets: %s)",
  async (scope, fromAll) => {
    const place = statusScope(scope);
    await open(fromAll ? undefined : place);
    await openNewTicket();
    const dialog = within(screen.getByRole("dialog", { name: "New ticket" }));
    if (fromAll && scope === "Press kit") {
      fireEvent.click(
        dialog.getByRole("button", { name: "Project: No project" }),
      );
      await settle(20);
      fireEvent.click(screen.getByRole("option", { name: "Press kit" }));
      await settle(20);
    }
    fireEvent.click(dialog.getByRole("button", { name: "Status: Idea" }));
    await settle(20);
    expect(
      screen.getAllByRole("option").map((option) => option.textContent),
    ).toEqual(["Idea", "Drafting", "Scheduled", "Published", "Canceled"]);
    fireEvent.click(screen.getByRole("option", { name: "Scheduled" }));
    await settle(20);
    fireEvent.change(dialog.getByRole("textbox", { name: "Title" }), {
      target: { value: "Film the reel" },
    });
    fireEvent.click(dialog.getByRole("button", { name: "Create ticket" }));
    await settle(20);
    expect(bridge.invoke).toHaveBeenCalledWith(
      "create_ticket",
      expect.objectContaining({
        title: "Film the reel",
        status: "In progress",
        projectStatus: "scheduled",
        projectId: scope === "No project" ? null : project.id,
      }),
    );
  },
);

test("moving to another Project says which status the ticket has now", async () => {
  const original = ticket(3, "In progress", "Scheduled");
  const moved = { ...ticket(3, "In progress"), project_id: vault.id };
  const moveRequest = {
    tickets: [original.reference],
    to: { kind: "project", id: vault.id },
  };
  const basis = "move-to-vault";
  const change = "moved-to-vault";
  const mappingKey = `${EVERYDAY_WORKFLOW_ID}:scheduled`;
  const suggested = {
    id: "builtin-0",
    name: "In progress",
    kind: "In progress",
    color: "neutral",
  };
  const fallback = bridge.invoke.getMockImplementation();
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "change_tickets") {
      if (!args.request.basis)
        return {
          kind: "asks",
          basis,
          notes: {
            stops: [],
            keeps: 0,
            dropped_fields: [],
            added_fields: [],
          },
          mappings: [
            {
              key: mappingKey,
              source: { ...original.project_status, kind: original.status },
              workflow_id: EVERYDAY_WORKFLOW_ID,
              count: 1,
              choices: [suggested],
              suggested,
            },
          ],
        };
      saved = saved.map((item) =>
        item.reference === moved.reference ? moved : item,
      );
      return { kind: "applied", change, tickets: [moved] };
    }
    if (command === "undo_change_tickets" && args.change === change) {
      saved = saved.map((item) =>
        item.reference === original.reference ? original : item,
      );
      return { tickets: [original], skipped_tickets: [] };
    }
    return fallback?.(command, args);
  });
  await open();
  fireEvent.click(
    document.querySelector<HTMLElement>(`[data-ticket-reference="T-KQ3"]`)!,
  );
  await settle(20);
  fireEvent.click(screen.getByRole("button", { name: /^Project.*Press kit/ }));
  await settle(20);
  fireEvent.click(screen.getByRole("option", { name: /Vault/ }));
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith("change_tickets", {
    requestId: expect.any(String),
    request: moveRequest,
  });
  const review = within(
    screen.getByRole("dialog", { name: "Move T-KQ3 to Vault?" }),
  );
  expect(
    review.getByRole("combobox", { name: "New status for Scheduled" })
      .textContent,
  ).toContain("In progress");
  fireEvent.click(review.getByRole("button", { name: "Move ticket" }));
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith("change_tickets", {
    requestId: expect.any(String),
    request: { ...moveRequest, basis, moves: { [mappingKey]: suggested.id } },
  });
  expect(
    screen.getByText("Moved to Vault. Scheduled is now In progress."),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith("undo_change_tickets", {
    requestId: expect.any(String),
    change,
  });
  expect(
    screen.getByRole("button", { name: "Status: Scheduled" }),
  ).toBeTruthy();
});

test.each(scopes)("the %s filter labels a deleted status", async (scope) => {
  const destination = statusScope(scope);
  vi.useRealTimers();
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: destination }));
  await user.click(await screen.findByRole("button", { name: "Filters" }));
  await user.click(await screen.findByRole("menuitem", { name: /^Status/ }));
  await user.click(
    await screen.findByRole("menuitemradio", { name: /^Scheduled/ }),
  );
  await vi.waitFor(() =>
    expect(screen.getByLabelText("Active filters").textContent).toContain(
      "Scheduled",
    ),
  );
  const rows = () => document.querySelectorAll("[data-ticket-reference]");
  await vi.waitFor(() => expect(rows()).toHaveLength(1));

  // Deleted on the Workflow page, then the list is opened again.
  await user.keyboard("{Escape}{Escape}");
  await user.click(screen.getByRole("button", { name: /^Vault/ }));
  const remaining = statuses.filter((item) => item.name !== "Scheduled");
  if (scope !== "Press kit") workspaceStatuses = remaining;
  else project.statuses = remaining;
  // The core moves its tickets to the kind's default.
  saved[2] = {
    ...ticket(3, "In progress", "Drafting"),
    project_id: saved[2]!.project_id,
  };
  token += 1;
  await user.click(screen.getByRole("button", { name: destination }));
  await vi.waitFor(
    () => {
      expect(screen.getByLabelText("Active filters").textContent).toContain(
        "Deleted",
      );
      expect(rows()).toHaveLength(4);
    },
    { timeout: 5000 },
  );
  await user.click(
    screen.getByRole("button", { name: "Remove Status filter" }),
  );
  await vi.waitFor(() => {
    expect(screen.queryByLabelText("Active filters")).toBeNull();
    expect(rows()).toHaveLength(4);
  });
});

test("a Chat's list of changes says the Project's words", () => {
  const change = {
    kind: "status" as const,
    reference: "T-KQ1",
    title: "Ticket 1",
    from: "In progress",
    to: "In progress",
    from_project_status: { id: "drafting", name: "Drafting", color: "teal" },
    to_project_status: { id: "scheduled", name: "Scheduled", color: "teal" },
  };
  expect(changeLine(change)).toBe("Moved T-KQ1 to Scheduled");
  const openTicket = vi.fn();
  render(
    <TicketNavigation value={openTicket}>
      <ReceiptRow changes={[change]} onMore={() => {}} />
    </TicketNavigation>,
  );
  const result = screen.getByRole("button", { name: "Open T-KQ1" });
  expect(result.getAttribute("aria-description")).toBe("Ticket 1, Scheduled");
  expect(within(result).getByText("Drafting → Scheduled")).toBeTruthy();
  fireEvent.click(result);
  expect(openTicket).toHaveBeenCalledExactlyOnceWith("T-KQ1", undefined);
});

test("an Inbox update says the Project's words", () => {
  const update = {
    id: 1,
    reference: "T-KQ1",
    title: "Ticket 1",
    kind: "status",
    from_value: "Todo",
    to_value: "In progress",
    timestamp: "2026-12-28T06:00:00.000Z",
    read: false,
    editing_agent: null,
  };
  expect(summarize(update)).toBe("Status Todo → In progress");
  expect(
    summarize({
      ...update,
      to_project_status: { id: "drafting", name: "Drafting", color: "teal" },
    }),
  ).toBe("Status Todo → Drafting");
});

test("the question before leaving Duplicate names the Project's status", async () => {
  await import("@/app/CommandPalette");
  saved.push({ ...ticket(5, "Duplicate"), duplicate_of: "T-KQ1" });
  await open(/^Press kit/);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await settle(500);
  const card = document.querySelector<HTMLElement>(
    `[data-ticket-reference="T-KQ5"]`,
  )!;
  card.focus();
  fireEvent.keyDown(card, { key: "s" });
  await settle(20);
  fireEvent.click(screen.getByRole("option", { name: /^Scheduled/ }));
  await settle(20);
  expect(
    screen.getByRole("heading", { name: "Change the status to Scheduled?" }),
  ).toBeTruthy();
});

test("a failed layout refresh keeps the last ticket groups and Retry refreshes the layout", async () => {
  sharingProject = true;
  sharedBoard = true;
  workspaceStatuses = statuses;
  await open();
  expect(groups()).toContain("Drafting");

  failLayout = true;
  workspaceStatuses = statuses.map((column) =>
    column.id === "drafting" ? { ...column, name: "Editing" } : column,
  );
  token++;
  await settle(2100);
  expect(groups()).toContain("Drafting");
  expect(screen.getByText(/Showing the last list/)).toBeTruthy();

  failLayout = false;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle(20);
  expect(groups()).toContain("Editing");
  expect(screen.queryByText(/Showing the last list/)).toBeNull();
});

test.each([false, true])(
  "a failed Workspace catalog refresh with named columns %s keeps the last list and can be retried",
  async (namedColumns) => {
    sharingProject = true;
    sharedBoard = true;
    workspaceStatuses = namedColumns ? statuses : [];
    await open();
    const lastGroups = groups();
    failStatusCatalog = true;
    token++;
    await settle(2100);
    expect(groups()).toEqual(lastGroups);
    expect(screen.getByText(/Showing the last list/)).toBeTruthy();

    failStatusCatalog = false;
    workspaceStatuses = statuses;
    const callsBeforeRetry = bridge.invoke.mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await settle(20);
    expect(bridge.invoke.mock.calls.slice(callsBeforeRetry)).toContainEqual([
      "workspace_status_columns",
    ]);
    expect(groups()).toContain("Drafting");
    expect(screen.queryByText(/Showing the last list/)).toBeNull();
  },
);

test("the Board retries both failed state reads while keeping its saved columns", async () => {
  sharingProject = true;
  sharedBoard = true;
  workspaceStatuses = statuses;
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  await open();
  expect(screen.getByRole("region", { name: "Scheduled column" })).toBeTruthy();

  failLayout = true;
  failStatusCatalog = true;
  token++;
  await settle(2100);
  expect(screen.getByRole("region", { name: "Scheduled column" })).toBeTruthy();

  failLayout = false;
  failStatusCatalog = false;
  const callsBeforeRetry = bridge.invoke.mock.calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle(20);
  expect(
    bridge.invoke.mock.calls
      .slice(callsBeforeRetry)
      .map(([command]) => command),
  ).toEqual(
    expect.arrayContaining(["workspace_status_columns", "board_status_layout"]),
  );
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
});

test("All tickets fetches rows and counts while the status catalog loads", async () => {
  const catalog = deferred<void>();
  pendingCatalog = catalog.promise;
  await open();
  const calls = bridge.invoke.mock.calls.slice();
  const prematureRow = screen.queryByRole("button", { name: /Ticket 1/ });
  catalog.resolve();
  await settle();
  expect(prematureRow).toBeNull();
  expect(screen.getByRole("button", { name: /Ticket 1/ })).toBeTruthy();
  expect(calls).toContainEqual(["workspace_status_columns"]);
  for (const read of ["find_ticket_rows", "count_tickets"]) {
    expect(calls).toContainEqual([
      read,
      expect.objectContaining({
        filter: expect.objectContaining({ availability: null }),
      }),
    ]);
  }
});

test("Retry recovers the Workspace catalog and List together after a failed initial read", async () => {
  sharingProject = true;
  sharedBoard = true;
  workspaceStatuses = statuses;
  failStatusCatalog = true;
  await open();
  const retry = screen.getByRole("button", { name: "Retry" });
  expect(groups()).toEqual([]);

  failStatusCatalog = false;
  fireEvent.click(retry);
  await settle(20);
  expect(groups()).toContain("Drafting");
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
});
