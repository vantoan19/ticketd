// @vitest-environment jsdom
/** The Agent's face on a Board column, and the two ways from there. */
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
  status("Published", "Done"),
];
const project = {
  id: "press",
  name: "Press kit",
  path: "/press",
  paths: ["/press"],
  statuses,
};
const agent = {
  id: "folio",
  name: "Folio",
  handle: "folio",
  handle_ambiguous: false,
  avatar: "owl",
  description: "",
  instructions: "",
  preferences: "",
  runs_with: { harness: "claude", model: null },
  advisers: [],
};
const automation = (id: string, to: string, enabled: boolean) => ({
  id,
  name: id,
  trigger: {
    kind: "status_changed",
    from: null,
    to: to === "idea" ? "Todo" : "In progress",
    to_project_status: to,
  },
  conditions: [],
  steps: [
    { id: "s", kind: "run_agent", agent_id: "folio", execution_folder: "/x" },
  ],
  enabled,
  arrived_off: false,
  problems: [],
  has_ticket: true,
});

const ticket = {
  id: "1",
  local_number: 1,
  reference: "T-KQ1",
  title: "Ticket 1",
  body: "",
  status: "In progress" as const,
  project_status: { id: "drafting", name: "Drafting", color: "teal" as const },
  trashed: false,
  tags: [],
  project_id: "press",
  plan_id: null,
  availability: null,
  parent: null,
  children: [],
  prerequisites: [],
};

beforeEach(() => {
  vi.useFakeTimers();
  bridge.invoke.mockReset();
  bridge.invoke.mockImplementation(
    async (command: string, args?: { withContinuation?: boolean }) => {
      if (command === "workspace_change_token") return 0;
      if (command === "list_projects") return [project];
      if (command === "list_plans") return [];
      if (command === "agent_list") return [agent];
      if (command === "automation_list")
        return [
          automation("Draft it", "drafting", true),
          automation("Not yet", "idea", false),
        ];
      if (command === "project_statuses")
        return {
          own: true,
          statuses: statuses.map((item) => ({ ...item, tickets: 0 })),
        };
      if (command === "find_ticket_rows") {
        const rows = [
          { ...compactFixture(ticket), project_status: ticket.project_status },
        ];
        return args?.withContinuation ? { rows, next_offset: null } : rows;
      }
      if (command === "count_tickets")
        return {
          total: 1,
          todo: 0,
          in_progress: 1,
          in_review: 0,
          done: 0,
          canceled: 0,
          duplicate: 0,
          project_statuses: { drafting: 1 },
        };
      if (command === "find_tickets_with_updates") return [];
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
    // The pages are loaded when they are first asked for.
    await vi.dynamicImportSettled();
    await vi.advanceTimersByTimeAsync(ms);
  });
}

test("a column shows who starts there while that is on, and leads to the status and its Automation", async () => {
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Press kit/ }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  await settle(500);

  const faces = screen.getAllByRole("button", {
    name: /starts when a ticket gets here$/,
  });
  // The one for Idea is off.
  expect(faces).toHaveLength(1);
  expect(faces[0]!.closest("section")!.textContent).toContain("Drafting");
  fireEvent.click(faces[0]!);
  await settle(500);
  expect(screen.getByRole("heading", { name: /Workflow$/ })).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: /^Drafting, / })
      .getAttribute("aria-pressed"),
  ).toBe("true");

  fireEvent.click(
    screen.getByRole("button", {
      name: "When a ticket gets here: Draft it, on",
    }),
  );
  await settle(500);
  expect(screen.getByRole("heading", { name: "Draft it" })).toBeTruthy();
});

test("No project shows exact Workspace starts and opens the Workspace Workflow step", async () => {
  const answer = bridge.invoke.getMockImplementation()!;
  const unlinked = { ...ticket, project_id: null };
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "sidebar_counts") return sidebarCountsFixture([unlinked]);
    if (command === "workspace_status_columns") return statuses;
    if (command === "workspace_statuses")
      return {
        own: true,
        statuses: statuses.map((item) => ({ ...item, tickets: 1 })),
      };
    if (command === "find_ticket_rows") {
      const filter = args?.filter;
      const rows =
        !filter?.unlinked || filter.project_statuses?.includes("drafting")
          ? [
              {
                ...compactFixture(unlinked),
                project_status: unlinked.project_status,
              },
            ]
          : [];
      return args?.withContinuation ? { rows, next_offset: null } : rows;
    }
    return answer(command, args);
  });
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  await settle(500);
  expect(
    screen.queryByRole("button", { name: /starts when a ticket gets here$/ }),
  ).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "No project" }));
  await settle(500);
  const column = within(
    screen.getByRole("region", { name: "Drafting column" }),
  );
  fireEvent.click(
    column.getByRole("button", {
      name: "Folio starts when a ticket gets here",
    }),
  );
  await settle(500);
  expect(screen.getByRole("heading", { name: /Workflow$/ })).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: /^Drafting, / })
      .getAttribute("aria-pressed"),
  ).toBe("true");
});
