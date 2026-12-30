// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { BackupsSection } from "@/features/settings/pages/BackupsSection";
import { SyncStatusProvider } from "@/features/sync/SyncStatusProvider";
import { syncSettings, syncStatus } from "@/features/sync/sync-fixtures";
import type {
  DailyRestorePointStatus,
  RestorePoint,
} from "@/lib/api/workspace";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { SidebarSyncStatus } from "./SidebarSyncStatus";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

beforeAll(async () => {
  await preloadAllLazyViews();
});

function point(
  daysAgo: number,
  hour: number,
  kind: RestorePoint["kind"] = "daily",
): RestorePoint {
  const saved = new Date();
  saved.setDate(saved.getDate() - daysAgo);
  saved.setHours(hour, 12, 0, 0);
  return {
    path: `/workspace/restore-points/${daysAgo}-${hour}.sqlite3`,
    saved_at: saved.toISOString(),
    size_bytes: 14889779,
    kind,
    summary: {
      last_change: null,
      tickets: 1,
      documents: 0,
      activities: 0,
      evidence: 0,
      projects: 0,
      plans: 0,
    },
    problem: null,
  };
}

const save = vi.fn<() => Promise<RestorePoint>>();
const openSettings = vi.fn();
let points: RestorePoint[];
let listingFails: boolean;
let dailyChanged: (payload: unknown) => void;
let dailySnapshot: DailyRestorePointStatus;
let dailySubscriptionFails: boolean;

beforeEach(() => {
  points = [point(1, 9)];
  listingFails = false;
  dailyChanged = () => {};
  dailySnapshot = { revision: 0, running: false, failure: null };
  dailySubscriptionFails = false;
  vi.mocked(listen).mockImplementation(async (event, handler) => {
    if (event === "restore-points-daily-status") {
      if (dailySubscriptionFails) throw new Error("subscription failed");
      dailyChanged = (payload) => handler({ event, payload, id: 1 });
    }
    return () => {};
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "sync_status":
        return syncStatus();
      case "sync_settings":
        return syncSettings();
      case "sync_devices":
        return [];
      case "restore_points":
        if (listingFails) throw { code: "failed", message: "listing failed" };
        return { points, total_bytes: 14889779 };
      case "daily_restore_point_status":
        return dailySnapshot;
      case "save_restore_point":
        return save();
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

async function openBackups(status = "Everything is synced") {
  render(
    <SyncStatusProvider>
      <SettingsNavigation value={openSettings}>
        <SidebarSyncStatus />
        <BackupsSection onRestore={async () => {}} />
      </SettingsNavigation>
    </SyncStatusProvider>,
    { wrapper: RestorePointsProvider },
  );
  const settings = within(
    screen.getByRole("region", { name: "Restore points" }),
  );
  const trigger = await screen.findByRole("button", {
    name: `Sync status: ${status}`,
  });
  fireEvent.click(trigger);
  const popup = screen.getByRole("dialog");
  const row = within(popup).getByRole("button", { name: "Backups" });
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Backups details" }));
  return { popup: within(popup), card, settings };
}

test("Back up now in the sidebar shows the shared running state and refreshes both lists", async () => {
  let complete: (saved: RestorePoint) => void = () => {};
  save.mockImplementation(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  const { popup, card, settings } = await openBackups();
  expect(await card.findByText(/^Yesterday /)).toBeTruthy();
  expect(card.getByText("14.2 MB")).toBeTruthy();
  expect(card.getByText("A restore point every day")).toBeTruthy();

  fireEvent.click(popup.getByRole("button", { name: "Back up now" }));
  expect(popup.getByRole("heading", { name: "Syncing…" })).toBeTruthy();
  expect(
    settings
      .getByRole("button", { name: "Backing up…" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  fireEvent.click(settings.getByRole("button", { name: "Backing up…" }));

  const saved = point(0, 10, "manual");
  points = [saved, ...points];
  complete(saved);
  expect(await card.findByText(/^Today /)).toBeTruthy();
  expect(await settings.findByText("Saved by you")).toBeTruthy();
  expect(
    popup.getByRole("heading", { name: "Everything is synced" }),
  ).toBeTruthy();
  expect(save).toHaveBeenCalledTimes(1);

  fireEvent.click(card.getByRole("button", { name: "Open Backups" }));
  expect(openSettings).toHaveBeenCalledWith("backups-export");
});

test("daily backup activity reaches both screens and shows the new verified point", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  const { popup, card, settings } = await openBackups();
  expect(await card.findByText(/^Yesterday /)).toBeTruthy();
  act(() => dailyChanged({ revision: 1, running: true, failure: null }));
  expect(popup.getByRole("heading", { name: "Syncing…" })).toBeTruthy();
  expect(
    settings
      .getByRole("button", { name: "Backing up…" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  expect(
    popup.getByRole("button", { name: "Backups", description: "Backing up…" }),
  ).toBeTruthy();
  expect(popup.queryByRole("button", { name: "Back up now" })).toBeNull();

  points = [point(0, 9), ...points];
  act(() => dailyChanged({ revision: 2, running: false, failure: null }));
  expect(await card.findByText(/^Today /)).toBeTruthy();
  expect(await settings.findByText(/^Today, /)).toBeTruthy();
  expect(
    popup.getByRole("heading", { name: "Everything is synced" }),
  ).toBeTruthy();
  expect(save).not.toHaveBeenCalled();
});

test("a damaged restore history needs attention until a verified point is saved", async () => {
  points = [{ ...point(1, 9), problem: "an attachment is missing" }];
  const { popup, card } = await openBackups("1 thing needs you");
  expect(
    popup.getByRole("heading", { name: "1 thing needs you" }),
  ).toBeTruthy();
  expect(
    popup.getByRole("button", {
      name: "Backups",
      description: "No verified restore point",
    }),
  ).toBeTruthy();
  expect(card.getByText("No verified restore point")).toBeTruthy();
  expect(card.getByText("Can't be restored")).toBeTruthy();
  expect(card.queryByText("A restore point every day")).toBeNull();

  const saved = point(0, 10, "manual");
  save.mockImplementationOnce(async () => {
    points = [saved, ...points];
    return saved;
  });
  fireEvent.click(popup.getByRole("button", { name: "Back up now" }));
  expect(
    await popup.findByRole("heading", { name: "Everything is synced" }),
  ).toBeTruthy();
  expect(card.getByText("A restore point every day")).toBeTruthy();
});

test("the closed sidebar reports damaged backups without visiting Settings", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  points = [{ ...point(0, 9), problem: "an attachment is missing" }];
  render(
    <SyncStatusProvider>
      <SidebarSyncStatus />
    </SyncStatusProvider>,
    { wrapper: RestorePointsProvider },
  );

  expect(
    await screen.findByRole("button", {
      name: "Sync status: 1 thing needs you",
    }),
  ).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a missed daily completion event does not leave manual backups disabled", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  const { popup, card, settings } = await openBackups();
  expect(await card.findByText(/^Yesterday /)).toBeTruthy();
  vi.useFakeTimers();
  act(() => dailyChanged({ revision: 1, running: true, failure: null }));
  expect(
    settings
      .getByRole("button", { name: "Backing up…" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  expect(popup.queryByRole("button", { name: "Back up now" })).toBeNull();

  points = [point(0, 10), ...points];
  dailySnapshot = { revision: 2, running: false, failure: null };
  await act(async () => {
    await vi.advanceTimersByTimeAsync(5_000);
  });
  expect(card.getByText(/^Today /)).toBeTruthy();
  expect(
    settings
      .getByRole("button", { name: "Back up now" })
      .getAttribute("aria-disabled"),
  ).toBeNull();
  expect(popup.getByRole("button", { name: "Back up now" })).toBeTruthy();
});

test("the native snapshot and a later subscription recover from a failed listener", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  dailySubscriptionFails = true;
  dailySnapshot = { revision: 1, running: true, failure: null };
  vi.useFakeTimers();
  render(
    <SyncStatusProvider>
      <SidebarSyncStatus />
    </SyncStatusProvider>,
    { wrapper: RestorePointsProvider },
  );

  await act(async () => vi.advanceTimersByTimeAsync(0));
  expect(
    screen.getByRole("button", { name: "Sync status: Syncing…" }),
  ).toBeTruthy();

  dailySubscriptionFails = false;
  dailySnapshot = { revision: 2, running: false, failure: null };
  await act(async () => vi.advanceTimersByTimeAsync(5_000));
  expect(
    screen.getByRole("button", { name: "Sync status: Everything is synced" }),
  ).toBeTruthy();

  act(() => dailyChanged({ revision: 3, running: true, failure: null }));
  expect(
    screen.getByRole("button", { name: "Sync status: Syncing…" }),
  ).toBeTruthy();
});

test("the idle sidebar reconciles a missed daily failure event", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  vi.useFakeTimers();
  render(
    <SyncStatusProvider>
      <SidebarSyncStatus />
    </SyncStatusProvider>,
    { wrapper: RestorePointsProvider },
  );
  await act(async () => vi.advanceTimersByTimeAsync(0));
  expect(
    screen.getByRole("button", { name: "Sync status: Everything is synced" }),
  ).toBeTruthy();

  vi.mocked(invoke).mockClear();
  await act(async () => vi.advanceTimersByTimeAsync(60_000));
  expect(invoke).toHaveBeenCalledWith("daily_restore_point_status");
  expect(invoke).not.toHaveBeenCalledWith("restore_points");

  dailySnapshot = {
    revision: 1,
    running: false,
    failure: { code: "failed", message: "disk is full" },
  };
  await act(async () => vi.advanceTimersByTimeAsync(60_000));
  expect(
    screen.getByRole("button", { name: "Sync status: 1 thing needs you" }),
  ).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a manual restore point does not clear a daily backup failure", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  dailySnapshot = {
    revision: 1,
    running: false,
    failure: { code: "failed", message: "disk is full" },
  };
  const { popup, card, settings } = await openBackups("1 thing needs you");
  expect(await card.findByText(/^Daily backup failed/)).toBeTruthy();
  expect(card.queryByRole("button", { name: "Retry" })).toBeNull();

  const saved = point(0, 10, "manual");
  save.mockImplementationOnce(async () => {
    points = [saved, ...points];
    return saved;
  });
  fireEvent.click(popup.getByRole("button", { name: "Back up now" }));
  await settings.findByText("Restore point saved.");
  expect(
    card.getByText(/^Daily backup failed · Last verified Today /),
  ).toBeTruthy();
  expect(settings.getByRole("alert").textContent).toContain(
    "Couldn't save the daily restore point",
  );

  act(() => dailyChanged({ revision: 2, running: false, failure: null }));
  expect(card.queryByRole("alert")).toBeNull();
});

test("the daily warning leaves an older verified restore point reachable in Settings", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  dailySnapshot = {
    revision: 1,
    running: false,
    failure: { code: "failed", message: "today's copy is damaged" },
  };
  points = [0, 1, 2].map((day) => ({
    ...point(day, 9),
    problem: "an attachment is missing",
  }));
  points.push(point(3, 9));

  const { card, settings } = await openBackups("1 thing needs you");
  expect(
    await card.findByText(/^Daily backup failed · Last verified /),
  ).toBeTruthy();
  expect(settings.queryByRole("button", { name: /^Restore…/ })).toBeNull();
  fireEvent.click(settings.getByRole("button", { name: "Show all" }));
  expect(settings.getByRole("button", { name: /^Restore…/ })).toBeTruthy();
  expect(settings.getByRole("alert").textContent).toContain(
    "Couldn't save the daily restore point",
  );
});

test("a failed Settings backup keeps the verified point in the popup and leaves the action available", async () => {
  points = [{ ...point(0, 9), problem: "an attachment is missing" }, ...points];
  save.mockRejectedValueOnce({ code: "failed", message: "disk is full" });
  const { popup, card, settings } = await openBackups();
  expect(await card.findByText(/^Yesterday /)).toBeTruthy();
  expect(
    popup.getByRole("button", { name: "Backups", description: /^Yesterday / }),
  ).toBeTruthy();
  expect(card.getByText("Can't be restored")).toBeTruthy();

  fireEvent.click(settings.getByRole("button", { name: "Back up now" }));
  expect((await card.findByRole("alert")).textContent).toContain(
    "Couldn't save a restore point",
  );
  expect(settings.getByRole("alert").textContent).toContain(
    "Couldn't save a restore point",
  );
  expect(
    popup.getByRole("heading", { name: "1 thing needs you" }),
  ).toBeTruthy();
  expect(card.getByText(/^Yesterday /)).toBeTruthy();
  expect(
    card.getByText(/^Backup failed · Last verified Yesterday /),
  ).toBeTruthy();
  expect(
    popup
      .getByRole("button", { name: "Back up now" })
      .getAttribute("aria-disabled"),
  ).toBeNull();
  const saved = point(0, 10, "manual");
  save.mockResolvedValueOnce(saved);
  fireEvent.click(card.getByRole("button", { name: "Retry" }));
  await settings.findByText("Restore point saved.");
  expect(save).toHaveBeenCalledTimes(2);
  expect(card.queryByRole("alert")).toBeNull();
});

test("a failed reload keeps the last verified points and retries the list from the card", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  const { popup, card, settings } = await openBackups();
  expect(await card.findByText(/^Yesterday /)).toBeTruthy();

  listingFails = true;
  act(() => dailyChanged({ revision: 1, running: false, failure: null }));
  expect(
    await card.findByText(/Couldn't list the restore points/),
  ).toBeTruthy();
  expect(
    popup.getByRole("heading", { name: "1 thing needs you" }),
  ).toBeTruthy();
  expect(
    card.getByText(/^Unavailable · Last verified Yesterday /),
  ).toBeTruthy();
  expect(card.getByText(/^Yesterday /)).toBeTruthy();
  expect(settings.getByText(/^Yesterday,/)).toBeTruthy();

  listingFails = false;
  points = [point(0, 10, "manual"), ...points];
  fireEvent.click(card.getByRole("button", { name: "Retry" }));
  expect(await card.findByText(/^Today /)).toBeTruthy();
  expect(card.queryByRole("alert")).toBeNull();
  expect(save).not.toHaveBeenCalled();
});
