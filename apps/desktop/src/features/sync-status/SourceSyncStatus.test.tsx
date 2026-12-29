// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { useSourceConnectionRefresh } from "@/features/tickets/useSourceConnectionRefresh";
import { SourceActivityContext } from "@/features/tickets/source-activity";
import type { SourceEntry, SourceStatus } from "@/lib/api/sources";
import { formatTime } from "@/lib/format";
import { githubIntegration, githubSource } from "@/test/source-fixtures";
import { openUrl } from "@tauri-apps/plugin-opener";
import { SidebarSyncStatus } from "./SidebarSyncStatus";

const native = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: native.invoke,
  Channel: class {
    onmessage: (payload: unknown) => void = () => {};
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));
vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(async () => {}),
  revealItemInDir: vi.fn(),
}));

const restorePoints = { points: [], total_bytes: 0 };

beforeAll(async () => {
  await preloadAllLazyViews();
});

beforeEach(() => {
  native.invoke.mockResolvedValue(restorePoints);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.mocked(openUrl).mockClear();
  native.invoke.mockReset();
  native.listen.mockReset();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
});

function github(id: string, name: string, account: string): SourceEntry {
  return {
    ...githubSource,
    saved: {
      id,
      provider: "github",
      name,
      config: { repositories: ["acme/ticketd", "acme/website"] },
      account,
      saved_at: "2026-11-28T08:00:00Z",
    },
  };
}

function health(id: string, error: SourceStatus["error"]): SourceStatus {
  return {
    provider: "github",
    connection_id: id,
    health: error ? "unavailable" : "synced",
    last_attempt_at: new Date().toISOString(),
    last_refreshed_at: "2026-11-28T10:42:00Z",
    error,
    failing_since: null,
    retry_after: null,
    tracked_tickets: 42,
    unavailable_tickets: error ? 42 : 0,
    partial_message: null,
  };
}

test("opens the exact signed-out GitHub account while its other account stays synced", async () => {
  const openSettings = vi.fn();
  function Shell() {
    const connectionRefreshes = useSourceConnectionRefresh([], () => {}, false);
    return (
      <SourceActivityContext.Provider
        value={{
          refreshing: false,
          connectionRefreshes,
          sources: [
            health("github", null),
            health("github-2", { code: "not_signed_in", message: "Sign in." }),
          ],
          entries: [
            github("github", "GitHub", "personal"),
            github("github-2", "GitHub at work", "work"),
          ],
          intervalSecs: 300,
          openSettings,
          refreshAll: async () => {},
        }}
      >
        <SidebarSyncStatus />
      </SourceActivityContext.Provider>
    );
  }
  render(<Shell />, { wrapper: RestorePointsProvider });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  });
  const workspace = screen.getByRole("region", { name: "Workspace" });
  const sources = screen.getByRole("region", { name: "Ticket sources" });
  const storage = within(workspace).getByRole("button", {
    name: "Google Drive",
  });
  const backups = within(workspace).getByRole("button", { name: "Backups" });
  expect(storage.compareDocumentPosition(backups)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  expect(workspace.compareDocumentPosition(sources)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  const group = within(sources);
  fireEvent.click(group.getByRole("button", { name: "GitHub at work" }), {
    detail: 1,
  });
  const card = within(
    screen.getByRole("region", { name: "GitHub at work details" }),
  );
  expect(card.getByText(/Signed out · showing the copy from/)).toBeTruthy();
  expect(card.getByText("Paused until you sign in")).toBeTruthy();
  expect(card.getByText("work")).toBeTruthy();
  expect(
    group.getByRole<HTMLButtonElement>("button", {
      name: "Refresh GitHub at work",
    }).disabled,
  ).toBe(true);
  expect(
    group.getByRole<HTMLButtonElement>("button", { name: "Refresh GitHub" })
      .disabled,
  ).toBe(false);
  fireEvent.click(card.getByRole("button", { name: "Sign in" }));
  expect(openSettings).toHaveBeenCalledWith("github-2");
});

test("shows one GitHub integration and routes expired sign-in to GitHub Settings", async () => {
  const openSettings = vi.fn();
  const start = vi.fn();
  const activity = {
    refreshing: false,
    sources: [{ ...health("github", null), connection_id: undefined }],
    entries: [githubSource],
    intervalSecs: 300,
    openSettings,
    refreshAll: async () => {},
    connectionRefreshes: {
      active: new Map(),
      running: {},
      outcomes: new Map(),
      start,
      cancel: vi.fn(),
    },
  };
  const shell = (state: "connected" | "not_signed_in") => (
    <SourceActivityContext.Provider
      value={{ ...activity, github: githubIntegration(state) }}
    >
      <SidebarSyncStatus />
    </SourceActivityContext.Provider>
  );
  const { rerender } = render(shell("connected"), {
    wrapper: RestorePointsProvider,
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  });
  const sources = within(
    screen.getByRole("region", { name: "Ticket sources" }),
  );
  fireEvent.click(sources.getByRole("button", { name: "GitHub" }), {
    detail: 1,
  });
  const card = within(screen.getByRole("region", { name: "GitHub details" }));
  expect(card.getByText("acme/web")).toBeTruthy();
  expect(card.getByText("octo")).toBeTruthy();
  fireEvent.click(sources.getByRole("button", { name: "Refresh GitHub" }));
  expect(start).toHaveBeenCalledWith("github", false);

  rerender(shell("not_signed_in"));
  expect(card.getByText(/Signed out · showing the copy from/)).toBeTruthy();
  expect(
    sources.getByRole<HTMLButtonElement>("button", { name: "Refresh GitHub" })
      .disabled,
  ).toBe(true);
  fireEvent.click(card.getByRole("button", { name: "Sign in" }));
  expect(openSettings).toHaveBeenCalledWith("github");
});

test("keeps a queued manual refresh separate from background progress and retries its failure", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", {
    configurable: true,
    value: {},
  });
  let onActivity: (event: { payload: unknown }) => void = () => {};
  native.listen.mockImplementation(async (event, handler) => {
    if (event === "source-refresh-activity") onActivity = handler;
    return () => {};
  });

  type Pending = {
    args: {
      connection: string;
      refreshId: string;
      updates: { onmessage: (payload: unknown) => void };
    };
    reject: (reason: { code: string; message: string }) => void;
    resolve: (report: unknown) => void;
  };
  const pending: Pending[] = [];
  const empty = { generation: 0, finished: 0, connections: {} };
  native.invoke.mockImplementation(async (command, args) => {
    if (command === "source_refresh_activity") return empty;
    if (command === "restore_points") return restorePoints;
    if (command === "daily_restore_point_status")
      return { revision: 0, running: false, failure: null };
    if (command === "refresh_sources") {
      return new Promise((resolve, reject) => {
        pending.push({ args, resolve, reject });
        args.updates.onmessage({ kind: "started" });
      });
    }
    return command === "cancel_source_refresh";
  });

  const statuses = [health("github", null), health("github-2", null)];
  const readHealth = vi.fn();
  function Shell() {
    const connectionRefreshes = useSourceConnectionRefresh(
      statuses,
      readHealth,
    );
    return (
      <SourceActivityContext.Provider
        value={{
          refreshing: false,
          connectionRefreshes,
          sources: statuses,
          entries: [
            github("github", "GitHub", "personal"),
            github("github-2", "GitHub at work", "work"),
          ],
          intervalSecs: 300,
          openSettings: () => {},
          refreshAll: async () => {},
        }}
      >
        <SidebarSyncStatus />
      </SourceActivityContext.Provider>
    );
  }
  render(<Shell />, { wrapper: RestorePointsProvider });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  });
  const group = within(screen.getByRole("region", { name: "Ticket sources" }));
  act(() =>
    onActivity({
      payload: {
        generation: 1,
        finished: 0,
        connections: { github: { completed: 3, total: 8 } },
      },
    }),
  );
  expect(screen.getByRole("heading", { name: "Syncing…" })).toBeTruthy();
  expect(
    group.getByRole("button", {
      name: "GitHub",
      description: "Refreshing 3 of 8",
    }),
  ).toBeTruthy();
  fireEvent.click(
    group.getByRole("button", { name: "Refresh GitHub at work" }),
  );
  expect(pending[0]?.args.connection).toBe("github-2");
  expect(
    group.getByRole("button", {
      name: "GitHub at work",
      description: "Waiting to refresh",
    }),
  ).toBeTruthy();
  fireEvent.click(group.getByRole("button", { name: "GitHub at work" }), {
    detail: 1,
  });
  const card = within(
    screen.getByRole("region", { name: "GitHub at work details" }),
  );
  fireEvent.click(card.getByRole("button", { name: "Cancel refresh" }));
  expect(native.invoke).toHaveBeenCalledWith("cancel_source_refresh", {
    refreshId: pending[0]?.args.refreshId,
  });
  await act(async () =>
    pending[0]?.reject({ code: "refresh_canceled", message: "Canceled" }),
  );
  expect(card.getByText("Refresh canceled")).toBeTruthy();
  expect(
    group.getByRole("button", {
      name: "GitHub",
      description: "Refreshing 3 of 8",
    }),
  ).toBeTruthy();

  fireEvent.click(
    group.getByRole("button", { name: "Refresh GitHub at work" }),
  );
  await act(async () =>
    pending[1]?.resolve({
      imported: [],
      updated: [],
      unchanged: 0,
      refreshed_at: new Date().toISOString(),
      failures: [
        {
          provider: "github",
          reference: null,
          code: "extension_crash_limit",
          message: "Extension stopped at /tmp/provider.log",
        },
      ],
    }),
  );
  expect(card.getByRole("alert").textContent).toContain(
    "The source extension stopped after repeated crashes.",
  );
  expect(card.queryByText(/provider.log/)).toBeNull();
  fireEvent.click(card.getByRole("button", { name: "Details" }));
  expect(card.getByText(/provider.log/)).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: "Retry" }));
  expect(native.invoke).toHaveBeenLastCalledWith(
    "refresh_sources",
    expect.objectContaining({
      connection: "github-2",
      retry: true,
    }),
  );
});

test("reports repeated extension timeouts and unlatches when Retry is clicked", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", {
    configurable: true,
    value: {},
  });
  native.listen.mockResolvedValue(() => {});
  const empty = { generation: 0, finished: 0, connections: {} };
  native.invoke.mockImplementation(async (command) => {
    if (command === "source_refresh_activity") return empty;
    if (command === "restore_points") return restorePoints;
    if (command === "daily_restore_point_status")
      return { revision: 0, running: false, failure: null };
    if (command === "refresh_sources")
      return {
        imported: [],
        updated: [],
        unchanged: 0,
        refreshed_at: new Date().toISOString(),
        failures: [],
      };
    return false;
  });

  const statuses = [
    health("github-2", {
      code: "extension_timeout_limit",
      message: "Timed out at /tmp/provider.log",
    }),
  ];
  const readHealth = vi.fn();
  function Shell() {
    const connectionRefreshes = useSourceConnectionRefresh(
      statuses,
      readHealth,
    );
    return (
      <SourceActivityContext.Provider
        value={{
          refreshing: false,
          connectionRefreshes,
          sources: statuses,
          entries: [github("github-2", "GitHub at work", "work")],
          intervalSecs: 300,
          openSettings: () => {},
          refreshAll: async () => {},
        }}
      >
        <SidebarSyncStatus />
      </SourceActivityContext.Provider>
    );
  }
  render(<Shell />, { wrapper: RestorePointsProvider });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  });
  const group = within(screen.getByRole("region", { name: "Ticket sources" }));
  fireEvent.click(group.getByRole("button", { name: "GitHub at work" }), {
    detail: 1,
  });
  const card = within(
    screen.getByRole("region", { name: "GitHub at work details" }),
  );
  expect(card.getByRole("alert").textContent).toContain(
    "The source extension stopped after repeated timeouts.",
  );
  expect(card.queryByText(/provider.log/)).toBeNull();
  fireEvent.click(card.getByRole("button", { name: "Details" }));
  expect(card.getByText(/provider.log/)).toBeTruthy();
  await act(async () => {
    fireEvent.click(card.getByRole("button", { name: "Retry" }));
  });
  expect(native.invoke).toHaveBeenLastCalledWith(
    "refresh_sources",
    expect.objectContaining({
      connection: "github-2",
      retry: true,
    }),
  );
});

test("offers Add when there are no saved ticket sources", async () => {
  const openSettings = vi.fn();
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        entries: [githubSource],
        sources: [health("unassigned", null)],
        intervalSecs: null,
        openSettings,
        refreshAll: async () => {},
      }}
    >
      <SidebarSyncStatus />
    </SourceActivityContext.Provider>,
    { wrapper: RestorePointsProvider },
  );
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  });
  const group = within(screen.getByRole("region", { name: "Ticket sources" }));
  expect(group.getByText("No ticket sources")).toBeTruthy();
  fireEvent.click(group.getByRole("button", { name: "Add" }));
  expect(openSettings).toHaveBeenCalledWith();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("shows the saved Linear team label and opens Linear and the exact Settings page", async () => {
  const openSettings = vi.fn();
  const entry: SourceEntry = {
    connector: {
      ...githubSource.connector,
      provider: "linear",
      name: "Linear",
      presentation: {
        ...githubSource.connector.presentation!,
        target: {
          field: "team",
          label: "Team",
          example: "Product",
          choose: "Choose a team",
          add: "Add a team",
        },
      },
    },
    saved: {
      id: "linear-2",
      name: "Linear",
      provider: "linear",
      config: { team: ["238c120e-5e6d-4d8f-8f47-c82aca540424"] },
      account: "Product engineering",
      saved_at: "2026-11-28T08:00:00Z",
    },
    connection_presentation: {
      target_labels: { "238c120e-5e6d-4d8f-8f47-c82aca540424": "Product" },
      open_url: "https://linear.app/",
      open_label: "Open Linear workspace",
    },
  };
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        entries: [entry],
        sources: [
          {
            ...health("linear-2", null),
            provider: "linear",
            tracked_tickets: 18,
          },
        ],
        intervalSecs: 300,
        openSettings,
        refreshAll: async () => {},
      }}
    >
      <SidebarSyncStatus />
    </SourceActivityContext.Provider>,
    { wrapper: RestorePointsProvider },
  );
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  });
  fireEvent.click(screen.getByRole("button", { name: "Linear" }), {
    detail: 1,
  });
  const card = within(screen.getByRole("region", { name: "Linear details" }));
  expect(card.getByText("Product")).toBeTruthy();
  expect(card.getByText("18")).toBeTruthy();
  expect(card.getByText("Every 5 min")).toBeTruthy();
  vi.mocked(openUrl).mockRejectedValueOnce(
    new Error("system handler /tmp/no-browser"),
  );
  fireEvent.click(card.getByRole("button", { name: "Open Linear workspace" }));
  expect(openUrl).toHaveBeenCalledWith("https://linear.app/");
  expect((await card.findByRole("alert")).textContent).toContain(
    "Couldn't open Linear",
  );
  expect(card.queryByText(/no-browser/)).toBeNull();
  fireEvent.click(card.getByRole("button", { name: "Details" }));
  expect(card.getByText(/no-browser/)).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: "Open Linear workspace" }));
  expect(card.queryByRole("alert")).toBeNull();
  fireEvent.click(card.getByRole("button", { name: "Settings" }));
  expect(openSettings).toHaveBeenCalledWith("linear-2");
});

test("shows Paused until for a future rate-limit hold and clears it once past or synced", async () => {
  const future = new Date(Date.now() + 25 * 60_000).toISOString();
  const past = new Date(Date.now() - 60_000).toISOString();
  const expectedTime = formatTime(new Date(future));
  const start = vi.fn();
  const shell = (status: SourceStatus) => (
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [status],
        entries: [github("github", "GitHub", "personal")],
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
        connectionRefreshes: {
          active: new Map(),
          running: {},
          outcomes: new Map(),
          start,
          cancel: vi.fn(),
        },
      }}
    >
      <SidebarSyncStatus />
    </SourceActivityContext.Provider>
  );

  const delayed: SourceStatus = {
    ...health("github", {
      code: "rate_limited",
      message: "the source is rate limiting requests; retry in 1500 seconds",
    }),
    health: "delayed",
    retry_after: future,
    unavailable_tickets: 0,
  };
  const view = render(shell(delayed), { wrapper: RestorePointsProvider });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  });
  fireEvent.click(screen.getByRole("button", { name: "GitHub" }), {
    detail: 1,
  });
  const card = within(screen.getByRole("region", { name: "GitHub details" }));
  expect(card.getByText(`Paused until ${expectedTime}`)).toBeTruthy();
  expect(card.queryByText("Every 5 min")).toBeNull();
  fireEvent.click(card.getByRole("button", { name: "Retry" }));
  expect(start).toHaveBeenCalledWith("github", false);

  // A later auth or outage error hides Paused until <time> even if retry_after is future.
  view.rerender(
    shell({
      ...delayed,
      health: "unavailable",
      error: { code: "unauthenticated", message: "Bad token" },
    }),
  );
  expect(card.queryByText(`Paused until ${expectedTime}`)).toBeNull();
  expect(card.getByText("Paused until you sign in")).toBeTruthy();

  view.rerender(
    shell({
      ...delayed,
      health: "unavailable",
      error: { code: "unavailable", message: "Gateway timeout" },
    }),
  );
  expect(card.queryByText(/Paused until/)).toBeNull();
  expect(card.getByText("Every 5 min")).toBeTruthy();

  view.rerender(shell({ ...delayed, retry_after: past }));
  expect(card.queryByText(/Paused until/)).toBeNull();
  expect(card.getByText("Every 5 min")).toBeTruthy();

  view.rerender(shell(health("github", null)));
  expect(card.queryByText(/Paused until/)).toBeNull();
  expect(card.getByText("Every 5 min")).toBeTruthy();
});
