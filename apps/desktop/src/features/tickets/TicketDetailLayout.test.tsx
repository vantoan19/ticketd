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
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { TicketDetails } from "./TicketDetails";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import type { ChangeSignal } from "@/lib/workspace-reads";
import type { Ticket } from "@/lib/api/client";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@uiw/react-codemirror", () => ({ default: () => null }));
const observers = new Map<ResizeObserverCallback, Set<Element>>();
window.ResizeObserver = class {
  constructor(private callback: ResizeObserverCallback) {
    observers.set(callback, new Set());
  }
  observe(target: Element) {
    observers.get(this.callback)?.add(target);
  }
  unobserve(target: Element) {
    observers.get(this.callback)?.delete(target);
  }
  disconnect() {
    observers.delete(this.callback);
  }
};
Element.prototype.scrollIntoView = () => {};

function resizePane(width: number) {
  act(() => {
    for (const [callback, targets] of observers)
      callback(
        [...targets].map(
          (target) =>
            ({ target, contentRect: { width } }) as ResizeObserverEntry,
        ),
        {} as ResizeObserver,
      );
  });
}

const page = (items: object[] = []) => ({ items, next_offset: null });
let following = false;
let reminder: string | null = null;
let children: object[] = [];
let childPageSize = 0;
let prerequisites: object[] = [];
let parent: object | null = null;
let blocking: object[] = [];
let related: object[] = [];
let mentions: object[] = [];
let history: object[] = [];
let evidenceProof: object[] = [];
let current: Ticket;
const select = vi.fn();
beforeEach(() => {
  following = false;
  reminder = null;
  children = [];
  childPageSize = 0;
  prerequisites = [];
  parent = null;
  blocking = [];
  related = [];
  mentions = [];
  history = [];
  evidenceProof = [];
  select.mockReset();
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    // A reported change reads the open Ticket again.
    if (command === "show_ticket") return current;
    if (command === "ticket_history") return history;
    if (command === "ticket_backlinks")
      return { items: mentions, total: mentions.length };
    if (command === "ticket_evidence_page")
      return {
        items: [],
        total: evidenceProof.length ? 31 : 0,
        proof: evidenceProof,
      };
    if (command === "search_tickets")
      return [{ ...ticket, reference: "T-KQ9", title: "New prerequisite" }];
    if (command === "add_dependency") return current;
    if (command === "is_following") return following;
    if (command === "set_following")
      following = (args as { following: boolean }).following;
    if (command === "reminder") return reminder;
    if (command === "contextual_relationships") {
      const base = bridgeDefault(command) as {
        relationships: Record<string, unknown>;
      };
      const offset = (args as { offset?: number })?.offset ?? 0;
      const childEnd = offset + childPageSize;
      return {
        relationships: {
          ...base.relationships,
          parent,
          blocking: page(blocking),
          related: page(related),
          children: childPageSize
            ? {
                items: children.slice(offset, childEnd),
                next_offset: childEnd < children.length ? childEnd : null,
              }
            : page(children),
          prerequisites: page(prerequisites),
          children_progress: {
            total: children.length,
            done: children.filter(
              (child) => "status" in child && child.status === "Done",
            ).length,
          },
        },
      };
    }
    if (command === "set_following") return null;
    return bridgeDefault(command, args as { reference?: string });
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  bridge.invoke.mockReset();
  expect(unknownCommands.splice(0)).toEqual([]);
});

const ticket: Ticket = {
  id: "1",
  reference: "T-KQ1",
  title: "Ship the rail",
  body: "A description to read.",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  prerequisites: [],
};
function renderDetails(
  item: Ticket = ticket,
  expanded = false,
  signal?: ChangeSignal,
) {
  current = item;
  return render(
    <TestReads primed={{ ticket: item }} {...(signal && { signal })}>
      <TicketDetails
        mention={null}
        selected={item.reference}
        expanded={expanded}
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={select}
        opened={[item.reference]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[
          {
            id: "project",
            name: "Web portal",
            path: "/portal",
            paths: ["/portal"],
          },
        ]}
        plans={[{ id: "plan", name: "Launch", archived: false, purpose: "" }]}
        position={{ index: 2, total: 11 }}
        onAdjacent={vi.fn()}
      />
    </TestReads>,
  );
}

test("a failed refresh keeps the ticket readable and Retry refreshes the same record", async () => {
  const signal = fakeChangeSignal();
  const defaultInvoke = bridge.invoke.getMockImplementation()!;
  let fail = false;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket" && fail)
      throw { code: "failed", message: "Cannot read the ticket." };
    return defaultInvoke(command, args);
  });
  renderDetails(ticket, true, signal);
  const description = await screen.findByText(ticket.body);

  fail = true;
  act(() => signal.change());
  expect(await screen.findByText("Couldn't load T-KQ1")).toBeTruthy();
  expect(screen.getByRole("heading", { name: ticket.title })).toBeTruthy();
  expect(screen.getByText(ticket.body)).toBe(description);

  fail = false;
  current = { ...ticket, title: "Updated rail" };
  const retry = screen.getByRole("button", { name: "Retry" });
  retry.focus();
  fireEvent.click(retry);
  expect(
    await screen.findByRole("heading", { name: "Updated rail" }),
  ).toBeTruthy();
  expect(screen.queryByText("Couldn't load T-KQ1")).toBeNull();
  expect(screen.getByText(ticket.body)).toBe(description);
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: ticket.reference }),
  );
});

test("full width shows one set of labelled properties and returns them to the column when it narrows", async () => {
  reminder = "2030-01-01T12:00:00Z";
  renderDetails({ ...ticket, project_id: "project", plan_id: "plan" }, true);
  resizePane(1100);
  const rail = await screen.findByRole("complementary", {
    name: "Ticket details",
  });
  for (const label of ["Status", "Project", "Plan", "Reminder"])
    expect(within(rail).getByText(label)).toBeTruthy();
  expect(
    within(rail).getByRole("button", { name: "Project: Web portal" }),
  ).toBeTruthy();
  expect(
    within(rail).getByRole("button", { name: "Plan: Launch" }),
  ).toBeTruthy();
  expect(screen.getAllByRole("button", { name: "Status: Todo" })).toHaveLength(
    1,
  );
  fireEvent.keyDown(
    within(rail).getByRole("button", { name: "Add property" }),
    { key: "Enter" },
  );
  expect(await screen.findByRole("menuitem", { name: "Tags" })).toBeTruthy();
  expect(screen.queryByRole("menuitem", { name: "Plan" })).toBeNull();
  fireEvent.keyDown(screen.getByRole("menu", { name: "Add property" }), {
    key: "Escape",
  });

  resizePane(900);
  expect(
    screen.queryByRole("complementary", { name: "Ticket details" }),
  ).toBeNull();
  const context = screen.getByRole("group", { name: "Ticket properties" });
  expect(
    within(context).getByRole("button", {
      name: "Project / Plan: Web portal / Launch",
    }),
  ).toBeTruthy();
});

test.each([true, false])(
  "reviewing a Plan move keeps the original Plan until confirmed (rail: %s)",
  async (rail) => {
    const item = { ...ticket, plan_id: "plan" };
    const defaultInvoke = bridge.invoke.getMockImplementation()!;
    let fail = true;
    const save = vi.fn(async () => {
      if (fail) throw { code: "failed", message: "Cannot move the ticket." };
      current = { ...item, plan_id: null };
      return current;
    });
    bridge.invoke.mockImplementation((command: string, args?: object) =>
      command === "set_plan" ? save() : defaultInvoke(command, args),
    );
    renderDetails(item, true);
    resizePane(rail ? 1100 : 900);
    const property = await screen.findByRole("button", {
      name: "Plan: Launch",
    });
    async function choose() {
      fireEvent.click(property);
      fireEvent.click(await screen.findByRole("option", { name: "No Plan" }));
      return screen.findByRole("button", { name: "Remove from Plan" });
    }
    await choose();
    expect(
      screen.getByText("T-KQ1 will no longer appear in Launch."),
    ).toBeTruthy();
    expect(save).not.toHaveBeenCalled();
    const cancel = screen.getByRole("button", { name: "Cancel" });
    await waitFor(() => expect(document.activeElement).toBe(cancel));
    fireEvent.click(cancel);
    await waitFor(() => expect(document.activeElement).toBe(property));
    expect(save).not.toHaveBeenCalled();

    fireEvent.click(await choose());
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(property.isConnected).toBe(true);
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Remove from Plan" }));
    await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(property.isConnected).toBe(false));
  },
);

test("closing a link from Add property returns to it after resizing", async () => {
  renderDetails(ticket, true);
  resizePane(1100);
  const add = await screen.findByRole("button", { name: "Add property" });
  fireEvent.keyDown(add, { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Link a ticket…" }),
  );
  const dialog = await screen.findByRole("dialog", { name: "Link a ticket" });
  resizePane(900);
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Add ticket property" }),
    ),
  );
});

test("wide ticket relationships open from the rail and Subtickets keep their own section at one column", async () => {
  const row = (reference: string, title: string) => ({
    reference,
    title: { text: title },
    status: "Todo",
    trashed: false,
    unresolved: true,
  });
  parent = row("T-KQ2", "Parent ticket");
  prerequisites = [row("T-KQ3", "Prerequisite")];
  children = [row("T-KQ4", "Child ticket")];
  blocking = [row("T-KQ5", "Dependent ticket")];
  related = [row("T-KQ6", "Related ticket")];
  mentions = [
    {
      reference: "T-KQ7",
      title: "Mentioning ticket",
      status: "Todo",
      mentioned_at: "2026-01-01T00:00:00Z",
      passages: [
        {
          activity_id: null,
          mention_start: 0,
          mention_end: 5,
          passage: "T-KQ1 came up in planning.",
        },
      ],
    },
  ];
  renderDetails(ticket, true);
  resizePane(1100);
  const rail = within(
    screen.getByRole("complementary", { name: "Ticket details" }),
  );
  const properties = rail.getByRole("group", { name: "Ticket properties" });
  const subtickets = await within(properties).findByRole("button", {
    name: "Subtickets 0 of 1",
  });
  fireEvent.click(subtickets);
  const subticketSection = screen.getByRole("region", { name: "Subtickets" });
  expect(properties.contains(subticketSection)).toBe(false);
  expect(document.activeElement).toBe(
    within(subticketSection).getByRole("heading", { name: /Subtickets/ }),
  );
  expect(
    within(subticketSection).getByRole("button", { name: /Child ticket/ }),
  ).toBeTruthy();
  fireEvent.click(rail.getByRole("button", { name: "Blocked by T-KQ3" }));
  const blockers = screen.getByRole("dialog", { name: "Blockers" });
  expect(
    within(blockers).getByRole("button", { name: /Prerequisite/ }),
  ).toBeTruthy();
  fireEvent.keyDown(blockers, { key: "Escape" });

  const linked = within(rail.getByRole("region", { name: "Linked" }));
  expect(linked.getByRole("heading", { name: "Linked" }).textContent).toBe(
    "Linked (4)",
  );
  const linkTicket = linked.getByRole("button", { name: "Link ticket" });
  act(() => linkTicket.focus());
  fireEvent.click(linkTicket);
  const linkDialog = await screen.findByRole("dialog", {
    name: "Link a ticket",
  });
  expect(
    within(linkDialog).getByRole("combobox", {
      name: "Relationship: is related to",
    }),
  ).toBeTruthy();
  fireEvent.keyDown(linkDialog, { key: "Escape" });
  await waitFor(() => expect(document.activeElement).toBe(linkTicket));
  expect(
    linked.getByRole("button", { name: /^Blocks/, expanded: true }),
  ).toBeTruthy();
  expect(linked.getByText("Dependent ticket")).toBeTruthy();
  for (const [name, text] of [
    [/^Parent/, "Parent ticket"],
    [/^Related/, "Related ticket"],
  ] as const) {
    fireEvent.click(linked.getByRole("button", { name, expanded: false }));
    expect(linked.getByText(text)).toBeTruthy();
  }
  expect(
    linked.getByRole("button", {
      name: "Mentioned in 1 ticket",
      expanded: true,
    }),
  ).toBeTruthy();
  expect(linked.getByText("Mentioning ticket")).toBeTruthy();
  expect(screen.getAllByRole("heading", { name: "Linked" })).toHaveLength(1);

  fireEvent.click(linkTicket);
  const resizingDialog = await screen.findByRole("dialog", {
    name: "Link a ticket",
  });
  resizePane(900);
  expect(linkTicket.isConnected).toBe(false);
  fireEvent.keyDown(resizingDialog, { key: "Escape" });
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Add ticket property" }),
    ),
  );
  const columnLinks = screen.getByRole("region", { name: "Linked" });
  expect(
    within(columnLinks).queryByRole("button", { name: "Link ticket" }),
  ).toBeNull();
  expect(within(columnLinks).queryByRole("progressbar")).toBeNull();
  const columnSubtickets = within(
    screen.getByRole("region", { name: "Subtickets" }),
  );
  expect(
    columnSubtickets.getByRole("button", { name: /Child ticket/ }),
  ).toBeTruthy();
  expect(
    columnSubtickets.getByRole("heading", { name: "Subtickets 0 / 1" }),
  ).toBeTruthy();
  fireEvent.click(
    columnSubtickets.getByRole("button", { name: "Add subticket" }),
  );
  const subticketDialog = await screen.findByRole("dialog", {
    name: "Link a ticket",
  });
  expect(
    within(subticketDialog).getByRole("combobox", {
      name: "Relationship: is the parent of",
    }),
  ).toBeTruthy();
  expect(
    screen
      .getByText("A description to read.")
      .compareDocumentPosition(columnLinks) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  resizePane(1240);
  fireEvent.keyDown(subticketDialog, { key: "Escape" });
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Add subticket" }),
    ),
  );
});

test("Linked work keeps the focused row and action as it moves between panes", async () => {
  related = [
    {
      reference: "T-KQ2",
      title: { text: "Active related ticket" },
      status: "In progress",
      trashed: false,
      unresolved: true,
    },
    {
      reference: "T-KQ3",
      title: { text: "Finished related ticket" },
      status: "Done",
      trashed: false,
      unresolved: false,
    },
  ];
  renderDetails(ticket, true);
  const column = within(await screen.findByRole("region", { name: "Linked" }));
  fireEvent.click(await column.findByRole("button", { name: /1 done/ }));
  const action = { name: "Remove T-KQ3 from Related to" };
  column.getByRole("button", action).focus();

  resizePane(1100);
  const rail = within(
    screen.getByRole("complementary", { name: "Ticket details" }),
  );
  expect(document.activeElement).toBe(rail.getByRole("button", action));

  resizePane(900);
  expect(document.activeElement).toBe(screen.getByRole("button", action));

  const title = screen.getByRole("textbox", { name: "Title" });
  title.focus();
  resizePane(1100);
  expect(document.activeElement).toBe(title);
});

test("wide Subtickets loads subsequent pages and preserves a focused finished row when resized", async () => {
  children = Array.from({ length: 6 }, (_, index) => ({
    reference: `T-KQ${index + 3}`,
    title: { text: `Part ${index + 1}` },
    status: index === 0 ? "In progress" : "Done",
    trashed: false,
    unresolved: index === 0,
  }));
  childPageSize = 3;
  renderDetails({ ...ticket, id: "subticket-resize" }, true);
  resizePane(1100);

  const section = await screen.findByRole("region", { name: "Subtickets" });
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("contextual_relationships", {
      reference: ticket.reference,
      offset: 3,
    }),
  );
  fireEvent.click(within(section).getByRole("radio", { name: "All 6" }));
  fireEvent.click(within(section).getByRole("button", { name: /^5 done/ }));
  const finished = { name: /Part 6/ };
  (await within(section).findByRole("button", finished)).focus();

  resizePane(900);
  expect(document.activeElement).toBe(screen.getByRole("button", finished));
  resizePane(1100);
  expect(document.activeElement).toBe(screen.getByRole("button", finished));
});

test("the full-width outline can jump into a folded section", async () => {
  renderDetails(
    {
      ...ticket,
      body: [
        "## Goal",
        "A short opening.".repeat(65),
        "## Plan",
        "Folded details.".repeat(125),
        "## Acceptance criteria",
        "- [ ] Ready",
      ].join("\n\n"),
    },
    true,
  );
  resizePane(1100);
  const outline = within(
    screen.getByRole("navigation", { name: "On this page" }),
  );
  expect(
    outline.getByRole("button", { name: "Goal", current: "location" }),
  ).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "Plan" })).toBeNull();

  const heading = screen.getByText("Plan", { selector: "h2" });
  // jsdom has no layout. Supply the target's rectangle after jumping to it.
  vi.spyOn(heading, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 24, 300, 24),
  );
  const now = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(now);
  try {
    fireEvent.click(outline.getByRole("button", { name: "Plan" }));
    expect(await screen.findByRole("heading", { name: "Plan" })).toBe(heading);
    expect(document.activeElement).toBe(heading);
    expect(
      outline.getByRole("button", { name: "Plan", current: "location" }),
    ).toBeTruthy();

    clock.mockReturnValue(now + 701);
    fireEvent.scroll(heading.closest(".detail-scroll")!);
    await act(
      () =>
        new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
    );
    expect(
      outline.getByRole("button", { name: "Plan", current: "location" }),
    ).toBeTruthy();
  } finally {
    clock.mockRestore();
  }
  expect(
    outline.getByRole("button", { name: "Acceptance criteria" }),
  ).toBeTruthy();
});

test("all property chips stay above the description and linked context stays below it", async () => {
  children = [
    {
      reference: "T-KQ5",
      title: { text: "Part one" },
      status: "Todo",
      trashed: false,
      unresolved: true,
    },
  ];
  renderDetails({ ...ticket, status: "In progress" });
  const bar = await screen.findByRole("group", { name: "Ticket properties" });
  expect(
    within(bar).getByRole("button", { name: "Status: In progress" }),
  ).toBeTruthy();
  expect(within(bar).queryByRole("button", { name: /^Project/ })).toBeNull();
  const linked = await screen.findByRole("heading", {
    name: "Subtickets 0 / 1",
  });
  expect(bar.contains(linked)).toBe(false);
  expect(
    screen.getByText("A description to read.").compareDocumentPosition(linked) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    screen.queryByRole("complementary", { name: "Ticket properties" }),
  ).toBeNull();
});

test("the local reading column runs title, description, then Linked without a duplicate timestamp", async () => {
  children = [
    {
      reference: "T-KQ5",
      title: { text: "Part one" },
      status: "Done",
      trashed: false,
      unresolved: false,
    },
  ];
  renderDetails();
  const subtickets = await screen.findByRole("heading", { name: "Linked" });
  const title = screen.getByRole("heading", { name: ticket.title, level: 1 });
  expect(screen.queryByText(/^Updated/)).toBeNull();
  const description = screen.getByRole("heading", { name: "Description" });
  const rail = screen.getByRole("group", {
    name: "Ticket properties",
  });
  const before = (first: Node, second: Node) =>
    Boolean(
      first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING,
    );
  expect(before(title, description)).toBe(true);
  expect(before(description, subtickets)).toBe(true);
  expect(rail.contains(subtickets)).toBe(false);
  expect(rail.contains(title)).toBe(false);
});

test("F follows the ticket while a scheduled reminder stays in the context line", async () => {
  reminder = "2030-01-01T12:00:00Z";
  renderDetails();
  const rail = await screen.findByRole("group", {
    name: "Ticket properties",
  });
  fireEvent.keyDown(screen.getByRole("heading", { name: "T-KQ1" }), {
    key: "f",
  });
  expect(bridge.invoke).toHaveBeenCalledWith(
    "set_following",
    expect.objectContaining({ reference: "T-KQ1", following: true }),
  );
  expect(
    await within(rail).findByRole("button", {
      name: /^Manage reminder, scheduled/,
    }),
  ).toBeTruthy();
  expect(within(rail).queryByRole("button", { name: /Follow/ })).toBeNull();
  fireEvent.keyDown(screen.getByRole("button", { name: "Ticket actions" }), {
    key: "Enter",
  });
  expect(
    await screen.findByRole(
      "menuitem",
      { name: "Unfollow" },
      { timeout: 1500 },
    ),
  ).toBeTruthy();
});

test("the header shows the list position with Previous and Next", async () => {
  renderDetails();
  const header = screen.getByRole("banner");
  expect(within(header).getByText("2 of 11 todo")).toBeTruthy();
  expect(
    (
      within(header).getByRole("button", {
        name: "Previous ticket",
      }) as HTMLButtonElement
    ).disabled,
  ).toBe(false);
  expect(
    (
      within(header).getByRole("button", {
        name: "Next ticket",
      }) as HTMLButtonElement
    ).disabled,
  ).toBe(false);
});

test("a Todo ticket does not reserve a latest update", async () => {
  renderDetails();
  await screen.findByRole("group", { name: "Ticket properties" });
  expect(
    screen.queryByRole("region", { name: "Agents on this ticket" }),
  ).toBeNull();
});

test("Latest update shows its report and tags appear as separate chips", async () => {
  const note = {
    id: "latest",
    ticket_id: "ticket",
    brief: "Reported progress",
    reported_at: new Date().toISOString(),
    updated_at: new Date().toISOString(),
    editing_agent: "agent",
  };
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "get_activity") return note;
    if (command === "latest_update")
      return {
        activity_id: note.id,
        brief: { text: note.brief, truncated: false },
        reported_at: note.reported_at,
        updated_at: note.updated_at,
        editing_agent: note.editing_agent,
        supporting_document_id: null,
      };
    return bridgeDefault(command, args as { reference?: string });
  });
  renderDetails({
    ...ticket,
    status: "In progress",
    tags: ["frontend", "urgent"],
    latest_update: {
      activity_id: note.id,
      reported_at: note.reported_at,
      editing_agent: "agent",
    },
  });
  const update = within(
    await screen.findByRole("region", { name: "Latest update" }),
  );
  expect(await update.findByText("Reported progress")).toBeTruthy();
  const rail = screen.getByRole("group", { name: "Ticket properties" });
  // Each tag is its own chip, not one joined string.
  expect(within(rail).getByText("frontend")).toBeTruthy();
  expect(within(rail).getByText("urgent")).toBeTruthy();
});

test("the description owns its shortcut, and E starts editing", async () => {
  renderDetails({ ...ticket, body: "Some text" });
  const edit = await screen.findByRole("group", { name: "Read description" });
  expect(edit.getAttribute("aria-keyshortcuts")).toBe("E");
  expect(
    within(edit).getByRole("button", { name: "Edit description" }),
  ).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "e" });
  expect(
    await screen.findByRole("button", { name: "Done editing" }),
  ).toBeTruthy();
});

test("an empty ticket offers Evidence and Files in its context menu", async () => {
  renderDetails();
  const context = await screen.findByRole("group", {
    name: "Ticket properties",
  });
  fireEvent.keyDown(
    within(context).getByRole("button", { name: "Add ticket property" }),
    { key: "Enter" },
  );
  const menu = await screen.findByRole("menu", { name: "Add ticket property" });
  expect(within(menu).getByRole("menuitem", { name: "File…" })).toBeTruthy();
  expect(
    within(menu).getByRole("menuitem", { name: "Document…" }),
  ).toBeTruthy();
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Evidence…" }));
  expect(
    await screen.findByRole("dialog", { name: "Add evidence" }),
  ).toBeTruthy();
});

test("showing another ticket starts its rail and document at the top", async () => {
  const other: Ticket = { ...ticket, id: "2", reference: "T-KQ2" };
  const props = {
    mention: null,
    expanded: false,
    onExpand: vi.fn(),
    onReturn: vi.fn(),
    setSelected: vi.fn(),
    onMentionReady: vi.fn(),
    onClearMention: vi.fn(),
    projects: [],
    plans: [],
    position: { index: 2, total: 11 },
    onAdjacent: vi.fn(),
  };
  // jsdom never scrolls: store the offset so a reset is observable.
  const scrollTopDescriptor = Object.getOwnPropertyDescriptor(
    Element.prototype,
    "scrollTop",
  );
  const offsets = new WeakMap<Element, number>();
  Object.defineProperty(Element.prototype, "scrollTop", {
    configurable: true,
    get() {
      return offsets.get(this as Element) ?? 0;
    },
    set(value: number) {
      offsets.set(this as Element, value);
    },
  });
  try {
    const details = (selected: string) => (
      <TestReads primed={{ ticket: [ticket, other] }}>
        <TicketDetails
          {...props}
          opened={["T-KQ1", "T-KQ2"]}
          selected={selected}
        />
      </TestReads>
    );
    const view = render(details("T-KQ2"));
    await screen.findAllByRole("group", { hidden: true });
    const scrollers = () => {
      const [shown] = document.querySelectorAll<HTMLElement>(".detail-content");
      return [
        document.querySelector<HTMLElement>(".detail-scroll")!,
        shown!.querySelector<HTMLElement>(".detail-document")!,
      ];
    };
    for (const node of scrollers()) node.scrollTop = 120;
    view.rerender(details("T-KQ1"));
    for (const node of scrollers()) expect(node.scrollTop).toBe(0);
  } finally {
    if (scrollTopDescriptor) {
      Object.defineProperty(
        Element.prototype,
        "scrollTop",
        scrollTopDescriptor,
      );
    }
  }
});

test("the context line reads Status, Project / Plan, blockers, subtickets, tags, reminder, then add", async () => {
  const row = (reference: string, title: string, status: string) => ({
    reference,
    title: { text: title },
    status,
    trashed: false,
    unresolved: status !== "Done",
  });
  parent = row("T-KQ2", "Parent outcome", "Todo");
  prerequisites = [
    row("T-KQ3", "Finished work", "Done"),
    row("T-KQ4", "Active prerequisite", "Todo"),
    row("T-KQ6", "Another prerequisite", "In progress"),
  ];
  children = [
    row("T-KQ5", "First part", "Done"),
    row("T-KQ7", "Second part", "Todo"),
  ];
  reminder = "2030-01-01T12:00:00Z";
  renderDetails({
    ...ticket,
    project_id: "project",
    plan_id: "plan",
    tags: ["release", "frontend", "urgent", "review"],
  });
  const bar = screen.getByRole("group", { name: "Ticket properties" });
  await within(bar).findByRole("button", {
    name: /^Manage reminder, scheduled/,
  });
  expect(
    within(bar)
      .getAllByRole("button")
      .map((button) => button.getAttribute("aria-label") ?? button.textContent),
  ).toEqual([
    "Status: Todo",
    "Project / Plan: Web portal / Launch",
    "Blocked by T-KQ4 +1",
    "1 of 2 subtickets",
    "Tags: release, frontend, urgent, review",
    "Show all 4 tags",
    expect.stringMatching(/^Manage reminder, scheduled/),
    "Add ticket property",
  ]);
  expect(
    within(bar).getByRole("button", { name: "1 of 2 subtickets" }).textContent,
  ).toBe("1/2");
  expect(within(bar).getByText("release")).toBeTruthy();
  expect(within(bar).getByText("frontend")).toBeTruthy();
  expect(within(bar).getByText("urgent")).toBeTruthy();
  expect(within(bar).queryByText("review")).toBeNull();
  const moreTags = within(bar).getByRole("button", { name: "Show all 4 tags" });
  fireEvent.click(moreTags);
  const tagPopover = await screen.findByRole("dialog", { name: "All tags" });
  expect(tagPopover.getAttribute("data-tag-columns")).toBe("2");
  expect(within(tagPopover).getByText("review")).toBeTruthy();
  fireEvent.keyDown(tagPopover, { key: "Escape" });

  resizePane(480);
  expect(within(bar).getByText("release")).toBeTruthy();
  expect(within(bar).getByText("frontend")).toBeTruthy();
  expect(within(bar).queryByText("urgent")).toBeNull();
  expect(
    within(bar).getByRole("button", { name: "Show all 4 tags" }),
  ).toBeTruthy();
  const parentLink = screen.getByRole("link", { name: "T-KQ2 Parent outcome" });
  expect(within(parentLink).getByText("T-KQ2")).toBeTruthy();
  expect(within(parentLink).getByText("Parent outcome")).toBeTruthy();
  const title = screen.getByRole("heading", { level: 1, name: ticket.title });
  expect(
    parentLink.compareDocumentPosition(title) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(screen.getAllByText(/Parent outcome/)).toHaveLength(1);
  fireEvent.click(parentLink);
  expect(select).toHaveBeenCalledWith("T-KQ2");
  fireEvent.keyDown(
    within(bar).getByRole("button", { name: "Add ticket property" }),
    { key: "Enter" },
  );
  const menu = await screen.findByRole("menu", { name: "Add ticket property" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) =>
        item.getAttribute("aria-keyshortcuts")
          ? item.textContent?.slice(0, -1)
          : item.textContent,
      ),
  ).toEqual([
    "Blocked by…",
    "Subticket…",
    "Link a ticket…",
    "Evidence…",
    "File…",
    "Document…",
  ]);
});

test("finished blockers fold into one row while others are open", async () => {
  const blocker = (reference: string, status: string) => ({
    reference,
    title: { text: `Work on ${reference}` },
    status,
    trashed: false,
    unresolved: status !== "Done",
  });
  prerequisites = [
    blocker("T-KQ3", "Done"),
    blocker("T-KQ4", "Todo"),
    blocker("T-KQ5", "Done"),
  ];
  renderDetails();
  const context = screen.getByRole("group", { name: "Ticket properties" });
  fireEvent.click(
    await within(context).findByRole("button", { name: "Blocked by T-KQ4" }),
  );
  const dialog = await screen.findByRole("dialog", { name: "Blockers" });
  const items = () =>
    within(dialog)
      .getAllByRole("listitem")
      .map((item) => item.textContent);
  expect(items()).toEqual(["T-KQ4 Work on T-KQ4 · Todo", "2 done"]);
  fireEvent.click(within(dialog).getByRole("button", { name: "2 done" }));
  expect(items()).toEqual([
    "T-KQ4 Work on T-KQ4 · Todo",
    "2 done",
    "T-KQ3 Work on T-KQ3 · Done",
    "T-KQ5 Work on T-KQ5 · Done",
  ]);
});

test.each(["blockers", "add menu"])(
  "B in the %s opens and submits the blocker workflow",
  async (surface) => {
    prerequisites = [
      {
        reference: "T-KQ3",
        title: { text: "Finished prerequisite" },
        status: "Done",
        trashed: false,
        unresolved: false,
      },
      {
        reference: "T-KQ4",
        title: { text: "Active prerequisite" },
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
    ];
    renderDetails();
    const context = screen.getByRole("group", { name: "Ticket properties" });
    if (surface === "blockers") {
      fireEvent.click(
        await within(context).findByRole("button", {
          name: "Blocked by T-KQ4",
        }),
      );
      const dialog = await screen.findByRole("dialog", { name: "Blockers" });
      expect(
        within(dialog)
          .getAllByRole("listitem")
          .map((item) => item.textContent),
      ).toEqual([
        "T-KQ4 Active prerequisite · Todo",
        "T-KQ3 Finished prerequisite · Done",
      ]);
      expect(within(dialog).getByText("1 of 2 still open")).toBeTruthy();
      fireEvent.keyDown(
        within(dialog).getByRole("button", { name: "Add a blocker" }),
        { key: "b" },
      );
    } else {
      fireEvent.keyDown(
        within(context).getByRole("button", { name: "Add ticket property" }),
        { key: "Enter" },
      );
      fireEvent.keyDown(
        await screen.findByRole("menuitem", { name: "Blocked by…" }),
        { key: "b" },
      );
    }
    const dialog = await screen.findByRole("dialog", { name: "Link a ticket" });
    expect(
      within(dialog).getByRole("combobox", { name: /Relationship/ })
        .textContent,
    ).toContain("is blocked by");
    fireEvent.change(within(dialog).getByRole("combobox", { name: "Ticket" }), {
      target: { value: "New prerequisite" },
    });
    fireEvent.click(
      await within(dialog).findByRole("option", { name: /New prerequisite/ }),
    );
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Link ticket" }),
    );
    await waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith("add_dependency", {
        blocker: "T-KQ9",
        dependent: ticket.reference,
      }),
    );
  },
);

test.each([false, true])(
  "Done shows the completion time, with pull request evidence: %s",
  async (withPR) => {
    const closedAt = new Date(Date.now() - 6 * 3_600_000).toISOString();
    history = [
      {
        kind: "status",
        from_value: "In review",
        to_value: "Done",
        timestamp: closedAt,
        editing_agent: null,
      },
      {
        kind: "project",
        from_value: "",
        to_value: "project",
        timestamp: new Date().toISOString(),
        editing_agent: null,
      },
    ];
    if (withPR)
      evidenceProof = [
        {
          id: "pr",
          kind: "pull_request",
          name: "Pull request",
          value: "https://github.com/ticketd/ticketd/pull/618",
          created_at: closedAt,
          updated_at: closedAt,
          editing_agent: null,
        },
      ];
    renderDetails({
      ...ticket,
      status: "Done",
      updated_at: new Date().toISOString(),
    });
    const time = await screen.findByText("6 h ago");
    expect(time.getAttribute("datetime")).toBe(closedAt);
    expect(time.parentElement?.textContent).toBe("Done 6 h ago");
    const reference = withPR
      ? await screen.findByRole("link", { name: "PR 618" })
      : screen.queryByRole("link", { name: /^PR/ });
    expect(reference?.getAttribute("href") ?? null).toBe(
      withPR ? "https://github.com/ticketd/ticketd/pull/618" : null,
    );
    expect(
      bridge.invoke.mock.calls.filter(
        ([command]) => command === "ticket_evidence_page",
      ),
    ).toEqual([
      ["ticket_evidence_page", { reference: ticket.reference, offset: 0 }],
    ]);
    expect(
      screen.queryByRole("region", { name: "Agents on this ticket" }),
    ).toBeNull();
  },
);

test("Files shows one preview row before and after crossing the rail breakpoint", async () => {
  const files = ["report", "logs", "results", "patch", "runbook"].map(
    (name) => ({
      id: name,
      kind: "local_snapshot",
      display_name: `${name}.txt`,
      original_filename: `${name}.txt`,
      locator: `${name}/bytes/${name}.txt`,
      size_bytes: 32,
    }),
  );
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket") return ticket;
    if (command === "ticket_attachments") return files;
    if (command === "attachment_preview")
      return {
        attachment: files.find(
          (file) => file.id === (args as { id: string }).id,
        ),
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return bridgeDefault(command, args as { reference?: string });
  });
  const props = {
    mention: null,
    selected: ticket.reference,
    setSelected: vi.fn(),
    opened: [ticket.reference],
    onMentionReady: vi.fn(),
    onClearMention: vi.fn(),
    projects: [],
    plans: [],
  };
  const details = (expanded: boolean) => (
    <TestReads primed={{ ticket }}>
      <TicketDetails
        {...props}
        expanded={expanded}
        onExpand={() => view.rerender(details(true))}
        onReturn={() => view.rerender(details(false))}
      />
    </TestReads>
  );
  const view = render(details(false));
  const filesList = await screen.findByRole("list", { name: "Files" });
  const names = () =>
    within(filesList)
      .getAllByRole("button", { name: /\.txt$/ })
      .map((card) => card.getAttribute("aria-label"));
  await within(filesList).findByRole("button", { name: "report.txt" });
  expect(names()).toEqual(["report.txt", "logs.txt", "results.txt"]);
  fireEvent.click(screen.getByRole("button", { name: "Expand ticket" }));
  resizePane(1100);
  expect(names()).toEqual(["report.txt", "logs.txt", "results.txt"]);
  const section = within(screen.getByRole("region", { name: "Files 5" }));
  const more = section.getByRole("button", { name: "Show all 5" });
  expect(
    within(filesList).queryByRole("button", { name: "Show all 5" }),
  ).toBeNull();
  expect(section.queryByRole("button", { name: "Attach" })).toBeNull();
  expect(more.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(more);
  expect(more.getAttribute("aria-expanded")).toBe("true");
  expect(names()).toEqual([
    "report.txt",
    "logs.txt",
    "results.txt",
    "patch.txt",
    "runbook.txt",
  ]);
  fireEvent.click(section.getByRole("button", { name: "Show less" }));
  expect(names()).toEqual(["report.txt", "logs.txt", "results.txt"]);
  resizePane(480);
  expect(names()).toEqual(["report.txt", "logs.txt", "results.txt"]);
});

test("the expanded rail takes the column height and stays put while it scrolls", async () => {
  current = {
    id: "sticky-rail",
    reference: "T-110",
    title: "Tall rail smart sticky",
    status: "Todo",
    trashed: false,
    body: "## Overview\n\nLong enough ticket",
    project_id: null,
    plan_id: null,
    availability: null,
    tags: [],
    parent: null,
    children: [],
    prerequisites: [],
  };
  render(
    <TestReads primed={{ ticket: current }}>
      <TicketDetails
        selected="T-110"
        mention={null}
        expanded
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={["T-110"]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[]}
        plans={[]}
      />
    </TestReads>,
  );
  resizePane(1200);
  const scroller = document.querySelector<HTMLElement>(".detail-scroll")!;
  const rail = await waitFor(() =>
    document.querySelector<HTMLElement>(".ticket-detail-rail")!,
  );
  Object.defineProperty(scroller, "clientHeight", {
    configurable: true,
    value: 500,
  });

  resizePane(1200);
  expect(scroller.style.getPropertyValue("--ticket-scroll-height")).toBe(
    "500px",
  );

  scroller.scrollTop = 600;
  fireEvent.scroll(scroller);
  expect(rail.style.top).toBe("");
});

test("primary and beside TicketDetails panes use distinct aria-labelledby heading IDs", async () => {
  const makeTicket = (reference: string, title: string): Ticket => ({
    ...current,
    id: reference,
    reference,
    title,
  });
  const primary = makeTicket("T-111", "Primary");
  const secondary = makeTicket("T-112", "Secondary");
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    const ref = (args as { reference?: string } | undefined)?.reference;
    if (command === "show_ticket") return ref === "T-112" ? secondary : primary;
    return bridgeDefault(command, args as { reference?: string });
  });
  render(
    <TestReads primed={{ ticket: primary }}>
      <TicketDetails
        selected="T-111"
        mention={null}
        expanded={false}
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={["T-111"]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[]}
        plans={[]}
      />
      <TicketDetails
        besidePane
        selected="T-112"
        mention={null}
        expanded={false}
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={["T-112"]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[]}
        plans={[]}
      />
    </TestReads>,
  );
  await screen.findByRole("heading", { name: "Secondary" });
  const panes = [...document.querySelectorAll<HTMLElement>(".ticket-detail")];
  expect(panes).toHaveLength(2);
  expect(document.querySelectorAll("#detail-heading")).toHaveLength(1);
  const firstId = panes[0]!.getAttribute("aria-labelledby")!;
  const secondId = panes[1]!.getAttribute("aria-labelledby")!;
  expect(firstId).toBe("detail-heading");
  expect(secondId).toBeTruthy();
  expect(secondId).not.toBe(firstId);
  expect(panes[0]!.querySelector("h2")!.id).toBe(firstId);
  expect(panes[1]!.querySelector("h2")!.id).toBe(secondId);
});
