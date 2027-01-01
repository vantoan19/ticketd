// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import {
  StatusLineContext,
  type StatusLineMessage,
  type StatusLineRegionValue,
} from "@/components/ui/use-status-line";
import type { Ticket } from "@/lib/api/client";
import { bridgeDefault } from "@/test/bridge-defaults";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketList } from "./TicketList";
import type { RowScope } from "./ticket-row";
import type { BulkEdit } from "./useBulkEdit";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const ticket = (n: number, overrides: Partial<Ticket> = {}): Ticket => ({
  id: String(n),
  local_number: n,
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
  prerequisites: [],
  ...overrides,
});
const plans = [{ id: "e1", name: "Launch", archived: false }];
const projects = [
  { id: "p1", name: "Website", archived: false, path: null },
] as never;
const scope: RowScope = { showPlan: true, showProject: true, plans, projects };

let shown: StatusLineMessage[];
const region: StatusLineRegionValue = {
  show: (message) => void shown.push(message),
  dismiss: () => undefined,
  setInset: () => undefined,
  setAbove: () => undefined,
};
let saved: Record<string, Ticket>;
beforeAll(async () => {
  await preloadAllLazyViews();
});

beforeEach(() => {
  shown = [];
  saved = {
    "T-KQ1": ticket(1),
    "T-KQ2": ticket(2),
    "T-KQ3": ticket(3, { status: "In review" }),
  };
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      const reference = args?.reference as string | undefined;
      switch (command) {
        case "show_ticket":
          return saved[reference!];
        case "change_ticket": {
          const patch = args?.patch as Partial<Ticket>;
          saved[reference!] = { ...saved[reference!]!, ...patch };
          return saved[reference!];
        }
        case "set_trashed":
          saved[reference!] = {
            ...saved[reference!]!,
            trashed: args?.trashed as boolean,
          };
          return saved[reference!];
        case "search_tags":
          return [];
        default:
          return bridgeDefault(command, args as never);
      }
    },
  );
});
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

function bulkEdit(selection: string[]) {
  return {
    selection,
    failure: null,
    notice: "",
    noticeUndo: undefined,
    pending: false,
    bindView: vi.fn(),
    captureSelectionGuard: () => () => true,
    isCurrentView: () => true,
    toggle: vi.fn(),
    selectAll: vi.fn(),
    clearSelection: vi.fn(),
    reset: vi.fn(),
    applyStatus: vi.fn(),
    applyOrganization: vi.fn(),
    applyType: vi.fn(),
    retry: vi.fn(),
  } satisfies BulkEdit;
}

function renderList({
  selected = null,
  bulk = bulkEdit([]),
  open = vi.fn(),
}: { selected?: string | null; bulk?: BulkEdit; open?: () => void } = {}) {
  render(
    <TestReads>
      <StatusLineContext value={region}>
        <TicketList
          tickets={Object.values(saved)}
          selected={selected}
          onOpen={open}
          bulkSelection={bulk.selection}
          onToggle={bulk.toggle}
          selectable
          scope={scope}
          menu={{ projects, plans, bulk }}
        />
      </StatusLineContext>
    </TestReads>,
  );
  return { bulk, open };
}
const row = (n: number) =>
  screen.getByRole("button", {
    name: new RegExp(`T-KQ${n}Ticket ${n}`),
    hidden: true,
  });
const writes = (command: string) =>
  bridge.invoke.mock.calls.filter(([name]) => name === command);

test("a row's Type menu assigns a type to that ticket", async () => {
  const bug = { id: "bug", name: "Bug", icon: "bug", color: "red" };
  const fallback = bridge.invoke.getMockImplementation();
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "workflow_setup") {
      return {
        ticket_types: [
          {
            ...bug,
            about: "",
            description: "",
            agent_id: null,
            instructions: "",
          },
        ],
      };
    }
    if (command === "change_tickets") {
      return {
        change: "type-change",
        tickets: [{ ...saved["T-KQ1"], ticket_type: bug }],
      };
    }
    return fallback?.(command, args);
  });
  renderList();
  fireEvent.contextMenu(row(1));
  const type = await screen.findByRole("menuitem", { name: "Type" });
  fireEvent.keyDown(type, { key: "ArrowRight" });
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Bug" }));
  expect(writes("change_tickets")).toEqual([
    [
      "change_tickets",
      {
        requestId: expect.any(String),
        request: { tickets: ["T-KQ1"], ticket_type: "bug" },
      },
    ],
  ]);
});

test("right-click on a row offers single-ticket triage in the approved order", async () => {
  renderList();
  fireEvent.contextMenu(row(1));
  const menu = await screen.findByRole("menu", { name: "T-KQ1 actions" });
  const names = [...menu.querySelectorAll("[role^=menuitem]")].map(
    (item) =>
      item.getAttribute("aria-label") ?? item.textContent?.replace(/\s+/g, " "),
  );
  expect(names[0]).toBe("Open↵");
  expect(names).toEqual(
    expect.arrayContaining([
      "Status",
      "Project",
      "Plan",
      "Tags",
      "Remind me",
      "Follow",
      "Copy reference",
      "Copy for an agent",
      "Move to Trash",
    ]),
  );
  expect(names.at(-1)).toBe("Move to Trash");
});

test("right-click rings an unselected row without opening it or moving the open ticket", () => {
  const { open } = renderList({ selected: "T-KQ2" });
  const target = row(1);
  fireEvent.contextMenu(target);
  expect(target.getAttribute("data-ctx-target")).toBe("row");
  expect(open).not.toHaveBeenCalled();
  // The open ticket keeps its place, and the row keeps no stale selection.
  expect(row(2).getAttribute("aria-pressed")).toBe("true");
  expect(target.getAttribute("aria-pressed")).toBe("false");
});

test("the open ticket's row takes no ring", () => {
  renderList({ selected: "T-KQ1" });
  fireEvent.contextMenu(row(1));
  expect(screen.getByRole("menu")).toBeTruthy();
  expect(row(1).hasAttribute("data-ctx-target")).toBe(false);
});

test("Shift+F10 opens the menu under the focused row", () => {
  renderList();
  row(2).focus();
  fireEvent.keyDown(row(2), { key: "F10", shiftKey: true });
  expect(screen.getByRole("menu", { name: "T-KQ2 actions" })).toBeTruthy();
});

test("a status change runs at once and the status line offers Undo", async () => {
  const user = userEvent.setup();
  renderList();
  fireEvent.contextMenu(row(1));
  await user.click(await screen.findByRole("menuitem", { name: "Status" }));
  // user-event's pointer path does not reach a submenu row; a click does.
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "In progress" }),
  );
  await vi.waitFor(() => expect(shown.length).toBe(1));
  expect(writes("change_ticket")[0]![1]).toMatchObject({
    reference: "T-KQ1",
    patch: { status: "In progress" },
  });
  expect(shown[0]!.message).toBe("Moved T-KQ1 to In progress");
  await shown[0]!.undo!();
  expect(writes("change_ticket")[1]![1]).toMatchObject({
    reference: "T-KQ1",
    patch: { status: "Todo" },
  });
});

test("Move to Trash reports with Undo that restores the ticket", async () => {
  const user = userEvent.setup();
  renderList();
  fireEvent.contextMenu(row(2));
  await user.click(
    await screen.findByRole("menuitem", { name: "Move to Trash" }),
  );
  await vi.waitFor(() => expect(shown.length).toBe(1));
  expect(shown[0]!.message).toBe("Moved T-KQ2 to Trash");
  await shown[0]!.undo!();
  expect(writes("set_trashed").at(-1)![1]).toMatchObject({
    reference: "T-KQ2",
    trashed: false,
  });
});

test("Smart Bulk: a checked row opens the bulk menu, counted over the selection", async () => {
  const user = userEvent.setup();
  const { bulk } = renderList({ bulk: bulkEdit(["T-KQ1", "T-KQ3"]) });
  fireEvent.contextMenu(row(1));
  const menu = await screen.findByRole("menu", {
    name: "2 tickets selected actions",
  });
  expect(menu.textContent).toContain("2 tickets selected");
  expect(menu.textContent).toContain("Copy 2 references");
  expect(menu.textContent).toContain("Move 2 tickets to Trash");
  expect(screen.queryByRole("menuitem", { name: "Open" })).toBeNull();
  // Status counts the whole selection: one Todo and one In review.
  await user.click(screen.getByRole("menuitem", { name: "Status" }));
  const todo = await screen.findByRole("menuitemradio", { name: /^Todo/ });
  expect(todo.textContent).toContain("1 of 2");
  expect(menu.textContent).not.toContain("⌘");
  fireEvent.click(todo);
  expect(bulk.applyStatus).toHaveBeenCalledWith(
    "Todo",
    "Set 2 tickets to Todo",
  );
});

test("Smart Bulk: Tags lists the workspace's free tags with counts once the vocabulary loads", async () => {
  const user = userEvent.setup();
  saved["T-KQ1"] = ticket(1, { tags: ["bug", "docs"] });
  saved["T-KQ3"] = ticket(3, { status: "In review", tags: ["docs"] });
  const free = (name: string, color = "neutral") => ({
    id: name,
    name,
    group_id: null,
    color,
    icon: null,
    description: null,
    usage_count: 1,
    document_usage_count: 0,
    file_usage_count: 0,
  });
  const fallback = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: never) =>
    command === "ticket_tag_vocabulary"
      ? {
          groups: [],
          tags: [free("bug", "teal"), free("docs"), free("feature")],
          read_only: false,
        }
      : fallback(command, args),
  );
  const { bulk } = renderList({ bulk: bulkEdit(["T-KQ1", "T-KQ3"]) });
  fireEvent.contextMenu(row(1));
  await user.click(await screen.findByRole("menuitem", { name: "Tags" }));
  const docs = await screen.findByRole("menuitemcheckbox", { name: /^docs/ });
  expect(docs.getAttribute("aria-checked")).toBe("true");
  const bug = await screen.findByRole("menuitemcheckbox", { name: /^bug/ });
  expect(bug.textContent).toContain("1 of 2");
  expect(bug.querySelector('[data-tag-color="teal"]')).toBeTruthy();
  expect(
    await screen.findByRole("menuitemcheckbox", { name: /^feature/ }),
  ).toBeTruthy();
  fireEvent.click(bug);
  expect(bulk.applyOrganization).toHaveBeenCalledWith(
    { add_tags: ["bug"] },
    "Added tag “bug” to 2 tickets",
  );
  expect(screen.queryByRole("menu")).toBeNull();
  fireEvent.contextMenu(row(1));
  await user.click(await screen.findByRole("menuitem", { name: "Tags" }));
  fireEvent.click(
    await screen.findByRole("menuitemcheckbox", { name: /^docs/ }),
  );
  expect(bulk.applyOrganization).toHaveBeenCalledWith(
    { remove_tags: ["docs"] },
    "Removed tag “docs” from 2 tickets",
  );
  expect(screen.queryByRole("menu")).toBeNull();
});

test("Smart Bulk: empty Tags submenu omits the leading separator before All tags…", async () => {
  const user = userEvent.setup();
  const fallback = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: never) =>
    command === "ticket_tag_vocabulary"
      ? { groups: [], tags: [], read_only: false }
      : fallback(command, args),
  );
  renderList({ bulk: bulkEdit(["T-KQ1", "T-KQ2"]) });
  fireEvent.contextMenu(row(1));
  await user.click(await screen.findByRole("menuitem", { name: "Tags" }));
  const allTags = await screen.findByRole("menuitem", { name: "All tags…" });
  const submenu = allTags.closest("[role=menu]") as HTMLElement;
  expect(within(submenu).queryByRole("separator")).toBeNull();
});

test("Smart Bulk: Plan submenu counts Remove from Plan across partial and empty selections", async () => {
  const user = userEvent.setup();
  saved["T-KQ1"] = ticket(1, { plan_id: "p1" });
  saved["T-KQ3"] = ticket(3, { plan_id: null });
  const { bulk } = renderList({ bulk: bulkEdit(["T-KQ1", "T-KQ3"]) });
  fireEvent.contextMenu(row(1));
  await user.click(await screen.findByRole("menuitem", { name: "Plan" }));
  const remove = await screen.findByRole("menuitemradio", {
    name: /^Remove from Plan/,
  });
  expect(remove.textContent).toContain("1 of 2");
  expect(remove.getAttribute("aria-checked")).toBe("false");
  fireEvent.click(remove);
  expect(bulk.applyOrganization).toHaveBeenCalledWith(
    { plan_id: null },
    "Removed 2 tickets from their Plan",
  );
  cleanup();
  saved["T-KQ1"] = ticket(1, { plan_id: null });
  renderList({ bulk: bulkEdit(["T-KQ1", "T-KQ3"]) });
  fireEvent.contextMenu(row(1));
  await user.click(await screen.findByRole("menuitem", { name: "Plan" }));
  const removeAll = await screen.findByRole("menuitemradio", {
    name: /^Remove from Plan/,
  });
  expect(removeAll.getAttribute("aria-checked")).toBe("true");
  expect(removeAll.textContent).not.toContain("of 2");
});

test("Smart Bulk: Clear selection and Trash use the bulk selection; Trash has Undo", async () => {
  const user = userEvent.setup();
  const { bulk } = renderList({ bulk: bulkEdit(["T-KQ1", "T-KQ2"]) });
  fireEvent.contextMenu(row(2));
  await user.click(
    await screen.findByRole("menuitem", { name: "Clear selection" }),
  );
  expect(bulk.clearSelection).toHaveBeenCalled();
  fireEvent.contextMenu(row(2));
  await user.click(
    await screen.findByRole("menuitem", { name: "Move 2 tickets to Trash" }),
  );
  await vi.waitFor(() => expect(shown.length).toBe(1));
  expect(writes("set_trashed").map(([, args]) => args.reference)).toEqual([
    "T-KQ1",
    "T-KQ2",
  ]);
  expect(shown[0]!.message).toBe("Moved 2 tickets to Trash");
  // Each ticket is checked for running terminals first, as single Trash does.
  expect(
    bridge.invoke.mock.calls
      .filter(([command]) => command === "terminal_running_for_owner")
      .map(([, args]) => (args as { owner: { id: string } }).owner.id),
  ).toEqual(["T-KQ1", "T-KQ2"]);
  await shown[0]!.undo!();
  expect(
    writes("set_trashed")
      .slice(2)
      .map(([, args]) => [args.reference, args.trashed]),
  ).toEqual([
    ["T-KQ1", false],
    ["T-KQ2", false],
  ]);
});

test("Smart Bulk: an unchecked row acts on itself and leaves the checkboxes alone", async () => {
  const { bulk } = renderList({ bulk: bulkEdit(["T-KQ1", "T-KQ2"]) });
  fireEvent.contextMenu(row(3));
  expect(
    await screen.findByRole("menu", { name: "T-KQ3 actions" }),
  ).toBeTruthy();
  expect(bulk.toggle).not.toHaveBeenCalled();
  expect(bulk.clearSelection).not.toHaveBeenCalled();
  expect(bulk.reset).not.toHaveBeenCalled();
});

test("one checked row is not a bulk selection", async () => {
  renderList({ bulk: bulkEdit(["T-KQ1"]) });
  fireEvent.contextMenu(row(1));
  expect(
    await screen.findByRole("menu", { name: "T-KQ1 actions" }),
  ).toBeTruthy();
});
