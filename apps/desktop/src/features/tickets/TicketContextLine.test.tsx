// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { CheckCheck, FileText, Paperclip } from "lucide-react";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { StatusLineRegion } from "@/components/ui/status-line";
import { client, type Project, type Ticket } from "@/lib/api/client";
import { WorkflowNavigation } from "@/features/workflow/navigation";
import { TicketMoveProvider } from "@/features/workflow/TicketMoveReview";
import { ticketTypesClient } from "@/lib/api/ticket-types";
import type { Plan } from "@/lib/api/plans";
import { TestOpenTicket } from "./open-ticket/testing";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketContextLine } from "./TicketContextLine";
import type { LinkedWorkState } from "./useLinkedWork";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  invoke.mockReset();
});

function makeTicket(overrides: Partial<Ticket> = {}): Ticket {
  return {
    id: "t1",
    reference: "T-KQ1",
    title: "Unify menus",
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
    ...overrides,
  };
}

function makeWork(ticket: Ticket, openLink = vi.fn()): LinkedWorkState {
  return {
    ticket,
    current: null,
    loading: false,
    error: null,
    pending: false,
    retry: vi.fn(),
    openLink,
    remove: vi.fn(async () => {}),
  } as unknown as LinkedWorkState;
}

const projects: Project[] = [
  {
    id: "p1",
    name: "Core",
    description: "",
    archived: false,
    paths: [],
  } as unknown as Project,
];

const plans: Plan[] = [
  { id: "pl1", name: "Q3", archived: false } as unknown as Plan,
];

test("a projectless ticket can clear its type without replacing its description", async () => {
  const bug = { id: "bug", name: "Bug", icon: "bug", color: "red" } as const;
  const original = makeTicket({ ticket_type: bug, body: "My own description" });
  const cleared = makeTicket({ body: original.body });
  let current = original;
  vi.spyOn(client, "showTicket").mockImplementation(async () => current);
  invoke.mockImplementation(async (command) =>
    command === "workflow_setup"
      ? {
          ticket_types: [
            {
              ...bug,
              about: "",
              description: "Steps to reproduce",
              agent_id: null,
              instructions: "",
            },
          ],
        }
      : null,
  );
  const change = vi
    .spyOn(ticketTypesClient, "moveTickets")
    .mockImplementation(async () => {
      current = cleared;
      return { kind: "applied", change: "type-change", tickets: [cleared] };
    });
  render(
    <TestOpenTicket ticket={original}>
      <TicketMoveProvider>
        <StatusLineRegion>
          <TicketContextLine
            projects={[]}
            plans={[]}
            work={makeWork(original)}
            select={vi.fn()}
            onOpenSubtickets={vi.fn()}
          />
        </StatusLineRegion>
      </TicketMoveProvider>
    </TestOpenTicket>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Type: Bug" }));
  fireEvent.click(await screen.findByRole("option", { name: "No type" }));
  expect(
    await screen.findByRole("button", { name: "Type: No type" }),
  ).toBeTruthy();
  expect(change).toHaveBeenCalledExactlyOnceWith(expect.any(String), {
    tickets: [original.reference],
    to: { kind: "type", id: null },
  });
  expect(current.body).toBe("My own description");
});

test("Add ticket property menu gives every row a leading icon and uses DropdownMenuShortcut instead of raw Kbd", async () => {
  const openLink = vi.fn();
  const ticket = makeTicket();
  render(
    <TestOpenTicket ticket={ticket}>
      <StatusLineRegion>
        <TicketContextLine
          projects={projects}
          plans={plans}
          work={makeWork(ticket, openLink)}
          select={vi.fn()}
          onOpenSubtickets={vi.fn()}
          additionalActions={
            <>
              <DropdownMenuItem onSelect={vi.fn()}>
                <CheckCheck aria-hidden="true" />
                Evidence…
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={vi.fn()}>
                <Paperclip aria-hidden="true" />
                File…
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={vi.fn()}>
                <FileText aria-hidden="true" />
                Document…
              </DropdownMenuItem>
            </>
          }
        />
      </StatusLineRegion>
    </TestOpenTicket>,
  );

  fireEvent.keyDown(
    screen.getByRole("button", { name: "Add ticket property" }),
    { key: "Enter" },
  );
  await act(async () => {});

  const menu = screen.getByRole("menu", { name: "Add ticket property" });
  const items = within(menu).getAllByRole("menuitem");
  expect(items.length).toBeGreaterThan(0);
  for (const item of items) {
    const leadingIcon = item.querySelector("svg[aria-hidden='true']");
    expect(
      leadingIcon,
      `missing leading icon on ${item.textContent}`,
    ).not.toBeNull();
  }

  // Shortcuts inside menu items use DropdownMenuShortcut, never raw Kbd.
  expect(menu.querySelectorAll('[data-slot="kbd"]')).toHaveLength(0);
  expect(
    menu.querySelectorAll('[data-slot="dropdown-menu-shortcut"]').length,
  ).toBeGreaterThanOrEqual(4);
  expect(within(menu).getAllByRole("separator")).toHaveLength(2);

  // Clicking "Blocked by…" still opens the blocker link dialog cleanly.
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Blocked by…" }));
  expect(openLink).toHaveBeenCalledWith(
    "blocked_by",
    screen.getByRole("button", { name: "Add ticket property" }),
  );
});

test("Project and Plan menu gives both choices leading icons and replaces raw Kbd with DropdownMenuShortcut", async () => {
  const ticket = makeTicket({ project_id: "p1", plan_id: "pl1" });
  render(
    <TestOpenTicket ticket={ticket}>
      <StatusLineRegion>
        <TicketContextLine
          projects={projects}
          plans={plans}
          work={makeWork(ticket)}
          select={vi.fn()}
          onOpenSubtickets={vi.fn()}
        />
      </StatusLineRegion>
    </TestOpenTicket>,
  );

  fireEvent.keyDown(
    screen.getByRole("button", { name: "Project / Plan: Core / Q3" }),
    { key: "Enter" },
  );
  await act(async () => {});

  const menu = screen.getByRole("menu");
  const items = within(menu).getAllByRole("menuitem");
  expect(items).toHaveLength(2);
  for (const item of items) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
  expect(menu.querySelectorAll('[data-slot="kbd"]')).toHaveLength(0);
  const shortcuts = menu.querySelectorAll(
    '[data-slot="dropdown-menu-shortcut"]',
  );
  expect(shortcuts).toHaveLength(1);
  expect(shortcuts[0]?.textContent).toBe("L");
});

test("a ticket tab keeps its Plan link and can open the contextual move picker", async () => {
  const ticket = makeTicket({ plan_id: "pl1" });
  render(
    <TestOpenTicket ticket={ticket}>
      <StatusLineRegion>
        <TicketContextLine
          projects={projects}
          plans={plans}
          work={makeWork(ticket)}
          select={vi.fn()}
          onOpenSubtickets={vi.fn()}
          openPlan={vi.fn()}
        />
      </StatusLineRegion>
    </TestOpenTicket>,
  );
  expect(screen.getByRole("button", { name: "Open Plan Q3" })).toBeTruthy();
  const add = screen.getByRole("button", { name: "Add ticket property" });
  fireEvent.keyDown(add, { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Move to Plan…" }),
  );
  expect(
    await screen.findByRole("option", { name: "Q3", selected: true }),
  ).toBeTruthy();
});

test("rail properties cap visible tags at 4 and open a portal 2-column tags popover on +N", async () => {
  const tags = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"];
  const ticket = makeTicket({
    project_id: "p1",
    plan_id: "pl1",
    tags,
    prerequisites: [
      {
        reference: "T-KQ9",
        title: "Wait for DB",
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
    ],
  });
  const work = makeWork(ticket);

  render(
    <TestOpenTicket ticket={ticket}>
      <StatusLineRegion>
        <TicketContextLine
          rail
          projects={projects}
          plans={plans}
          work={work}
          select={vi.fn()}
          onOpenSubtickets={vi.fn()}
          subtickets={
            <div className="linked-work-disclosure">
              <button
                type="button"
                className="ui-disclosure-trigger"
                aria-expanded="false"
              >
                <svg className="ticket-subtickets-chevron" aria-hidden="true" />
                <svg className="ticket-subtickets-ring" aria-hidden="true" />
                <span>0 of 2</span>
              </button>
            </div>
          }
        />
      </StatusLineRegion>
    </TestOpenTicket>,
  );

  const rail = screen.getByRole("group", { name: "Ticket properties" });
  expect(rail.classList.contains("ticket-rail-properties")).toBe(true);
  expect(
    within(rail).getByRole("heading", { name: "Properties" }),
  ).toBeTruthy();
  const toggle = within(rail).getByRole("button", {
    name: "Properties",
    expanded: true,
  });
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(
    within(rail).queryByRole("button", { name: /^Blocked by T-KQ9/ }),
  ).toBeNull();
  fireEvent.click(toggle);
  for (const visible of ["alpha", "beta", "gamma", "delta"]) {
    expect(within(rail).getByText(visible)).toBeTruthy();
  }
  expect(within(rail).queryByText("epsilon")).toBeNull();
  expect(within(rail).queryByText("zeta")).toBeNull();

  // All rail rows keep a leading icon/dot marker in the first visual slot.
  expect(
    within(rail)
      .getByRole("button", { name: /^Blocked by T-KQ9/ })
      .querySelector("[data-slot='status-dot'], svg"),
  ).not.toBeNull();

  // Interactive +2 button opens a portal 2-column popover with all 6 tags.
  const more = within(rail).getByRole("button", { name: "Show all 6 tags" });
  fireEvent.click(more);
  const popover = await screen.findByRole("dialog", { name: "All tags" });
  expect(popover.closest(".ticket-rail-properties")).toBeNull();
  expect(popover.getAttribute("data-tag-columns")).toBe("2");
  for (const tag of tags) {
    expect(within(popover).getByText(tag)).toBeTruthy();
  }
});

test("the Agent row shows an assigned Agent, and an unassigned ticket offers it under +", async () => {
  const line = (ticket: Ticket) => (
    <TestReads>
      <TestOpenTicket ticket={ticket}>
        <StatusLineRegion>
          <TicketContextLine
            rail
            projects={projects}
            plans={plans}
            work={makeWork(ticket)}
            select={vi.fn()}
            onOpenSubtickets={vi.fn()}
          />
        </StatusLineRegion>
      </TestOpenTicket>
    </TestReads>
  );
  const shown = render(
    line(
      makeTicket({
        assigned_agent: {
          id: "folio",
          name: "Folio",
          handle: "folio",
          avatar: "",
          available: false,
        },
      }),
    ),
  );
  expect(
    screen.getByRole("button", { name: "Agent: Folio, unavailable" })
      .textContent,
  ).toBe("Folio · Unavailable");
  shown.unmount();

  render(line(makeTicket()));
  expect(screen.queryByRole("button", { name: /^Agent:/ })).toBeNull();
  fireEvent.keyDown(screen.getByRole("button", { name: "Add property" }), {
    key: "Enter",
  });
  await act(async () => {});
  vi.useFakeTimers();
  fireEvent.click(screen.getByRole("menuitem", { name: "Agent" }));
  await act(async () => {
    await vi.runAllTimersAsync();
  });
  vi.useRealTimers();
  expect(screen.getByRole("button", { name: "Agent: Empty" })).toBeTruthy();
  expect(screen.getByRole("dialog", { name: "Agent" })).toBeTruthy();
});

test("a ticket opens the current step in its resolved workflow and Project", () => {
  const open = vi.fn();
  const ticket = makeTicket({
    project_id: "p1",
    place: {
      workflow: { id: "bugs", name: "Bug Fixing" },
      step: {
        id: "fix",
        name: "Fixing",
        kind: "In progress",
        color: "teal",
        default: true,
        start: false,
      },
      ticket_type: null,
    },
  });
  render(
    <TestOpenTicket ticket={ticket}>
      <WorkflowNavigation.Provider value={open}>
        <TicketContextLine
          projects={projects}
          plans={plans}
          work={makeWork(ticket)}
          select={vi.fn()}
          onOpenSubtickets={vi.fn()}
        />
      </WorkflowNavigation.Provider>
    </TestOpenTicket>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Bug Fixing" }));
  expect(open).toHaveBeenCalledWith({
    destination: { id: "bugs", step: "fix", projectId: "p1" },
  });
});
