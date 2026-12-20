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
import { planWorkFixture } from "@/test/plan-work-fixture";
import { TestReads } from "@/lib/workspace-reads/testing";

// The Plan Overview's shell: the Dual-Column Split, the Tickets rail, the #670
// ticket-open navigator and the narrow `Plan | Tickets` switch. Nothing here
// looks inside the record column (it is another ticket's); only the rail.

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

// The record column is another ticket's: stand in for it with the §8 props, so
// these tests hold with the stub or the real column.
const stand = vi.hoisted(() => ({ unread: false, text: "" }));
vi.mock("./record/PlanRecordColumn", async () => {
  const { useEffect } = await import("react");
  return {
    PlanRecordColumn: ({
      head,
      wrapUp,
      visible,
      onUnreadChange,
    }: {
      head: unknown;
      wrapUp: unknown;
      visible: boolean;
      onUnreadChange?: (unread: boolean) => void;
    }) => {
      useEffect(() => onUnreadChange?.(stand.unread), [onUnreadChange]);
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
const resize = (width: number) =>
  observers
    .filter((one) => one.target?.classList.contains("plan-workspace"))
    .forEach((one) => one.report(width));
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
}
// Found by its class, so a pane the switch hides is still found.
const rail = () => document.querySelector<HTMLElement>(".plan-overview-rail")!;
const column = () => screen.getByTestId("plan-record-column");
const overview = () => document.querySelector<HTMLElement>(".plan-overview")!;

test("a wide Overview is two panes, the Plan's record beside its tickets rail", async () => {
  await openOverview();
  expect(overview().dataset.layout).toBe("split");
  const split = document.querySelector(".plan-overview-split")!;
  expect(split.contains(column())).toBe(true);
  expect(split.contains(rail())).toBe(true);
  expect(rail().contains(column())).toBe(false);
  // Both panes are on show, and there is no switch between them.
  expect(column().closest("[hidden]")).toBeNull();
  expect(rail().hasAttribute("hidden")).toBe(false);
  expect(screen.queryByRole("radio", { name: "Tickets" })).toBeNull();
  // The record column gets the title and no links row.
  expect(
    within(column()).getByRole("heading", { name: "Launch", level: 1 }),
  ).toBeTruthy();
  expect(document.querySelector(".plan-overview-links")).toBeNull();
});

test("the rail has progress, grouped tickets, changes and ticket files, with no view switch", async () => {
  await openOverview();
  const inRail = within(rail());
  await inRail.findByText(/1 of 4 done/);
  await inRail.findByText("Needs you");
  for (const label of ["In progress", "Ready"])
    expect(
      inRail.getAllByRole("heading", { name: new RegExp(label) }).length,
    ).toBeGreaterThan(0);
  expect(
    inRail.getAllByRole("button", { name: /Approve the release/ }).length,
  ).toBeGreaterThan(0);
  const changes = await inRail.findByRole("heading", {
    name: "Since you last looked",
  });
  const files = await inRail.findByRole("heading", { name: /Ticket files/ });
  // The order is Progress, tickets, Since you last looked, Ticket files.
  const order = [
    inRail.getByText(/of 4 done/),
    inRail.getByText("Needs you"),
    changes,
    files,
  ];
  order
    .slice(1)
    .forEach((node, index) =>
      expect(
        order[index]!.compareDocumentPosition(node) &
          Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy(),
    );
  expect(inRail.queryByRole("radiogroup")).toBeNull();
  expect(inRail.queryByRole("tab")).toBeNull();
});

test("the rail and the record column never mix: a Plan update and Plan file stay out of the rail, a ticket file out of the column", async () => {
  stand.text = "Wave one merged · Plan deck";
  await openOverview();
  const inRail = within(rail());
  await inRail.findByRole("heading", { name: /Ticket files/ });
  await inRail.findByRole("button", { name: "Release checklist, PDF" });
  expect(within(column()).getByText(/Wave one merged/)).toBeTruthy();
  expect(inRail.queryByText(/Wave one merged/)).toBeNull();
  expect(inRail.queryByText(/Plan deck/)).toBeNull();
  expect(within(column()).queryByText("Release checklist")).toBeNull();
  // Member changes are in the rail only.
  expect(within(column()).queryByText(/Since you last looked/)).toBeNull();
});

test("choosing a ticket keeps only the tickets, as the navigator beside it, and Escape restores both panes", async () => {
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
  await waitFor(() => expect(overview().dataset.layout).toBe("split"));
  expect(screen.getByTestId("plan-record-column")).toBeTruthy();
});

test("below the stack width a Plan | Tickets switch shows one pane at a time, both kept mounted", async () => {
  paneWidth = 700;
  stand.unread = true;
  render(
    <TestReads>
      <Harness />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => {
    resize(700);
    handle.workspace!.scope("all", "all", plan.id);
    handle.workspace!.setPlanView("overview");
  });
  await waitFor(() => expect(overview().dataset.layout).toBe("narrow"));
  const plans = screen.getByRole("radio", { name: /^Plan/ });
  const tickets = screen.getByRole("radio", { name: /^Tickets/ });
  expect(plans.getAttribute("aria-checked")).toBe("true");
  // A Plan update newer than the last look lights the 6px dot on `Plan`.
  expect(within(plans).getByText(/new update/)).toBeTruthy();
  expect(within(tickets).queryByText(/new update/)).toBeNull();
  expect(column().closest("[hidden]")).toBeNull();
  expect(rail().hasAttribute("hidden")).toBe(true);
  // The hidden pane is still mounted.
  expect(within(rail()).queryByText("Needs you")).not.toBeNull();

  fireEvent.click(tickets);
  await waitFor(() => expect(rail().hasAttribute("hidden")).toBe(false));
  expect(column().closest("[hidden]")).not.toBeNull();
  fireEvent.click(plans);
  await waitFor(() => expect(rail().hasAttribute("hidden")).toBe(true));
});

test("the narrow Plan segment has no dot when nothing is unread", async () => {
  paneWidth = 700;
  render(
    <TestReads>
      <Harness />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => {
    resize(700);
    handle.workspace!.scope("all", "all", plan.id);
    handle.workspace!.setPlanView("overview");
  });
  await waitFor(() => expect(overview().dataset.layout).toBe("narrow"));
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
    within(column())
      .getByRole("heading", { name: "Launch" })
      .getAttribute("data-archived"),
  ).toBe("true");
  expect(within(rail()).queryByRole("status")).toBeNull();
});

test("while the Plan loads the rail shows a skeleton and the column its head", async () => {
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
    expect(screen.queryByRole("status", { name: "Loading Plan" })).toBeNull();
    expect(
      screen.queryByRole("status", { name: "Loading tickets" }),
    ).toBeNull();

    act(() => void vi.advanceTimersByTime(1));
    const planLoading = screen.getByRole("status", { name: "Loading Plan" });
    expect(
      screen.getByRole("status", { name: "Loading tickets" }),
    ).toBeTruthy();
    expect(
      [...planLoading.querySelectorAll('[data-slot="skeleton"]')].every((el) =>
        el.hasAttribute("data-immediate"),
      ),
    ).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});
