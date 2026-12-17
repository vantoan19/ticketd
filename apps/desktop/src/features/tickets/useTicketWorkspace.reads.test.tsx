// @vitest-environment jsdom
import { useRef } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import { Projects } from "@/features/projects/Projects";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketListPane } from "./TicketListPane";
import { useBulkEdit } from "./useBulkEdit";
import { useTicketWorkspace } from "./useTicketWorkspace";

const bridge = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: bridge.invoke }));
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
  const slowList = deferred<{ ticket: unknown; latest_update: null }[]>();
  const ticket = {
    id: "t-1",
    reference: "T-KQ1",
    title: "Slow ticket",
    body: "",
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
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") return slowList.promise;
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
    slowList.resolve([{ ticket, latest_update: null }]);
  });
  expect(screen.getByText("Slow ticket")).toBeTruthy();
  expect(screen.getByLabelText("loading").textContent).toBe("false");
  expect(screen.getByLabelText("query-error").textContent).toBe("false");
});

const listTicket = (id: string, reference: string, title: string, projectId: string | null) => ({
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
  const alphaProject = { id: "p1", name: "Alpha", path: "/work/alpha", paths: ["/work/alpha"] };
  const betaProject = { id: "p2", name: "Beta", path: "/work/beta", paths: ["/work/beta"] };
  const gammaProject = { id: "p3", name: "Gamma", path: "/work/gamma", paths: ["/work/gamma"] };
  const deltaProject = { id: "p4", name: "Delta", path: "/work/delta", paths: ["/work/delta"] };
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
    if (command === "list_projects") return [alphaProject, betaProject, gammaProject, deltaProject];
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
  expect(document.querySelectorAll('[aria-label="Loading tickets"] li').length).toBeGreaterThan(0);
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
  expect(document.querySelectorAll('[aria-label="Loading tickets"] li').length).toBeGreaterThan(0);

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
  const alphaProject = { id: "p1", name: "Alpha", path: "/work/alpha", paths: ["/work/alpha"] };
  const betaProject = { id: "p2", name: "Beta", path: "/work/beta", paths: ["/work/beta"] };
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
  expect(document.querySelectorAll('[aria-label="Loading tickets"] li').length).toBeGreaterThan(0);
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
        { id: "p1", name: "Alpha", path: "/work/alpha", paths: ["/work/alpha"] },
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
    emitActivity?.({ payload: { generation: 1, finished: 1, connections: {} } });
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
    expect(Number(screen.getByLabelText("health-failure").textContent)).toBeGreaterThan(0),
  );

  nextHealth = updatedHealth;
  fireEvent.click(screen.getByRole("button", { name: "Verify" }));
  await waitFor(() =>
    expect(screen.getByLabelText("health-failure").textContent).toBe("0"),
  );
});
