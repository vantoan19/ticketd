// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { SidebarSettingsButton } from "@/components/layout/SidebarSettingsButton";
import { SettingsStateContext } from "@/features/settings/use-settings-state";
import { setDetailedLogging } from "@/features/settings/detailed-logging";
import {
  initialUpdateState,
  UpdatesContext,
} from "@/features/updates/update-state";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

/** The level the app answers with: a report left open, or none. */
function appLevel(startedAt: string | null) {
  bridge.invoke.mockResolvedValue({
    level: startedAt ? "debug" : "info",
    debug: startedAt !== null,
    env_override: null,
    report_started_at: startedAt,
  });
}

beforeEach(() => setDetailedLogging(null));
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

test("the Settings control describes an open report and still opens Settings", async () => {
  appLevel(new Date().toISOString());
  const open = vi.fn();
  render(<SidebarSettingsButton current={false} onClick={open} />);
  const settings = screen.getByRole("button", { name: "Settings" });
  await waitFor(() =>
    expect(settings.getAttribute("aria-description")).toBe(
      "Detailed logging is on",
    ),
  );
  fireEvent.click(settings);
  expect(open).toHaveBeenCalledTimes(1);
  setDetailedLogging(null);
  await waitFor(() =>
    expect(settings.getAttribute("aria-description")).toBeNull(),
  );
});

test("new Settings notices are announced without taking focus or repeating an update", () => {
  appLevel(null);
  const controls = (dismissed: boolean) => (
    <UpdatesContext
      value={{
        snapshot: {
          ...initialUpdateState,
          dismissed,
          status: "ready",
          update: {
            version: "0.3.0",
            release_url: "https://example.com/releases/0.3.0",
            upgrades_workspace: false,
          },
        },
        setAutomatic: async () => {},
        openRestart: () => {},
        dismiss: async () => {},
      }}
    >
      <SidebarSettingsButton current={false} onClick={() => {}} />
      <button type="button">Keep working</button>
    </UpdatesContext>
  );
  const { rerender } = render(controls(false));
  const working = screen.getByRole("button", { name: "Keep working" });
  working.focus();
  const announcement = screen.getByRole("status");
  expect(announcement.textContent).toBe("");

  act(() => setDetailedLogging("2026-01-01T00:00:00Z"));
  rerender(controls(true));

  const settings = screen.getByRole("button", { name: "Settings" });
  expect(settings.getAttribute("aria-description")).toBe(
    "Detailed logging is on · Update ready",
  );
  expect(screen.getByRole("status")).toBe(announcement);
  expect(announcement.textContent).toBe("Detailed logging is on.");
  expect(document.activeElement).toBe(working);
});

test("the Settings control names command and skill setup and keeps its shortcut", async () => {
  appLevel(null);
  render(
    <SettingsStateContext
      value={{
        query: "",
        setQuery: () => {},
        openPage: () => {},
        refreshIndicators: () => {},
        needsSetup: { "command-line": true, "agent-skills": true },
      }}
    >
      <SidebarSettingsButton current onClick={() => {}} />
    </SettingsStateContext>,
  );
  const settings = screen.getByRole("button", { name: "Settings" });
  expect(settings.getAttribute("aria-description")).toBe(
    "Command needs setup · Skills need setup",
  );
  expect(settings.getAttribute("aria-current")).toBe("page");
  fireEvent.pointerMove(settings, { pointerType: "mouse" });
  expect((await screen.findByRole("tooltip")).textContent).toContain(
    "G then S",
  );
});
