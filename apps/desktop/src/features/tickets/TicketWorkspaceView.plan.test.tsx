// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { useEffect, useState } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PlaceStore } from "@/app/navigation";
import { bridgeDefault } from "@/test/bridge-defaults";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketWorkspaceView } from "./TicketWorkspaceView";
import { useBulkEdit } from "./useBulkEdit";
import { useTicketWorkspace } from "./useTicketWorkspace";

// A Plan's list and header keep their state while the workspace changes shape
// (to the narrow layout) or is left and shown again.

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const plan = { id: "P-1", name: "Launch", archived: false, purpose: "" };
const ticket = {
  id: "1",
  reference: "T-KQ1",
  title: "First",
  body: "",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: plan.id,
  availability: "Ready",
  prerequisites: [],
  parent: null,
  children: [],
};
const counts = {
  total: 1,
  todo: 1,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};

/** The pane's own observers; many components watch their own sizes too. */
const observers: { report: (width: number) => void; target?: Element }[] = [];
const resize = (width: number) =>
  observers
    .filter((one) => one.target?.classList.contains("plan-workspace"))
    .forEach((one) => one.report(width));
let paneWidth = 1000;
const clientWidth = Object.getOwnPropertyDescriptor(
  HTMLElement.prototype,
  "clientWidth",
);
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
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case "list_plans":
          return [plan];
        case "find_tickets_with_updates":
          return [{ ticket, latest_update: null }];
        case "show_ticket":
          return ticket;
        case "show_plan":
          return { plan, members: [ticket], documents: [], counts };
        default:
          return bridgeDefault(command, args);
      }
    },
  );
});
afterEach(() => {
  cleanup();
  if (clientWidth)
    Object.defineProperty(HTMLElement.prototype, "clientWidth", clientWidth);
  paneWidth = 1000;
  vi.unstubAllGlobals();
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
const handle: { workspace?: Workspace; show?: (shown: boolean) => void } = {};
function Harness({ places }: { places: PlaceStore }) {
  const [shown, setShown] = useState(true);
  const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
    places,
    active: shown,
  });
  useEffect(() => {
    handle.show = setShown;
    handle.workspace = workspace;
  }, [workspace]);
  const bulk = useBulkEdit(workspace.refresh);
  return (
    <TicketWorkspaceView
      workspace={workspace}
      bulk={bulk}
      hidden={!shown}
      inboxTarget={null}
      onCreate={vi.fn()}
    />
  );
}
async function openPlan(places = store()) {
  render(
    <TestReads>
      <Harness places={places} />
    </TestReads>,
  );
  await waitFor(() => expect(handle.workspace?.plans).toHaveLength(1));
  act(() => handle.workspace!.scope("all", "all", plan.id));
  act(() => handle.workspace!.setPlanView("tickets"));
}

test("a Plan's list comes back scrolled where it was left, when shown again with no new read", async () => {
  const places = store();
  places.remember("tickets", "all:all:P-1", {
    filters: {
      query: "",
      plan: plan.id,
      status: "",
      availability: "",
      tags: "",
      tagGroups: [],
      family: "",
      source: "all",
    },
    selected: null,
    expanded: false,
    scroll: 120,
    planView: "tickets",
  });
  await openPlan(places);
  await screen.findByRole("button", { name: /First/ });
  const rows = () => document.querySelector(".ticket-scroll") as HTMLElement;

  act(() => handle.show!(false));
  rows().scrollTop = 0;
  // Choosing the Plan again from the sidebar shows the workspace once more.
  act(() => {
    handle.show!(true);
    handle.workspace!.scope("all", "all", plan.id);
  });
  expect(rows().scrollTop).toBe(120);
});

test("a Plan header's unfinished rename survives the workspace folding to its narrow layout", async () => {
  await openPlan();
  await screen.findByRole("button", { name: /First/ });
  act(() => handle.workspace!.open("T-KQ1"));
  // With a ticket open beside the list, the header is the list pane's first row.
  await waitFor(() =>
    expect(document.querySelector(".ticket-list [data-slot=pane-header]")).toBe(
      document.querySelector("[data-slot=pane-header]"),
    ),
  );
  fireEvent.keyDown(document.body, { key: "F2" });
  const field = await screen.findByRole("textbox", { name: "Plan name" });
  fireEvent.change(field, { target: { value: "Launch, half typed" } });
  expect(document.querySelector(".ticket-list")?.contains(field)).toBe(true);

  act(() => {
    paneWidth = 700;
    resize(700);
  });
  await waitFor(() =>
    expect(
      document.querySelector(".ticket-workspace")?.hasAttribute("data-narrow"),
    ).toBe(true),
  );
  const kept = screen.getByRole("textbox", {
    name: "Plan name",
  }) as HTMLInputElement;
  expect(document.querySelector(".ticket-list")?.contains(kept)).toBe(false);
  expect(kept.value).toBe("Launch, half typed");
});
