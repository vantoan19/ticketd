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
import type { Project, Ticket } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { TestOpenTicket } from "./open-ticket/testing";
import { TicketContextLine } from "./TicketContextLine";
import type { LinkedWorkState } from "./useLinkedWork";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(cleanup);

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
  expect(openLink).toHaveBeenCalledWith("blocked_by");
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
