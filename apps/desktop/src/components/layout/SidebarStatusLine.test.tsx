// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { SourceStatusFooter } from "@/components/layout/SourceStatusFooter";
import {
  SourceActivityContext,
  type SourceActivity,
} from "@/features/tickets/source-activity";
import type { SourceEntry, SourceStatus } from "@/lib/api/sources";
import { githubSource } from "@/test/source-fixtures";

// The line reads what the app already holds; nothing here reaches a real bridge.
const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

beforeEach(() => {
  vi.clearAllMocks();
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "diagnostics_log_level"
      ? {
          level: "info",
          debug: false,
          env_override: null,
          report_started_at: null,
        }
      : [],
  );
});
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

const openSourceSettings = vi.fn();
const refreshAll = vi.fn(async () => {});

const connection: SourceEntry = {
  ...githubSource,
  saved: {
    id: "work-github",
    name: "Work GitHub",
    provider: "github",
    config: { repositories: ["acme/api"] },
    account: "sam",
    saved_at: "2026-01-01T00:00:00Z",
  },
};

const health = (overrides: Partial<SourceStatus> = {}): SourceStatus => ({
  provider: "github",
  connection_id: "work-github",
  health: "synced",
  last_attempt_at: null,
  last_refreshed_at: new Date(Date.now() - 120_000).toISOString(),
  error: null,
  failing_since: null,
  retry_after: null,
  unavailable_tickets: 0,
  partial_message: null,
  ...overrides,
});

function line({
  sources = [],
  entries = [],
}: {
  sources?: SourceStatus[];
  entries?: SourceEntry[];
} = {}) {
  const activity: SourceActivity = {
    refreshing: false,
    sources,
    entries,
    intervalSecs: 300,
    openSettings: openSourceSettings,
    refreshAll,
  };
  return render(
    <SourceActivityContext.Provider value={activity}>
      <SourceStatusFooter />
    </SourceActivityContext.Provider>,
  );
}

test("with nothing to fix and nothing connected, the status line says nothing", () => {
  const { container } = line();
  expect(container.textContent).toBe("");
});

test("a source whose sign-in ended says so, and Sign in opens its page instead of retrying", () => {
  line({
    entries: [connection],
    sources: [
      health({
        health: "unavailable",
        error: { code: "unauthenticated", message: "Bad credentials" },
      }),
    ],
  });
  expect(screen.getByText("Work GitHub needs sign-in")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
  expect(openSourceSettings).toHaveBeenLastCalledWith("work-github");
  expect(refreshAll).not.toHaveBeenCalled();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
});

test("a source that is only unreachable still offers Retry", () => {
  line({
    entries: [connection],
    sources: [
      health({
        health: "unavailable",
        error: { code: "network", message: "Offline" },
      }),
    ],
  });
  expect(screen.getByText("Work GitHub unavailable")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(refreshAll).toHaveBeenCalledTimes(1);
});

test("the folded rail drops the Retry word, as it drops Sign in", () => {
  line({
    entries: [connection],
    sources: [
      health({
        health: "unavailable",
        error: { code: "network", message: "Offline" },
      }),
    ],
  });
  expect(
    screen
      .getByRole("button", { name: "Retry" })
      .hasAttribute("data-rail-hidden"),
  ).toBe(true);
});

test("a connection whose extension is missing gets a line of its own, once", () => {
  line({ entries: [{ ...connection, unavailable: true }] });
  expect(screen.getAllByText("Work GitHub unavailable")).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Open Work GitHub" }));
  expect(openSourceSettings).toHaveBeenLastCalledWith("work-github");
});
