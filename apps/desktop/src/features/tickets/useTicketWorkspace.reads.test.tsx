// @vitest-environment jsdom
import { useRef, useState } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { FindFilter, Ticket } from "@/lib/api/client";
import type { PlaceStore } from "@/app/navigation";
import { setPreference } from "@/lib/preferences";
import { Visibility } from "@/lib/workspace-reads";
import { MotionProvider } from "@/components/ui/motion";
import { Projects } from "@/features/projects/Projects";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { compactFixture } from "@/test/ticket-row-fixtures";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketListPane } from "./TicketListPane";
import { useBulkEdit } from "./useBulkEdit";
import { progressSummary, readiness, readinessLabel } from "./ticket-row";
import { useTicketWorkspace } from "./useTicketWorkspace";

const bridge = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  directRows: false,
}));
vi.mock("@tauri-apps/api/core", async () => ({
  invoke: (await import("@/test/ticket-row-fixtures")).withTicketRowFixtures(
    bridge.invoke,
    () => bridge.directRows,
  ),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: bridge.listen }));

beforeEach(() => {
  bridge.listen.mockResolvedValue(() => {});
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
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
  Element.prototype.scrollIntoView = () => {};
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  bridge.invoke.mockReset();
  bridge.directRows = false;
  bridge.listen.mockReset();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  expect(unknownCommands.splice(0)).toEqual([]);
});

test("Projects and Plans stay unknown on initial failure, never show No projects yet, keep values on refresh failure, and retry cleanly", async () => {
  const signal = fakeChangeSignal();
  const initialProjects = deferred<unknown[]>();
  const initialPlans = deferred<unknown[]>();
  const project = {
    id: "p1",
    name: "Alpha",
    path: "/work/alpha",
    paths: ["/work/alpha"],
  };
  const plan = { id: "plan-1", name: "Launch", archived: false, purpose: "" };
  let projectMode: "pending" | "fail" | "ok" = "pending";
  let planMode: "pending" | "fail" | "ok" = "pending";

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "list_projects") {
      if (projectMode === "pending") return initialProjects.promise;
      if (projectMode === "fail") throw new Error("database is busy");
      return [project];
    }
    if (command === "list_plans") {
      if (planMode === "pending") return initialPlans.promise;
      if (planMode === "fail") throw new Error("plans locked");
      return [plan];
    }
    if (command === "find_tickets_with_updates") return [];
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  function View() {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn());
    return (
      <>
        <output aria-label="projects-known">
          {String(workspace.projectsKnown)}
        </output>
        <output aria-label="plans-known">{String(workspace.plansKnown)}</output>
        <output aria-label="plans-names">
          {workspace.plans.map((item) => item.name).join(",")}
        </output>
        <output aria-label="plans-failure">
          {workspace.plansFailure?.title ?? "none"}
        </output>
        <button type="button" onClick={() => void workspace.refreshPlans()}>
          Retry plans
        </button>
        <Projects
          projects={workspace.projects}
          loading={workspace.projectsWaiting}
          known={workspace.projectsKnown}
          failure={workspace.projectsFailure}
          retry={workspace.retryProjects}
          onChange={workspace.refreshCurrentScope}
          onProjectCommitted={workspace.patchProject}
        />
      </>
    );
  }

  render(
    <TestReads signal={signal}>
      <View />
    </TestReads>,
  );

  expect(screen.getByLabelText("projects-known").textContent).toBe("false");
  expect(screen.getByLabelText("plans-known").textContent).toBe("false");
  expect(screen.queryByText("No projects yet")).toBeNull();

  projectMode = "fail";
  planMode = "fail";
  await act(async () => {
    initialProjects.reject(new Error("database is busy"));
    initialPlans.reject(new Error("plans locked"));
  });

  expect(screen.getByLabelText("projects-known").textContent).toBe("false");
  expect(screen.getByLabelText("plans-known").textContent).toBe("false");
  expect(screen.queryByText("No projects yet")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't load Projects",
  );
  expect(screen.getByLabelText("plans-failure").textContent).toBe(
    "Couldn't load Plans",
  );

  projectMode = "ok";
  planMode = "ok";
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  fireEvent.click(screen.getByRole("button", { name: "Retry plans" }));

  await screen.findByText("Alpha");
  await waitFor(() => {
    expect(screen.getByLabelText("projects-known").textContent).toBe("true");
    expect(screen.getByLabelText("plans-known").textContent).toBe("true");
    expect(screen.getByLabelText("plans-names").textContent).toBe("Launch");
    expect(screen.getByLabelText("plans-failure").textContent).toBe("none");
  });

  // Subsequent failed refresh keeps loaded Projects and Plans.
  projectMode = "fail";
  planMode = "fail";
  await act(async () => signal.change());
  await waitFor(() => {
    expect(screen.getByLabelText("plans-failure").textContent).toBe(
      "Couldn't load Plans",
    );
  });
  expect(screen.getByText("Alpha")).toBeTruthy();
  expect(screen.getByLabelText("plans-names").textContent).toBe("Launch");
  expect(screen.queryByText("No projects yet")).toBeNull();
});

test("a ticket list read slower than 5 seconds completes and displays its tickets instead of timing out", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  bridge.directRows = true;
  const slowList = deferred<unknown[]>();
  const ticket = {
    id: "t-1",
    reference: "T-KQ1",
    title: "Slow ticket",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    parent: null,
    latest_update: null,
    local_number: 1,
    source: null,
    duplicate_of: null,
    prerequisites: { total: 0, unresolved: 0 },
    publication_pending: false,
    first_unresolved: null,
  };
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_ticket_rows") return slowList.promise;
    if (command === "count_tickets")
      return {
        total: 1,
        todo: 1,
        in_progress: 0,
        in_review: 0,
        done: 0,
        canceled: 0,
        duplicate: 0,
      };
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  function View() {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn());
    return (
      <>
        <output aria-label="loading">{String(workspace.loading)}</output>
        <output aria-label="query-error">{String(workspace.queryError)}</output>
        <output aria-label="failure">
          {workspace.listFailure?.title ?? "none"}
        </output>
        <ul>
          {workspace.tickets.map((item) => (
            <li key={item.id}>{item.title}</li>
          ))}
        </ul>
      </>
    );
  }

  render(
    <TestReads>
      <View />
    </TestReads>,
  );

  await act(async () => {
    vi.advanceTimersByTime(6000);
  });
  expect(screen.getByLabelText("query-error").textContent).toBe("false");
  expect(screen.getByLabelText("failure").textContent).toBe("none");

  await act(async () => {
    slowList.resolve([ticket]);
  });
  expect(screen.getByText("Slow ticket")).toBeTruthy();
  expect(screen.getByLabelText("loading").textContent).toBe("false");
  expect(screen.getByLabelText("query-error").textContent).toBe("false");
});

const listTicket = (
  id: string,
  reference: string,
  title: string,
  projectId: string | null,
) => ({
  id,
  reference,
  title,
  body: "",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: projectId,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  duplicate_of: null,
  duplicates: [],
  prerequisites: [],
});

const countTotals = (total: number) => ({
  total,
  todo: total,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
});

test("switching Projects moves selection immediately, keeps old rows until 300ms without No tickets, clears sticky rows once answered, and reports failures without No tickets", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const signal = fakeChangeSignal();
  const alphaProject = {
    id: "p1",
    name: "Alpha",
    path: "/work/alpha",
    paths: ["/work/alpha"],
  };
  const betaProject = {
    id: "p2",
    name: "Beta",
    path: "/work/beta",
    paths: ["/work/beta"],
  };
  const gammaProject = {
    id: "p3",
    name: "Gamma",
    path: "/work/gamma",
    paths: ["/work/gamma"],
  };
  const deltaProject = {
    id: "p4",
    name: "Delta",
    path: "/work/delta",
    paths: ["/work/delta"],
  };
  const alphaTicket = listTicket("t-a", "T-KQ1", "Alpha ticket", "p1");
  const gammaTicket = listTicket("t-g", "T-KQ2", "Gamma ticket", "p3");

  let betaMode: "deferred" | "fail" = "deferred";
  const betaList = deferred<{ ticket: unknown; latest_update: null }[]>();
  const betaCounts = deferred<ReturnType<typeof countTotals>>();
  const gammaList = deferred<{ ticket: unknown; latest_update: null }[]>();
  const gammaCounts = deferred<ReturnType<typeof countTotals>>();
  let alphaMode: "ready" | "deferred" = "ready";
  let alphaList = deferred<{ ticket: unknown; latest_update: null }[]>();
  let alphaCounts = deferred<ReturnType<typeof countTotals>>();
  const deltaList = deferred<{ ticket: unknown; latest_update: null }[]>();
  const deltaCounts = deferred<ReturnType<typeof countTotals>>();

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    const typed = args as { filter?: { project?: string | null } } | undefined;
    const project = typed?.filter?.project ?? null;
    if (command === "list_projects")
      return [alphaProject, betaProject, gammaProject, deltaProject];
    if (command === "find_tickets_with_updates") {
      if (project === "p1") {
        if (alphaMode === "deferred") return alphaList.promise;
        return [{ ticket: alphaTicket, latest_update: null }];
      }
      if (project === "p2") {
        if (betaMode === "fail") throw new Error("beta failed");
        return betaList.promise;
      }
      if (project === "p3") return gammaList.promise;
      if (project === "p4") return deltaList.promise;
      return [{ ticket: alphaTicket, latest_update: null }];
    }
    if (command === "count_tickets") {
      if (project === "p1") {
        if (alphaMode === "deferred") return alphaCounts.promise;
        return countTotals(1);
      }
      if (project === "p2") {
        if (betaMode === "fail") throw new Error("beta failed");
        return betaCounts.promise;
      }
      if (project === "p3") return gammaCounts.promise;
      if (project === "p4") return deltaCounts.promise;
      return countTotals(1);
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  function PaneHost() {
    const listRef = useRef<HTMLElement>(null);
    const workspace = useTicketWorkspace(vi.fn(), vi.fn());
    const bulk = useBulkEdit(vi.fn());
    return (
      <>
        <output aria-label="nav-project">{workspace.navigation.project}</output>
        <button type="button" onClick={() => workspace.scope("all", "p1")}>
          Switch to Alpha
        </button>
        <button type="button" onClick={() => workspace.scope("all", "p2")}>
          Switch to Beta
        </button>
        <button type="button" onClick={() => workspace.scope("all", "p3")}>
          Switch to Gamma
        </button>
        <button type="button" onClick={() => workspace.scope("all", "p4")}>
          Switch to Delta
        </button>
        <TicketListPane
          workspace={workspace}
          bulk={bulk}
          listRef={listRef}
          planState={{ pending: false, apply: vi.fn() } as never}
          onOpen={vi.fn()}
          onCreate={vi.fn()}
        />
      </>
    );
  }

  render(
    <MotionProvider>
      <TestReads signal={signal}>
        <PaneHost />
      </TestReads>
    </MotionProvider>,
  );

  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Switch to Alpha" }));
  await act(async () => {});
  expect(screen.getByText("Alpha ticket")).toBeTruthy();

  // 1. Switch non-empty Alpha -> slow empty Beta.
  fireEvent.click(screen.getByRole("button", { name: "Switch to Beta" }));
  expect(screen.getByLabelText("nav-project").textContent).toBe("p2");
  expect(screen.getByRole("heading", { name: "Beta" })).toBeTruthy();
  expect(screen.getByText("Alpha ticket")).toBeTruthy();
  expect(screen.queryByText(/No tickets/)).toBeNull();
  expect(document.querySelector('[aria-label="Loading tickets"]')).toBeNull();

  // Before 300ms: kept rows remain, still no placeholders and no empty state.
  act(() => vi.advanceTimersByTime(299));
  expect(screen.getByText("Alpha ticket")).toBeTruthy();
  expect(document.querySelector('[aria-label="Loading tickets"]')).toBeNull();
  expect(screen.queryByText(/No tickets/)).toBeNull();

  // At 300ms: placeholders replace kept rows; still no empty state.
  act(() => vi.advanceTimersByTime(1));
  expect(
    document.querySelectorAll('[aria-label="Loading tickets"] li').length,
  ).toBeGreaterThan(0);
  expect(screen.queryByText("Alpha ticket")).toBeNull();
  expect(screen.queryByText(/No tickets/)).toBeNull();

  // Beta answers empty: empty state renders only after the empty answer.
  await act(async () => {
    betaList.resolve([]);
    betaCounts.resolve(countTotals(0));
  });
  expect(document.querySelector('[aria-label="Loading tickets"]')).toBeNull();
  expect(screen.getByText("No tickets in Beta")).toBeTruthy();

  // 2. Switch empty Beta -> slow Gamma.
  fireEvent.click(screen.getByRole("button", { name: "Switch to Gamma" }));
  expect(screen.queryByText(/No tickets/)).toBeNull();
  act(() => vi.advanceTimersByTime(299));
  expect(document.querySelector('[aria-label="Loading tickets"]')).toBeNull();
  expect(screen.queryByText(/No tickets/)).toBeNull();
  act(() => vi.advanceTimersByTime(1));
  expect(
    document.querySelectorAll('[aria-label="Loading tickets"] li').length,
  ).toBeGreaterThan(0);

  await act(async () => {
    gammaList.resolve([{ ticket: gammaTicket, latest_update: null }]);
    gammaCounts.resolve(countTotals(1));
  });
  expect(screen.getByText("Gamma ticket")).toBeTruthy();

  // 3. Fast (<300ms) switch Gamma -> Alpha while Gamma row holds focus: sticky row does NOT stay under Alpha.
  const gammaRow = screen.getByRole("button", { name: /Gamma ticket/ });
  gammaRow.focus();
  expect(document.activeElement).toBe(gammaRow);
  alphaMode = "deferred";
  alphaList = deferred();
  alphaCounts = deferred();
  fireEvent.click(screen.getByRole("button", { name: "Switch to Alpha" }));
  act(() => vi.advanceTimersByTime(100));
  expect(screen.getByText("Gamma ticket")).toBeTruthy();
  await act(async () => {
    alphaList.resolve([{ ticket: alphaTicket, latest_update: null }]);
    alphaCounts.resolve(countTotals(1));
  });
  expect(screen.getByText("Alpha ticket")).toBeTruthy();
  expect(screen.queryByText("Gamma ticket")).toBeNull();

  // 4. Switching to a failing unvisited scope (Delta) shows FailureState, never No tickets or kept rows.
  fireEvent.click(screen.getByRole("button", { name: "Switch to Delta" }));
  await act(async () => {
    deltaList.reject(new Error("delta failed"));
    deltaCounts.resolve(countTotals(0));
  });
  expect(screen.getByText("Couldn't load tickets")).toBeTruthy();
  expect(screen.queryByText("Alpha ticket")).toBeNull();
  expect(screen.queryByText(/No tickets/)).toBeNull();

  // 5. Failed refresh on cached empty scope (Beta) never falls back to No tickets.
  fireEvent.click(screen.getByRole("button", { name: "Switch to Beta" }));
  betaMode = "fail";
  await act(async () => signal.change());
  expect(screen.getByText("Couldn't load tickets")).toBeTruthy();
  expect(screen.queryByText(/No tickets/)).toBeNull();
});

test("waiting delay remains 300ms when reduced motion is enabled", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  vi.stubGlobal(
    "matchMedia",
    (query: string) =>
      ({
        matches: query.includes("prefers-reduced-motion"),
        media: query,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }) as unknown as MediaQueryList,
  );
  const alphaProject = {
    id: "p1",
    name: "Alpha",
    path: "/work/alpha",
    paths: ["/work/alpha"],
  };
  const betaProject = {
    id: "p2",
    name: "Beta",
    path: "/work/beta",
    paths: ["/work/beta"],
  };
  const alphaTicket = listTicket("t-a", "T-KQ1", "Alpha ticket", "p1");
  const betaList = deferred<{ ticket: unknown; latest_update: null }[]>();
  const betaCounts = deferred<ReturnType<typeof countTotals>>();

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    const typed = args as { filter?: { project?: string | null } } | undefined;
    const project = typed?.filter?.project ?? null;
    if (command === "list_projects") return [alphaProject, betaProject];
    if (command === "find_tickets_with_updates") {
      if (project === "p2") return betaList.promise;
      return [{ ticket: alphaTicket, latest_update: null }];
    }
    if (command === "count_tickets") {
      if (project === "p2") return betaCounts.promise;
      return countTotals(1);
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  function Host() {
    const listRef = useRef<HTMLElement>(null);
    const workspace = useTicketWorkspace(vi.fn(), vi.fn());
    const bulk = useBulkEdit(vi.fn());
    return (
      <>
        <button type="button" onClick={() => workspace.scope("all", "p2")}>
          Switch to Beta
        </button>
        <TicketListPane
          workspace={workspace}
          bulk={bulk}
          listRef={listRef}
          planState={{ pending: false, apply: vi.fn() } as never}
          onOpen={vi.fn()}
          onCreate={vi.fn()}
        />
      </>
    );
  }

  render(
    <MotionProvider>
      <TestReads>
        <Host />
      </TestReads>
    </MotionProvider>,
  );

  await act(async () => {});
  expect(screen.getByText("Alpha ticket")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Switch to Beta" }));
  act(() => vi.advanceTimersByTime(299));
  expect(screen.getByText("Alpha ticket")).toBeTruthy();
  expect(document.querySelector('[aria-label="Loading tickets"]')).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  expect(
    document.querySelectorAll('[aria-label="Loading tickets"] li').length,
  ).toBeGreaterThan(0);
  expect(screen.queryByText("Alpha ticket")).toBeNull();
});

test("source health uses a declared read driven by source-refresh-activity instead of ticket-list or scope reads", async () => {
  (window as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__ = {};
  const signal = fakeChangeSignal();
  let emitActivity: ((event: { payload: unknown }) => void) | undefined;
  bridge.listen.mockImplementation(
    async (event: string, cb: (event: { payload: unknown }) => void) => {
      if (event === "source-refresh-activity") emitActivity = cb;
      return () => {};
    },
  );

  const initialHealth = {
    refreshing: false,
    sources: [
      {
        provider: "github",
        connection_id: "gh-1",
        last_attempt_at: "2026-02-01T00:00:00Z",
        last_refreshed_at: "2026-02-01T00:00:00Z",
        error: null,
        failing_since: null,
        retry_after: null,
        unavailable_tickets: 0,
        health: "synced" as const,
        partial_message: null,
      },
    ],
  };
  const updatedHealth = {
    refreshing: false,
    sources: [
      {
        ...initialHealth.sources[0]!,
        last_refreshed_at: "2026-02-01T01:00:00Z",
      },
    ],
  };
  let nextHealth: typeof initialHealth | "fail" = initialHealth;
  let healthCalls = 0;

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "source_health") {
      healthCalls += 1;
      if (nextHealth === "fail") throw new Error("health unavailable");
      return nextHealth;
    }
    if (command === "source_refresh_activity") {
      return { generation: 0, finished: 0, connections: {} };
    }
    if (command === "list_projects") {
      return [
        {
          id: "p1",
          name: "Alpha",
          path: "/work/alpha",
          paths: ["/work/alpha"],
        },
        { id: "p2", name: "Beta", path: "/work/beta", paths: ["/work/beta"] },
      ];
    }
    if (command === "find_tickets_with_updates") return [];
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  function Host() {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn());
    return (
      <>
        <output aria-label="source-refreshed">
          {workspace.sourceHealth.sources[0]?.last_refreshed_at ?? "none"}
        </output>
        <output aria-label="health-failure">
          {String(workspace.sourceHealthReadFailure)}
        </output>
        <button type="button" onClick={() => workspace.scope("all", "p1")}>
          Alpha
        </button>
        <button type="button" onClick={() => workspace.scope("all", "p2")}>
          Beta
        </button>
        <button type="button" onClick={() => workspace.setStatus("Todo")}>
          Todo filter
        </button>
        <button
          type="button"
          onClick={() =>
            workspace.readSourceHealth({
              connection: "gh-1",
              account: "octo",
            })
          }
        >
          Verify
        </button>
      </>
    );
  }

  render(
    <TestReads signal={signal}>
      <Host />
    </TestReads>,
  );

  await waitFor(() => expect(healthCalls).toBe(1));
  await waitFor(() => expect(emitActivity).toBeDefined());
  expect(screen.getByLabelText("source-refreshed").textContent).toBe(
    "2026-02-01T00:00:00Z",
  );

  // Switching scopes and filters reloads the ticket list without reading source_health.
  fireEvent.click(screen.getByRole("button", { name: "Alpha" }));
  fireEvent.click(screen.getByRole("button", { name: "Beta" }));
  fireEvent.click(screen.getByRole("button", { name: "Todo filter" }));
  await act(async () => {});
  expect(healthCalls).toBe(1);

  // source-refresh-activity triggers a fresh source_health read when a refresh finishes.
  nextHealth = updatedHealth;
  await act(async () => {
    emitActivity?.({
      payload: { generation: 1, finished: 1, connections: {} },
    });
  });
  await waitFor(() => expect(healthCalls).toBe(2));
  await waitFor(() =>
    expect(screen.getByLabelText("source-refreshed").textContent).toBe(
      "2026-02-01T01:00:00Z",
    ),
  );

  // Workspace change signal also refreshes it as a declared read, and failures keep prior health.
  nextHealth = "fail";
  await act(async () => {
    await signal.change();
  });
  expect(healthCalls).toBe(3);
  expect(screen.getByLabelText("source-refreshed").textContent).toBe(
    "2026-02-01T01:00:00Z",
  );

  // Re-verifying credentials surfaces healthReadFailure on failure, then clears on success.
  fireEvent.click(screen.getByRole("button", { name: "Verify" }));
  await waitFor(() =>
    expect(
      Number(screen.getByLabelText("health-failure").textContent),
    ).toBeGreaterThan(0),
  );

  nextHealth = updatedHealth;
  fireEvent.click(screen.getByRole("button", { name: "Verify" }));
  await waitFor(() =>
    expect(screen.getByLabelText("health-failure").textContent).toBe("0"),
  );
});

const memoryPlaces = (): PlaceStore => {
  const saved = new Map<string, unknown>();
  return {
    recall: (kind, key) => saved.get(`${kind}:${key}`) as never,
    remember: (kind, key, place) => void saved.set(`${kind}:${key}`, place),
    forget: (kind, key) => void saved.delete(`${kind}:${key}`),
  };
};

test("List jump to row 1,000 of 2,000 reads each page once, continues from loaded pages, and preserves authored progress", async () => {
  const signal = fakeChangeSignal();
  const totalRows = 2000;
  const rows = Array.from({ length: totalRows }, (_, index) =>
    listTicket(
      `t-${index + 1}`,
      `T-KQ${index + 1}`,
      `Ticket ${index + 1}`,
      null,
    ),
  );
  const progressUpdate = {
    activity_id: "u-1000",
    brief: { text: "Authored progress update", truncated: false },
    reported_at: "2026-02-01T12:00:00Z",
    updated_at: "2026-02-01T12:00:00Z",
    editing_agent: null,
    supporting_document_id: null,
  };
  const pageCalls: { offset: number; limit: number; bytes: number }[] = [];

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      const { filter } = args as { filter: { offset: number; limit: number } };
      const slice = rows
        .slice(filter.offset, filter.offset + filter.limit)
        .map((ticket) => ({
          ticket,
          latest_update:
            ticket.reference === "T-KQ1000" ? progressUpdate : null,
        }));
      const bytes = JSON.stringify(slice).length;
      pageCalls.push({ offset: filter.offset, limit: filter.limit, bytes });
      return slice;
    }
    if (command === "count_tickets") return countTotals(totalRows);
    if (command === "show_ticket") {
      const { reference } = args as { reference: string };
      return rows.find((item) => item.reference === reference) ?? rows[0];
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  const places = memoryPlaces();
  let workspaceRef: ReturnType<typeof useTicketWorkspace> | null = null;
  function Host() {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
      places,
      active: true,
    });
    workspaceRef = workspace;
    const row = workspace.tickets.find((item) => item.reference === "T-KQ1000");
    return (
      <>
        <output aria-label="loaded-count">{workspace.tickets.length}</output>
        <output aria-label="reveal-ref">{workspace.reveal ?? "none"}</output>
        <output aria-label="progress-brief">
          {(row && progressSummary(row)?.brief.text) ?? "missing"}
        </output>
      </>
    );
  }

  const first = render(
    <TestReads signal={signal}>
      <Host />
    </TestReads>,
  );

  await waitFor(() =>
    expect(screen.getByLabelText("loaded-count").textContent).toBe("50"),
  );
  expect(pageCalls.map((entry) => entry.offset)).toEqual([0]);

  const jumpStarted = performance.now();
  await act(async () => {
    workspaceRef!.jump("T-KQ1000", false);
  });
  await waitFor(() =>
    expect(screen.getByLabelText("loaded-count").textContent).toBe("1000"),
  );
  const jumpMs = performance.now() - jumpStarted;

  const expectedOffsets = Array.from({ length: 20 }, (_, page) => page * 50);
  expect(pageCalls.map((entry) => entry.offset)).toEqual(expectedOffsets);
  expect(new Set(pageCalls.map((entry) => entry.offset)).size).toBe(20);
  expect(screen.getByLabelText("progress-brief").textContent).toBe(
    "Authored progress update",
  );
  const totalBytes = pageCalls.reduce((sum, entry) => sum + entry.bytes, 0);
  expect(totalBytes).toBeGreaterThan(0);
  expect(jumpMs).toBeGreaterThanOrEqual(0);
  first.unmount();

  // Resuming from already-loaded pages 0..2 reads only pages 3..19 (17 calls) to reach row 1,000.
  pageCalls.length = 0;
  const freshPlaces = memoryPlaces();
  render(
    <TestReads signal={fakeChangeSignal()}>
      <HostFresh places={freshPlaces} />
    </TestReads>,
  );
  function HostFresh({ places: fresh }: { places: PlaceStore }) {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
      places: fresh,
      active: true,
    });
    workspaceRef = workspace;
    return (
      <output aria-label="loaded-count">{workspace.tickets.length}</output>
    );
  }
  await waitFor(() =>
    expect(screen.getByLabelText("loaded-count").textContent).toBe("50"),
  );
  await act(async () => {
    workspaceRef!.showMore();
  });
  await waitFor(() =>
    expect(screen.getByLabelText("loaded-count").textContent).toBe("100"),
  );
  await act(async () => {
    workspaceRef!.showMore();
  });
  await waitFor(() =>
    expect(screen.getByLabelText("loaded-count").textContent).toBe("150"),
  );
  expect(pageCalls.map((entry) => entry.offset)).toEqual([0, 50, 100]);

  pageCalls.length = 0;
  await act(async () => {
    workspaceRef!.jump("T-KQ1000", false);
  });
  await waitFor(() =>
    expect(screen.getByLabelText("loaded-count").textContent).toBe("1000"),
  );
  expect(pageCalls.map((entry) => entry.offset)).toEqual(
    Array.from({ length: 17 }, (_, page) => (page + 3) * 50),
  );
});

test("switching scopes with keepPreviousData or stale cached pages during a jump does not prematurely satisfy reveal", async () => {
  const signal = fakeChangeSignal();
  const readyTicket = {
    ...listTicket("t-5", "T-KQ5", "Target on page 3", null),
    availability: "Ready",
  };
  const allRows = Array.from({ length: 120 }, (_, index) =>
    listTicket(
      index === 115 ? "t-5" : `t-other-${index}`,
      index === 115 ? "T-KQ5" : `T-KQ${index + 1000}`,
      index === 115 ? "Target on page 3" : `Other ${index}`,
      null,
    ),
  );
  const pendingAllPage0 =
    deferred<{ ticket: unknown; latest_update: null }[]>();
  const requestedOffsets: number[] = [];

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      const { filter } = args as {
        filter: { availability: string | null; offset: number; limit: number };
      };
      if (filter.availability === "Ready") {
        return [{ ticket: readyTicket, latest_update: null }];
      }
      requestedOffsets.push(filter.offset);
      if (filter.offset === 0) return pendingAllPage0.promise;
      return allRows
        .slice(filter.offset, filter.offset + filter.limit)
        .map((ticket) => ({ ticket, latest_update: null }));
    }
    if (command === "count_tickets") {
      const { filter } = args as { filter: { availability: string | null } };
      return countTotals(filter.availability === "Ready" ? 1 : allRows.length);
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  let workspaceRef: ReturnType<typeof useTicketWorkspace> | null = null;
  function Host() {
    const listRef = useRef<HTMLElement>(null);
    const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
      places: memoryPlaces(),
      active: true,
    });
    const bulk = useBulkEdit(vi.fn());
    workspaceRef = workspace;
    return (
      <>
        <output aria-label="reveal-ref">{workspace.reveal ?? "none"}</output>
        <output aria-label="loaded-count">{workspace.tickets.length}</output>
        <TicketListPane
          workspace={workspace}
          bulk={bulk}
          listRef={listRef}
          planState={{ pending: false, apply: vi.fn() } as never}
          onOpen={vi.fn()}
          onCreate={vi.fn()}
        />
      </>
    );
  }

  render(
    <MotionProvider>
      <TestReads signal={signal}>
        <Host />
      </TestReads>
    </MotionProvider>,
  );

  // Visit Ready first so T-KQ5 is in keepPreviousData when switching to All tickets.
  await act(async () => {
    workspaceRef!.scope("ready");
  });
  await waitFor(() =>
    expect(screen.getByText("Target on page 3")).toBeTruthy(),
  );

  await act(async () => {
    workspaceRef!.jump("T-KQ5", false);
  });

  // While All tickets page 0 is pending and Ready's T-KQ5 stays on screen via keepPreviousData,
  // reveal MUST NOT be cleared prematurely!
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("T-KQ5");

  await act(async () => {
    pendingAllPage0.resolve(
      allRows.slice(0, 50).map((ticket) => ({ ticket, latest_update: null })),
    );
  });

  await waitFor(() =>
    expect(screen.getByLabelText("reveal-ref").textContent).toBe("none"),
  );
  expect(requestedOffsets).toEqual([0, 50, 100]);
  expect(screen.getByLabelText("loaded-count").textContent).toBe("120");
});

test("user filter changes, same-scope reset, or concurrent revision moves cancel stale jump work cleanly", async () => {
  const signal = fakeChangeSignal();
  const target = {
    ...listTicket("t-500", "T-KQ500", "Deep target", null),
    status: "Todo",
  };
  const page1Pending = deferred<{ ticket: unknown; latest_update: null }[]>();
  const showPending = deferred<typeof target>();
  const metaPending = deferred<{
    items: (typeof target)[];
    omitted: boolean;
  }>();
  let allTickets = Array.from({ length: 600 }, (_, index) =>
    index === 499
      ? target
      : listTicket(
          `t-${index + 1}`,
          `T-KQ${index + 1}`,
          `Row ${index + 1}`,
          null,
        ),
  );
  const places = memoryPlaces();
  const requestedOffsets: number[] = [];

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      const { filter } = args as { filter: { offset: number; limit: number } };
      requestedOffsets.push(filter.offset);
      if (filter.offset === 50) return page1Pending.promise;
      return allTickets
        .slice(filter.offset, filter.offset + filter.limit)
        .map((ticket) => ({ ticket, latest_update: null }));
    }
    if (command === "count_tickets") return countTotals(allTickets.length);
    if (command === "show_ticket") return showPending.promise;
    if (command === "find_ticket_metadata") return metaPending.promise;
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  let workspaceRef: ReturnType<typeof useTicketWorkspace> | null = null;
  function Host() {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
      places,
      active: true,
    });
    workspaceRef = workspace;
    return (
      <>
        <output aria-label="reveal-ref">{workspace.reveal ?? "none"}</output>
        <output aria-label="status-filter">{workspace.status || "all"}</output>
      </>
    );
  }

  render(
    <TestReads signal={signal}>
      <Host />
    </TestReads>,
  );
  await waitFor(() => expect(requestedOffsets).toEqual([0]));

  // Start jump to T-KQ500 while page 1 is pending, then change status filter mid-jump.
  await act(async () => {
    workspaceRef!.jump("T-KQ500", false);
  });
  await waitFor(() => expect(requestedOffsets).toEqual([0, 50]));
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("T-KQ500");

  await act(async () => {
    workspaceRef!.setStatus("Done");
  });
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("none");

  await act(async () => {
    page1Pending.resolve(
      allTickets
        .slice(50, 100)
        .map((ticket) => ({ ticket, latest_update: null })),
    );
  });
  expect(requestedOffsets.filter((offset) => offset === 100)).toHaveLength(0);

  // Remember Status = Done on All tickets, jump to T-KQ500, and cancel via user filter before show_ticket returns.
  places.remember("tickets", "all", {
    filters: {
      query: "",
      plan: "",
      status: "Done",
      availability: "",
      tags: "",
      tagGroups: [],
      family: "",
      source: "all",
    },
    selected: null,
    expanded: false,
    scroll: 0,
    planView: "overview",
  });
  await act(async () => {
    workspaceRef!.jump("T-KQ500", false);
  });
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("T-KQ500");
  await act(async () => {
    workspaceRef!.setQuery("manual");
  });
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("none");

  await act(async () => {
    showPending.resolve(target);
    metaPending.resolve({ items: [], omitted: false });
  });
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("none");
  expect(screen.getByLabelText("status-filter").textContent).toBe("Done");

  // Switching same scope afresh also cancels reveal; revision change moves target onto page 0 cleanly.
  allTickets = [target, ...allTickets.slice(0, 499), ...allTickets.slice(500)];
  await act(async () => {
    workspaceRef!.setQuery("");
    workspaceRef!.setStatus("");
    await signal.change();
  });
  requestedOffsets.length = 0;
  await act(async () => {
    workspaceRef!.jump("T-KQ500", false);
    workspaceRef!.scope("all");
  });
  expect(screen.getByLabelText("reveal-ref").textContent).toBe("none");
});

test("Board refreshes visible card pages and grouped totals once, defers while hidden, and catches up when shown", async () => {
  setPreference("ticketLayout", "board");
  try {
    const signal = fakeChangeSignal();
    const listCalls: { status: string | null; offset: number }[] = [];
    const countCalls: FindFilter[] = [];
    let sourceCountCalls = 0;

    const boardCountFilter: FindFilter = {
      query: "",
      project: null,
      unlinked: false,
      plan: null,
      status: null,
      tags: [],
      availability: null,
      family: null,
      source: null,
      order: "Workflow",
      limit: 50,
      offset: 0,
    };
    const expectCountFilters = () => {
      expect(
        [...countCalls].sort((a, b) =>
          (a.availability ?? "").localeCompare(b.availability ?? ""),
        ),
      ).toStrictEqual([
        boardCountFilter,
        { ...boardCountFilter, availability: "Blocked" },
        { ...boardCountFilter, availability: "Ready" },
      ]);
    };

    const resetCounters = () => {
      listCalls.length = 0;
      countCalls.length = 0;
      sourceCountCalls = 0;
    };

    const boardRows = [
      listTicket("b-1", "T-KQ1", "Todo card", null),
      { ...listTicket("b-2", "T-KQ2", "Done card", null), status: "Done" },
    ];
    const plan = { id: "plan-1", name: "Launch", archived: false, purpose: "" };

    bridge.invoke.mockImplementation(
      async (command: string, args?: unknown) => {
        if (command === "list_plans") return [plan];
        if (command === "find_tickets_with_updates") {
          const { filter } = args as {
            filter: { status: string | null; offset: number; limit: number };
          };
          listCalls.push({ status: filter.status, offset: filter.offset });
          const matches = filter.status
            ? boardRows.filter((item) => item.status === filter.status)
            : boardRows;
          return matches
            .slice(filter.offset, filter.offset + filter.limit)
            .map((ticket) => ({ ticket, latest_update: null }));
        }
        if (command === "count_tickets") {
          const { filter } = args as { filter: FindFilter };
          countCalls.push(filter);
          const matches = filter.status
            ? boardRows.filter((item) => item.status === filter.status)
            : boardRows;
          return {
            total: matches.length,
            todo: matches.filter((item) => item.status === "Todo").length,
            in_progress: 0,
            in_review: 0,
            done: matches.filter((item) => item.status === "Done").length,
            canceled: 0,
            duplicate: 0,
          };
        }
        if (command === "count_by_source") {
          sourceCountCalls += 1;
          return {
            total: boardRows.length,
            local: boardRows.length,
            github: 0,
          };
        }
        return bridgeDefault(
          command,
          args as Parameters<typeof bridgeDefault>[1],
        );
      },
    );

    let workspaceRef: ReturnType<typeof useTicketWorkspace> | null = null;
    function BoardHost({ active }: { active: boolean }) {
      const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
        places: memoryPlaces(),
        active,
      });
      workspaceRef = workspace;
      return (
        <output aria-label="board-loading">
          {String(workspace.board.columns.some((column) => column.loading))}
        </output>
      );
    }

    const view = render(
      <TestReads signal={signal}>
        <Visibility hidden={false}>
          <BoardHost active />
        </Visibility>
      </TestReads>,
    );

    await waitFor(() =>
      expect(screen.getByLabelText("board-loading").textContent).toBe("false"),
    );
    expect(listCalls).toHaveLength(6);
    expect(listCalls.every((entry) => entry.status !== null)).toBe(true);
    expectCountFilters();
    expect(sourceCountCalls).toBe(0);

    // Workspace change refreshes each visible Board column once (never twice, never List).
    resetCounters();
    await act(async () => {
      await signal.change();
    });
    expect(listCalls).toHaveLength(6);
    expect(listCalls.every((entry) => entry.status !== null)).toBe(true);
    expectCountFilters();

    // Explicit refresh / write report also refreshes each column once (no duplicate Board refresh).
    resetCounters();
    await act(async () => {
      await workspaceRef!.refresh();
    });
    expect(listCalls).toHaveLength(6);
    expectCountFilters();

    // When hidden behind Visibility or inactive, workspace changes defer Board reads.
    resetCounters();
    view.rerender(
      <TestReads signal={signal}>
        <Visibility hidden>
          <BoardHost active />
        </Visibility>
      </TestReads>,
    );
    await act(async () => {
      await signal.change();
    });
    expect(listCalls).toHaveLength(0);
    expect(countCalls).toHaveLength(0);

    // Also deferred when workspace active = false (e.g. Inbox / Chats / Plan Overview).
    view.rerender(
      <TestReads signal={signal}>
        <Visibility hidden={false}>
          <BoardHost active={false} />
        </Visibility>
      </TestReads>,
    );
    await act(async () => {
      await signal.change();
    });
    expect(listCalls).toHaveLength(0);
    expect(countCalls).toHaveLength(0);

    // Returning visible catches up stale Board columns once.
    view.rerender(
      <TestReads signal={signal}>
        <Visibility hidden={false}>
          <BoardHost active />
        </Visibility>
      </TestReads>,
    );
    await waitFor(() => expect(listCalls).toHaveLength(6));
    expectCountFilters();
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("Board jump pages each column page once without prefix re-reads, preserves progress, retries only failed column, and survives >5s reads", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  setPreference("ticketLayout", "board");
  try {
    const signal = fakeChangeSignal();
    const todoRows = Array.from({ length: 200 }, (_, index) =>
      listTicket(
        `t-${index + 1}`,
        `T-KQ${index + 1}`,
        `Card ${index + 1}`,
        null,
      ),
    );
    const progressUpdate = {
      activity_id: "u-200",
      brief: { text: "Board card latest update", truncated: false },
      reported_at: "2026-02-01T12:00:00Z",
      updated_at: "2026-02-01T12:00:00Z",
      editing_agent: null,
      supporting_document_id: null,
    };
    const todoOffsets: number[] = [];
    let countCalls = 0;
    let slowTodo = true;
    const pendingSlowTodo =
      deferred<{ ticket: unknown; latest_update: null }[]>();
    let failTodoRefresh = false;

    bridge.invoke.mockImplementation(
      async (command: string, args?: unknown) => {
        if (command === "show_ticket") {
          const { reference } = args as { reference: string };
          return (
            todoRows.find((item) => item.reference === reference) ?? todoRows[0]
          );
        }
        if (command === "find_tickets_with_updates") {
          const { filter } = args as {
            filter: { status: string | null; offset: number; limit: number };
          };
          if (filter.status === "Todo") {
            todoOffsets.push(filter.offset);
            if (slowTodo && filter.offset === 0) return pendingSlowTodo.promise;
            if (failTodoRefresh) throw new Error("Todo column busy");
            return todoRows
              .slice(filter.offset, filter.offset + filter.limit)
              .map((ticket) => ({
                ticket,
                latest_update:
                  ticket.reference === "T-KQ200" ? progressUpdate : null,
              }));
          }
          return [];
        }
        if (command === "count_tickets") {
          countCalls += 1;
          return {
            total: todoRows.length,
            todo: todoRows.length,
            in_progress: 0,
            in_review: 0,
            done: 0,
            canceled: 0,
            duplicate: 0,
          };
        }
        return bridgeDefault(
          command,
          args as Parameters<typeof bridgeDefault>[1],
        );
      },
    );

    let workspaceRef: ReturnType<typeof useTicketWorkspace> | null = null;
    function Host() {
      const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
        places: memoryPlaces(),
        active: true,
      });
      workspaceRef = workspace;
      const todo = workspace.board.columns.find((c) => c.status === "Todo");
      const card = todo?.tickets.find((item) => item.reference === "T-KQ200");
      return (
        <>
          <output aria-label="todo-error">{todo?.error || "none"}</output>
          <output aria-label="todo-count">{todo?.tickets.length ?? 0}</output>
          <output aria-label="card-progress">
            {(card && progressSummary(card)?.brief.text) ?? "missing"}
          </output>
        </>
      );
    }

    render(
      <TestReads signal={signal}>
        <Host />
      </TestReads>,
    );

    // Wait >5 seconds while Todo page 0 is pending: must NOT fail with Read timed out.
    await act(async () => {
      vi.advanceTimersByTime(6000);
    });
    expect(screen.getByLabelText("todo-error").textContent).toBe("none");

    slowTodo = false;
    await act(async () => {
      pendingSlowTodo.resolve(
        todoRows
          .slice(0, 51)
          .map((ticket) => ({ ticket, latest_update: null })),
      );
    });
    expect(screen.getByLabelText("todo-count").textContent).toBe("50");

    // Jump to T-KQ200 (row 200 in Todo): must read offsets [0, 50, 100, 150] once each!
    await act(async () => {
      workspaceRef!.jump("T-KQ200", false);
    });
    await act(async () => {
      for (let i = 0; i < 6; i++) await Promise.resolve();
    });
    expect(screen.getByLabelText("todo-count").textContent).toBe("200");
    expect(todoOffsets).toEqual([0, 50, 100, 150]);
    expect(screen.getByLabelText("card-progress").textContent).toBe(
      "Board card latest update",
    );

    // Single-column failure keeps saved cards and Retry only retries failed column.
    failTodoRefresh = true;
    await act(async () => {
      await signal.change();
    });
    expect(screen.getByLabelText("todo-error").textContent).not.toBe("none");
    expect(screen.getByLabelText("todo-count").textContent).toBe("200");

    const countBeforeRetry = countCalls;
    failTodoRefresh = false;
    await act(async () => {
      await workspaceRef!.board.retryFailed();
    });
    expect(screen.getByLabelText("todo-error").textContent).toBe("none");
    expect(countCalls).toBe(countBeforeRetry);
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("a move from the second Board page keeps the confirmed order after another move fails", async () => {
  const signal = fakeChangeSignal();
  const sortedTicket = (
    number: number,
    reference: string,
    status = "Todo",
  ): Ticket => ({
    ...listTicket(String(number), reference, `Ticket ${number}`, null),
    local_number: number,
    status,
    availability: status === "Todo" ? "Ready" : null,
  });
  const moving = {
    ...sortedTicket(2, "T-ZZ900"),
    body: "Full description from the saved Ticket.",
  };
  const blocker = sortedTicket(54, "T-KQ54", "In review");
  const blocked = {
    ...sortedTicket(3, "T-KQ3"),
    availability: "Blocked",
    prerequisites: [
      {
        reference: blocker.reference,
        title: blocker.title,
        status: blocker.status,
        trashed: false,
        unresolved: true,
      },
    ],
  };
  let saved = [
    blocker,
    ...Array.from({ length: 49 }, (_, index) =>
      sortedTicket(53 - index, `T-KQ${53 - index}`),
    ),
    sortedTicket(4, "T-KQ4", "Done"),
    blocked,
    moving,
    sortedTicket(1, "T-KQ1", "Done"),
  ];
  let refuseMove = false;
  bridge.directRows = true;
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        filter?: FindFilter;
        withContinuation?: boolean;
        reference?: string;
        patch?: { status: string; expected_status: string };
      },
    ) => {
      const filter = args?.filter;
      const matches = saved.filter(
        (item) => !filter?.status || item.status === filter.status,
      );
      if (command === "find_ticket_rows" && filter) {
        const end = filter.offset + filter.limit;
        const rows = matches
          .slice(filter.offset, end)
          .map((item) => compactFixture(item));
        return args?.withContinuation
          ? { rows, next_offset: matches.length > end ? end : null }
          : rows;
      }
      if (command === "count_tickets") {
        return {
          ...countTotals(matches.length),
          todo: matches.filter((item) => item.status === "Todo").length,
          in_review: matches.filter((item) => item.status === "In review")
            .length,
          done: matches.filter((item) => item.status === "Done").length,
        };
      }
      if (command === "show_ticket") {
        return saved.find((item) => item.reference === args?.reference);
      }
      if (command === "change_ticket" && args?.patch) {
        if (refuseMove) throw new Error("Database busy");
        const { status, expected_status } = args.patch;
        const current = saved.find((item) => item.reference === args.reference);
        if (!current || current.status !== expected_status)
          throw new Error("Ticket changed");
        const updated = { ...current, status, availability: null };
        saved = saved.map((item) => (item.id === updated.id ? updated : item));
        return updated;
      }
      return bridgeDefault(
        command,
        args as Parameters<typeof bridgeDefault>[1],
      );
    },
  );

  setPreference("ticketLayout", "board");
  try {
    const { result } = renderHook(() => useTicketWorkspace(vi.fn(), vi.fn()), {
      wrapper: ({ children }) => (
        <TestReads signal={signal}>{children}</TestReads>
      ),
    });
    const cards = (status: string) =>
      result.current.board.columns.find((item) => item.status === status)!
        .tickets;
    const order = (status: string) =>
      cards(status).map((item) => item.reference);
    await waitFor(() => expect(cards("Todo")).toHaveLength(50));
    await act(async () => {
      void result.current.board.loadMore("Todo");
    });
    await waitFor(() => expect(cards("Todo")).toHaveLength(51));
    expect(order("Todo").slice(-2)).toEqual(["T-KQ3", "T-ZZ900"]);
    expect(readinessLabel(readiness(cards("Todo").at(-2)!))).toBe(
      "Blocked by T-KQ54",
    );

    await act(async () => {
      await result.current.statusAction.choose(cards("Todo").at(-1)!, "Done");
    });
    const confirmed = ["T-KQ4", "T-ZZ900", "T-KQ1"];
    expect(result.current.statusAction.notice).toBe("Moved T-ZZ900 to Done");
    expect(order("Done")).toEqual(confirmed);

    refuseMove = true;
    await act(async () => {
      await result.current.statusAction.choose(
        cards("Done")[1]!,
        "In progress",
      );
    });
    expect(result.current.statusAction.failures["T-ZZ900"]?.sentence).toContain(
      "It is still Done.",
    );
    expect(order("Done")).toEqual(confirmed);

    await act(async () => signal.change());
    expect(order("Done")).toEqual(confirmed);
    expect(readinessLabel(readiness(cards("Todo").at(-1)!))).toBe(
      "Blocked by T-KQ54",
    );

    bridge.invoke.mockClear();
    await act(async () => result.current.setStatus("Done"));
    expect(order("Todo")).toEqual([]);
    expect(order("Done")).toEqual(confirmed);
    expect(
      bridge.invoke.mock.calls.filter(
        ([command]) =>
          command === "find_ticket_rows" ||
          command === "find_tickets_with_updates" ||
          command === "show_ticket",
      ),
    ).toEqual([
      [
        "find_ticket_rows",
        {
          filter: expect.objectContaining({ status: "Done", offset: 0 }),
          withContinuation: true,
        },
      ],
    ]);
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("patchTicket updates ticketListRead cache directly and survives a failed refresh until a succeeding read replaces it", async () => {
  const signal = fakeChangeSignal();
  let mode: "initial" | "fail" | "serverUpdated" = "initial";
  const initialRow = {
    id: "t-1",
    local_number: 1,
    trashed: false,
    reference: "T-KQ1",
    title: "Initial title",
    status: "Todo",
    body: "",
    tags: [],
    project_id: null,
    plan_id: null,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
  };

  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      if (mode === "fail") throw new Error("read locked");
      const title =
        mode === "serverUpdated"
          ? "Authoritative server title"
          : "Initial title";
      return [
        {
          ticket: { ...initialRow, title },
          latest_update: null,
        },
      ];
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  let workspaceRef!: ReturnType<typeof useTicketWorkspace>;
  function Host() {
    const workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
      places: memoryPlaces(),
      active: true,
    });
    workspaceRef = workspace;
    return (
      <output aria-label="row-title">
        {workspace.tickets[0]?.title ?? "none"}
      </output>
    );
  }

  render(
    <TestReads signal={signal}>
      <Host />
    </TestReads>,
  );

  await waitFor(() =>
    expect(screen.getByLabelText("row-title").textContent).toBe(
      "Initial title",
    ),
  );

  // patchTicket updates ticketListRead directly in cache.
  await act(async () => {
    workspaceRef.patchTicket({ ...initialRow, title: "Patched title" });
  });
  expect(screen.getByLabelText("row-title").textContent).toBe("Patched title");

  // A failed refresh keeps the filled value in the declared read cache.
  mode = "fail";
  await act(async () => {
    await workspaceRef.refresh();
  });
  expect(screen.getByLabelText("row-title").textContent).toBe("Patched title");

  // The next successful read replaces it cleanly.
  mode = "serverUpdated";
  await act(async () => {
    await workspaceRef.refresh();
  });
  await waitFor(() =>
    expect(screen.getByLabelText("row-title").textContent).toBe(
      "Authoritative server title",
    ),
  );
});

test("occluded cold start keeps continuous skeleton instead of flashing No tickets yet while document is hidden", async () => {
  const signal = fakeChangeSignal();
  const ticket = listTicket("t-vis-1", "T-KQ1", "Visible ticket", null);
  let visibility: DocumentVisibilityState = "hidden";
  const visibilityDescriptor = Object.getOwnPropertyDescriptor(
    Document.prototype,
    "visibilityState",
  );
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    get: () => visibility,
  });
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      return [{ ticket, latest_update: null }];
    }
    if (command === "count_tickets") {
      return {
        total: 1,
        todo: 1,
        in_progress: 0,
        in_review: 0,
        done: 0,
        canceled: 0,
        duplicate: 0,
      };
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });

  try {
    function OccludedHost() {
      const listRef = useRef<HTMLElement>(null);
      const [coldStartSkeleton, setColdStartSkeleton] = useState(true);
      const workspace = useTicketWorkspace(vi.fn(), vi.fn());
      const bulk = useBulkEdit(vi.fn());
      return (
        <TicketListPane
          workspace={workspace}
          bulk={bulk}
          listRef={listRef}
          planState={{ pending: false, apply: vi.fn() } as never}
          coldStartSkeleton={coldStartSkeleton}
          onColdStartSkeletonDone={() => setColdStartSkeleton(false)}
          onOpen={vi.fn()}
          onCreate={vi.fn()}
        />
      );
    }

    render(
      <MotionProvider>
        <TestReads signal={signal}>
          <OccludedHost />
        </TestReads>
      </MotionProvider>,
    );

    await act(async () => {});
    expect(
      document.querySelector('[aria-label="Loading tickets"]'),
    ).toBeTruthy();
    expect(screen.queryByText("No tickets yet")).toBeNull();

    // Once the window becomes visible, declared reads run and replace the skeleton.
    visibility = "visible";
    await act(async () => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(await screen.findByText("Visible ticket")).toBeTruthy();
    expect(screen.queryByText("No tickets yet")).toBeNull();
    expect(document.querySelector('[aria-label="Loading tickets"]')).toBeNull();
  } finally {
    if (visibilityDescriptor) {
      Object.defineProperty(
        Document.prototype,
        "visibilityState",
        visibilityDescriptor,
      );
    } else {
      Reflect.deleteProperty(document, "visibilityState");
    }
  }
});

test("ordinary List browsing leaves ticket type setup unread until a view control needs it", async () => {
  bridge.invoke.mockImplementation(async (command, args) =>
    command === "find_tickets_with_updates" ? [] : bridgeDefault(command, args),
  );
  setPreference("ticketLayout", "list");
  setPreference("ticketGrouping", "status");
  const { result } = renderHook(() => useTicketWorkspace(vi.fn(), vi.fn()), {
    wrapper: TestReads,
  });
  await waitFor(() => expect(result.current.listKnown).toBe(true));
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "workflow_setup"),
  ).toBe(false);
  act(() => result.current.setTypeControlsOpen(true));
  await waitFor(() => expect(result.current.types).toEqual([]));
});
