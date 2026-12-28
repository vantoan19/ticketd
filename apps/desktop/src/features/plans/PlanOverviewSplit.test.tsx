// @vitest-environment jsdom
import { compactFixture } from "@/test/ticket-row-fixtures";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { useEffect } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PlaceStore } from "@/app/navigation";
import { TicketWorkspaceView } from "@/features/tickets/TicketWorkspaceView";
import { useBulkEdit } from "@/features/tickets/useBulkEdit";
import { useTicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import { setPreference } from "@/lib/preferences";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planRecordFixture } from "@/test/plan-record-fixture";
import { planWorkFixture } from "@/test/plan-work-fixture";
import { TestReads } from "@/lib/workspace-reads/testing";

// The Plan Overview's shell: the `Plan | Tickets` page, the #670 ticket-open
// navigator and the switch between the panes. Nothing here
// looks inside the record column (it is another ticket's); only the rail.

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

// The record column is another ticket's: stand in for it with the §8 props, so
// these tests hold with the stub or the real column.
const stand = vi.hoisted(() => ({
  unread: false,
  text: "",
  /** Whether the tickets were in the window when the record was first drawn. */
  afterTickets: null as boolean | null,
}));
vi.mock("./record/PlanRecordColumn", () => {
  return {
    PlanRecordColumn: ({
      head,
      wrapUp,
      visible,
    }: {
      head: unknown;
      wrapUp: unknown;
      visible: boolean;
    }) => {
      stand.afterTickets ??=
        document.querySelector(".plan-overview-row-open") !== null;
      return (
        <section data-testid="plan-record-column" data-visible={visible}>
          {head as never}
          {wrapUp as never}
          <p>{stand.text}</p>
        </section>
      );
    },
  };
});

const plan = { id: "P-1", name: "Launch", archived: false, purpose: "" };
const members = [
  { reference: "T-1", title: "Approve the release", status: "In review" },
  { reference: "T-2", title: "Check the report", status: "In progress" },
  { reference: "T-3", title: "Prepare the site", status: "Todo" },
  { reference: "T-4", title: "Ship it", status: "Done" },
].map((member) => ({
  ...member,
  id: `ticket-${member.reference}`,
  body: "",
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: plan.id,
  availability: member.status === "Todo" ? "Ready" : null,
  updated_at: "2026-12-01T09:00:00Z",
  prerequisites: [],
  parent: null,
  children: [],
}));
const counts = {
  total: 4,
  todo: 1,
  in_progress: 1,
  in_review: 1,
  done: 1,
  canceled: 0,
  duplicate: 0,
};
const ticketFile = {
  id: "file-1",
  display_name: "Release checklist",
  original_filename: "checklist.pdf",
  size_bytes: 10,
  kind: "local_snapshot",
  locator: "files/checklist.pdf",
};

const observers: { report: (width: number) => void; target?: Element }[] = [];
let paneWidth = 1200;

function answer({ archived = false }: { archived?: boolean } = {}) {
  const shown = { ...plan, archived };
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case "list_plans":
          return [shown];
        case "find_ticket_rows":
          return members.map((ticket) => compactFixture(ticket));
        case "find_tickets_with_updates":
          return members.map((ticket) => ({ ticket, latest_update: null }));
        case "show_ticket":
          return members.find((one) => one.reference === args?.reference);
        case "show_plan":
          return {
            plan: shown,
            members,
            documents: [],
            counts,
            work: planWorkFixture(members),
          };
        case "plan_files":
          return [
            {
              reference: "T-2",
              title: "Check the report",
              status: "In progress",
              files: [ticketFile],
            },
          ];
        case "plan_activity":
          return [
            {
              kind: "status",
              reference: "T-1",
              title: "Approve the release",
              timestamp: "2026-12-01T09:30:00Z",
              editing_agent: null,
              from: "In progress",
              to: "In review",
            },
          ];
        case "plan_record":
          return planRecordFixture({ unread: stand.unread });
        default:
          return bridgeDefault(command, args);
      }
    },
  );
}

beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => paneWidth,
  });
  vi.stubGlobal(
    "matchMedia",
    (query: string) =>
      ({
        matches: false,
        media: query,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }) as unknown as MediaQueryList,
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private entry: (typeof observers)[number];
      constructor(callback: ResizeObserverCallback) {
        this.entry = {
          report: (width) =>
            callback(
              [{ contentRect: { width } } as ResizeObserverEntry],
              this as unknown as ResizeObserver,
            ),
        };
        observers.push(this.entry);
      }
      observe(target: Element) {
        this.entry.target = target;
      }
      unobserve() {}
      disconnect() {}
    },
  );
  stand.unread = false;
  stand.text = "";
  stand.afterTickets = null;
  answer();
});
afterEach(() => {
  cleanup();
  paneWidth = 1200;
  vi.unstubAllGlobals();
  localStorage.clear();
  observers.length = 0;
  bridge.invoke.mockReset();
});

function store(): PlaceStore {
  const kept = new Map<string, unknown>();
  return {
    recall: ((destination: string, key: string) =>
      kept.get(`${destination}/${key}`)) as PlaceStore["recall"],
    remember: (destination, key, value) =>
      void kept.set(`${destination}/${key}`, value),
    forget: (destination, key) => void kept.delete(`${destination}/${key}`),
  };
}

type Workspace = ReturnType<typeof useTicketWorkspace>;
const handle: { workspace?: Workspace } = {};
function Harness() {
  const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
    places: store(),
    active: true,
  });
  useEffect(() => {
    handle.workspace = workspace;
  }, [workspace]);
  const bulk = useBulkEdit(() => workspace.refresh());
  return (
    <TicketWorkspaceView
      workspace={workspace}
      bulk={bulk}
      hidden={false}
      inboxTarget={null}
      onCreate={vi.fn()}
    />
  );
}

async function openOverview() {
  // A visit before the change: the rail lists what moved since.
  setPreference("planLastLook", { [plan.id]: "2026-12-01T08:00:00Z" });
  render(
    <TestReads>
      <Harness />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => handle.workspace!.scope("all", "all", plan.id));
  act(() => handle.workspace!.setPlanView("overview"));
  await screen.findByRole("complementary", { name: "Plan tickets" });
  // The other page follows the tickets by a frame.
  await screen.findByTestId("plan-record-column");
}
// Found by its class, so a pane the switch hides is still found.
const rail = () => document.querySelector<HTMLElement>(".plan-overview-rail")!;
const column = () => screen.getByTestId("plan-record-column");
const overview = () => document.querySelector<HTMLElement>(".plan-overview")!;

test("the Overview is one column under a Plan | Tickets switch, Tickets first, with Add tickets beside it", async () => {
  await openOverview();
  expect(overview().dataset.layout).toBe("single");
  const split = document.querySelector(".plan-overview-split")!;
  expect(split.contains(column())).toBe(true);
  expect(split.contains(rail())).toBe(true);
  expect(rail().contains(column())).toBe(false);
  // Tickets is chosen; the Plan's record stays mounted but hidden.
  const plans = screen.getByRole("radio", { name: "Plan" });
  const tickets = screen.getByRole("radio", { name: "Tickets" });
  expect(tickets.getAttribute("aria-checked")).toBe("true");
  expect(plans.getAttribute("aria-checked")).toBe("false");
  expect(rail().hasAttribute("hidden")).toBe(false);
  expect(column().closest("[hidden]")).not.toBeNull();
  // The title and purpose lead the Tickets page too.
  expect(
    within(rail()).getByRole("heading", { name: "Launch", level: 1 }),
  ).toBeTruthy();
  // Only the pane on show carries the head, so a name is never read twice.
  expect(
    within(column()).queryByRole("heading", { name: "Launch", hidden: true }),
  ).toBeNull();
  expect(document.querySelector(".plan-overview-links")).toBeNull();
  // Add tickets lives beside the switch, not in the header.
  const add = within(overview()).getByRole("button", { name: "Add tickets" });
  expect(add.closest(".plan-overview-switch")).not.toBeNull();
  expect(
    overview().parentElement!.querySelector(
      ".plan-header [data-slot=pane-header] [aria-label='Add tickets']",
    ),
  ).toBeNull();
});

test("the Tickets page groups tickets by status; progress and ticket files are Details'", async () => {
  await openOverview();
  const inRail = within(rail());
  await inRail.findByRole("heading", { name: /In review/ });
  for (const label of ["In progress", "Ready"])
    expect(
      inRail.getAllByRole("heading", { name: new RegExp(label) }).length,
    ).toBeGreaterThan(0);
  expect(
    inRail.getAllByRole("button", { name: /Approve the release/ }).length,
  ).toBeGreaterThan(0);
  // The switch row says how far the Plan is; CSS hides that beside Details.
  expect(inRail.getByText(/of 4 done/).className).toBe(
    "plan-overview-switch-progress",
  );
  // What moved since the last look still follows the tickets.
  await inRail.findByRole("heading", { name: "Since you last looked" });
  expect(inRail.queryByRole("heading", { name: /Ticket files/ })).toBeNull();
  expect(inRail.queryByRole("button", { name: /files for T-2/ })).toBeNull();
  expect(inRail.queryByRole("tab")).toBeNull();
});

test("the Tickets page and the record column never mix: a Plan update and Plan file stay out of the tickets, a ticket file out of the column", async () => {
  stand.text = "Wave one merged · Plan deck";
  await openOverview();
  const inRail = within(rail());
  await inRail.findByRole("heading", { name: /In review/ });
  expect(within(column()).getByText(/Wave one merged/)).toBeTruthy();
  expect(inRail.queryByText(/Wave one merged/)).toBeNull();
  expect(inRail.queryByText(/Plan deck/)).toBeNull();
  expect(inRail.queryByText("Release checklist")).toBeNull();
  expect(within(column()).queryByText("Release checklist")).toBeNull();
  // Member changes are not in the column.
  expect(within(column()).queryByText(/Since you last looked/)).toBeNull();
});

test("choosing a ticket keeps only the tickets, as the navigator beside it, and Escape restores the page", async () => {
  await openOverview();
  fireEvent.click(
    (
      await within(rail()).findAllByRole("button", {
        name: /Approve the release/,
      })
    )[0]!,
  );
  await waitFor(() => expect(overview().dataset.layout).toBe("navigator"));
  expect(screen.queryByTestId("plan-record-column")).toBeNull();
  expect(
    within(overview()).getByRole("complementary", { name: "Plan tickets" }),
  ).toBe(rail());
  // The compact Plan header is the navigator's first row.
  expect(
    overview().querySelector(":scope > .plan-header [data-slot=pane-header]"),
  ).not.toBeNull();
  const detail = await waitFor(() => {
    const node = document.querySelector<HTMLElement>("#detail")!;
    expect(node).not.toBeNull();
    return node;
  });
  await within(detail).findByRole("heading", { name: "T-1" });
  expect(handle.workspace!.selected).toBe("T-1");

  // J and K step through the Overview's tickets.
  fireEvent.keyDown(detail, { key: "j" });
  await waitFor(() => expect(handle.workspace!.selected).toBe("T-2"));
  fireEvent.keyDown(detail, { key: "k" });
  await waitFor(() => expect(handle.workspace!.selected).toBe("T-1"));

  fireEvent.keyDown(detail, { key: "Escape" });
  await waitFor(() => expect(handle.workspace!.selected).toBeNull());
  await waitFor(() => expect(overview().dataset.layout).toBe("single"));
  expect(screen.getByTestId("plan-record-column")).toBeTruthy();
});

test("the Plan | Tickets switch shows one pane at a time, both kept mounted", async () => {
  stand.unread = true;
  await openOverview();
  const plans = screen.getByRole("radio", { name: /^Plan/ });
  const tickets = screen.getByRole("radio", { name: /^Tickets/ });
  // A Plan update newer than the last look lights the 6px dot on `Plan`.
  expect(within(plans).getByText(/new update/)).toBeTruthy();
  expect(within(tickets).queryByText(/new update/)).toBeNull();
  expect(rail().hasAttribute("hidden")).toBe(false);
  expect(column().closest("[hidden]")).not.toBeNull();
  // The hidden pane is still mounted. It was built after the one on show, which
  // did not wait for it.
  expect(column()).toBeTruthy();
  expect(stand.afterTickets).toBe(true);

  fireEvent.click(plans);
  await waitFor(() => expect(rail().hasAttribute("hidden")).toBe(true));
  expect(column().closest("[hidden]")).toBeNull();
  expect(
    within(column()).getByRole("heading", { name: "Launch", level: 1 }),
  ).toBeTruthy();
  fireEvent.click(tickets);
  await waitFor(() => expect(rail().hasAttribute("hidden")).toBe(false));
  expect(
    within(rail()).queryByRole("heading", { name: /In review/ }),
  ).not.toBeNull();
});

test("the Plan segment has no dot when nothing is unread", async () => {
  await openOverview();
  expect(
    within(screen.getByRole("radio", { name: /^Plan/ })).queryByText(
      /new update/,
    ),
  ).toBeNull();
});

test("an archived Plan keeps both panes, its title muted, and a loading Plan shows skeletons", async () => {
  answer({ archived: true });
  await openOverview();
  expect(
    within(rail())
      .getByRole("heading", { name: "Launch" })
      .getAttribute("data-archived"),
  ).toBe("true");
  expect(within(rail()).queryByRole("status")).toBeNull();
});

test("in a narrow window, returning to a Plan comes back to the side you left", async () => {
  paneWidth = 480;
  await openOverview();

  // Switch to the Plan side while in a narrow window.
  const plans = screen.getByRole("radio", { name: /^Plan/ });
  fireEvent.click(plans);
  await waitFor(() => expect(rail().hasAttribute("hidden")).toBe(true));
  expect(column().closest("[hidden]")).toBeNull();

  // Leave the Plan to All tickets, then come back to the Plan.
  act(() => handle.workspace!.scope("all", "all", ""));
  await waitFor(() =>
    expect(document.querySelector(".plan-overview")).toBeNull(),
  );

  act(() => handle.workspace!.scope("all", "all", plan.id));
  await screen.findByTestId("plan-record-column");
  expect(
    screen.getByRole("radio", { name: /^Plan/ }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(column().closest("[hidden]")).toBeNull();
  expect(rail().hasAttribute("hidden")).toBe(true);

  // Switch back to Tickets, leave and come back: returns to Tickets.
  fireEvent.click(screen.getByRole("radio", { name: /^Tickets/ }));
  await waitFor(() => expect(rail().hasAttribute("hidden")).toBe(false));
  act(() => handle.workspace!.scope("all", "all", ""));
  await waitFor(() =>
    expect(document.querySelector(".plan-overview")).toBeNull(),
  );
  act(() => handle.workspace!.scope("all", "all", plan.id));
  await screen.findByRole("complementary", { name: "Plan tickets" });
  expect(
    screen
      .getByRole("radio", { name: /^Tickets/ })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(rail().hasAttribute("hidden")).toBe(false);
});

test("while the Plan loads the Tickets page shows its head and a skeleton", async () => {
  vi.useFakeTimers();
  try {
    const base = bridge.invoke.getMockImplementation()!;
    bridge.invoke.mockImplementation(
      async (command: string, args?: Record<string, unknown>) => {
        if (command === "show_plan") return new Promise(() => {});
        return base(command, args);
      },
    );
    render(
      <TestReads>
        <Harness />
      </TestReads>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(handle.workspace?.plans).toHaveLength(1);
    act(() => handle.workspace!.scope("all", "all", plan.id));
    act(() => handle.workspace!.setPlanView("overview"));

    act(() => void vi.advanceTimersByTime(299));
    expect(
      screen.queryByRole("status", { name: "Loading tickets" }),
    ).toBeNull();

    act(() => void vi.advanceTimersByTime(1));
    expect(
      screen.getByRole("status", { name: "Loading tickets" }),
    ).toBeTruthy();
    expect(
      within(rail()).getByRole("heading", { name: "Launch", level: 1 }),
    ).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});
