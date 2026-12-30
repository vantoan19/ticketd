// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { DraftRecoveryProvider } from "./draft-recovery";

beforeAll(async () => {
  await preloadAllLazyViews();
});

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({
  revealItemInDir: vi.fn(),
  openUrl: vi.fn(),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isDecorated: async () => true,
    isMaximized: async () => false,
    onResized: async () => () => {},
  }),
}));

type Upgrade = Record<string, unknown>;
let emit: (payload: Upgrade) => void = () => {};
let current: Upgrade;
let startupFails = false;
const backupPath = "C:\\data\\up.db.pre-migration-1.sqlite3";

beforeEach(() => {
  vi.useFakeTimers();
  current = { revision: 1, state: "idle" };
  startupFails = false;
  vi.mocked(listen).mockImplementation((async (
    _event: string,
    handler: (event: { payload: Upgrade }) => void,
  ) => {
    emit = (payload) => {
      current = payload;
      handler({ payload });
    };
    return () => {};
  }) as unknown as typeof listen);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "workspace_upgrade_state") return current;
    if (command === "workspace_location") return "C:\\data\\up.db";
    if (command === "draft_cutover_pending") return false;
    if (command === "draft_retentions") {
      if (startupFails) throw new Error("upgrade failed: boom");
      return [];
    }
    return null;
  });
});
afterEach(() => {
  cleanup();
  delete document.documentElement.dataset.startupFrame;
  delete window.ticketdStartupMode;
  vi.useRealTimers();
  vi.resetAllMocks();
});

async function settle(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}
async function start() {
  render(
    <DraftRecoveryProvider>
      <p>App content</p>
    </DraftRecoveryProvider>,
  );
  await settle();
}
async function send(payload: Upgrade, ms = 0) {
  await act(async () => {
    emit(payload);
  });
  await settle(ms);
}

test("a normal launch shows the app and no upgrade screen", async () => {
  await start();
  expect(screen.getByText("App content")).toBeTruthy();
  await settle(1000);
  expect(screen.getByText("App content")).toBeTruthy();
  expect(screen.queryByText("Upgrading your workspace")).toBeNull();
});

test("an upgrade that finishes within 300 ms never shows the screen", async () => {
  await start();
  await send({ revision: 2, state: "backing_up", percent: 10 }, 299);
  // Until then the window is its themed canvas, not the app.
  expect(screen.queryByText("App content")).toBeNull();
  expect(screen.queryByText("Upgrading your workspace")).toBeNull();
  await send({ revision: 3, state: "done" }, 1000);
  expect(screen.queryByText("Upgrading your workspace")).toBeNull();
  expect(screen.getByText("App content")).toBeTruthy();
});

test("preparing backup shows Preparing backup with a spinner inside step 1 instead of 0%, then shows percent", async () => {
  await start();
  await send({ revision: 2, state: "needs_upgrade" }, 300);
  expect(screen.getByText("Preparing backup…")).toBeTruthy();
  expect(screen.queryByText("0%")).toBeNull();
  expect(screen.queryByRole("progressbar")).toBeNull();

  await send({ revision: 3, state: "preparing_backup" });
  expect(screen.getByRole("status").textContent).toContain(
    "Upgrading your workspace",
  );
  expect(screen.getByText("Preparing backup…")).toBeTruthy();
  expect(screen.queryByText("0%")).toBeNull();
  expect(screen.queryByRole("progressbar")).toBeNull();
  const first = screen.getByText("Back up your workspace").closest("li");
  expect(first?.getAttribute("aria-current")).toBe("step");
  expect(first?.querySelector(".ui-spin")).toBeTruthy();
  const second = screen.getByText("Upgrade your workspace").closest("li");
  expect(second?.getAttribute("data-state")).toBeNull();

  await send({ revision: 4, state: "backing_up", percent: 25 });
  expect(screen.queryByText("Preparing backup…")).toBeNull();
  expect(
    screen
      .getByRole("progressbar", { name: "Backup progress" })
      .getAttribute("aria-valuenow"),
  ).toBe("25");
  expect(screen.getByText("25%")).toBeTruthy();
});

test("backing up shows step 1 with its percent, and replaces the app", async () => {
  await start();
  await send({ revision: 2, state: "backing_up", percent: 42 }, 300);
  expect(screen.getByRole("status").textContent).toContain(
    "Upgrading your workspace",
  );
  const bar = screen.getByRole("progressbar", { name: "Backup progress" });
  expect(bar.getAttribute("aria-valuenow")).toBe("42");
  expect(screen.getByText("42%")).toBeTruthy();
  // The changing percent is not re-announced; the progressbar carries the value.
  expect(screen.getByText("42%").getAttribute("aria-hidden")).toBe("true");
  const first = screen.getByText("Back up your workspace").closest("li");
  expect(first?.getAttribute("aria-current")).toBe("step");
  expect(screen.queryByText("App content")).toBeNull();
});

test("a state already under way when the window starts is read at startup", async () => {
  current = { revision: 4, state: "backing_up", percent: 7 };
  await start();
  await settle(300);
  expect(screen.getByText("7%")).toBeTruthy();
});

test("a lower revision never replaces a newer state", async () => {
  await start();
  await send({ revision: 5, state: "upgrading" }, 300);
  await send({ revision: 4, state: "backing_up", percent: 3 });
  expect(screen.queryByRole("progressbar")).toBeNull();
});

test("upgrading marks step 1 done and step 2 current", async () => {
  await start();
  await send({ revision: 2, state: "upgrading" }, 300);
  const first = screen.getByText(/Back up your workspace/).closest("li");
  const second = screen.getByText("Upgrade your workspace").closest("li");
  expect(first?.getAttribute("data-state")).toBe("done");
  expect(within(first as HTMLElement).getByText(/Completed:/)).toBeTruthy();
  expect(second?.getAttribute("aria-current")).toBe("step");
  expect(screen.queryByRole("progressbar")).toBeNull();
});

test("waiting for another process shows the waiting line, not steps", async () => {
  await start();
  await send({ revision: 2, state: "waiting" }, 300);
  expect(screen.getByText("Waiting for it to finish")).toBeTruthy();
  expect(screen.getByText(/Another part of ticketd/)).toBeTruthy();
  expect(screen.queryByRole("list")).toBeNull();
});

test("done completes both steps, fades out, then the app appears", async () => {
  await start();
  await send({ revision: 2, state: "upgrading" }, 300);
  await send({ revision: 3, state: "done" });
  const items = screen.getAllByRole("listitem");
  expect(items.map((item) => item.getAttribute("data-state"))).toEqual([
    "done",
    "done",
  ]);
  expect(screen.queryByText("App content")).toBeNull();
  await settle(2000);
  expect(screen.queryByText("Upgrading your workspace")).toBeNull();
  expect(screen.getByText("App content")).toBeTruthy();
});

test("a failed upgrade shows the backup, a reveal button and Retry once, not the generic recovery screen", async () => {
  startupFails = true;
  await start();
  await send({
    revision: 2,
    state: "failed",
    failure: { code: "failed", message: "migration step 3 exploded" },
    backup_path: backupPath,
  });
  await settle(1000);
  expect(screen.getAllByRole("alert")).toHaveLength(1);
  expect(screen.getByText("Couldn't upgrade your workspace")).toBeTruthy();
  expect(screen.queryByText("ticketd can't open this workspace")).toBeNull();
  expect(screen.getByText(/previous version of ticketd/)).toBeTruthy();
  expect(screen.getByText(/pre-migration-1/)).toBeTruthy();
  expect(screen.queryByText(/exploded/)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Show in/ }));
  expect(revealItemInDir).toHaveBeenCalledWith(backupPath);
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText(/exploded/)).toBeTruthy();
});

test("Retry after a failed upgrade clears the remembered failure and opens again", async () => {
  startupFails = true;
  await start();
  await send({
    revision: 2,
    state: "failed",
    failure: { code: "failed", message: "boom" },
    backup_path: backupPath,
  });
  startupFails = false;
  vi.mocked(invoke).mockClear();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle(10);
  expect(vi.mocked(invoke).mock.calls[0]?.[0]).toBe("retry_workspace_open");
  expect(screen.getByText("App content")).toBeTruthy();
  expect(screen.queryByText("Couldn't upgrade your workspace")).toBeNull();
});

test("a failed backup names the workspace file and the full disk", async () => {
  startupFails = true;
  await start();
  await send({
    revision: 2,
    state: "failed",
    failure: { code: "disk_full", message: "no space left" },
    backup_path: null,
  });
  expect(screen.getByText("Couldn't back up your workspace")).toBeTruthy();
  expect(
    screen.getByText(/The disk is full. Your workspace is unchanged/),
  ).toBeTruthy();
  expect(screen.getByText("up.db")).toBeTruthy();
  expect(screen.queryByText("ticketd can't open this workspace")).toBeNull();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
});

test("a failed backup from a locked upload names the blocking upload/process and offers Retry", async () => {
  startupFails = true;
  await start();
  await send({
    revision: 2,
    state: "failed",
    failure: {
      code: "workspace_locked",
      message:
        "backup or restore failed: cannot create a pre-migration backup for up.db: another ticketd upload or process is holding the attachment upload lock",
    },
    backup_path: null,
  });
  expect(screen.getByText("Couldn't back up your workspace")).toBeTruthy();
  expect(
    screen.getByText(/Another ticketd upload or process is holding the lock/),
  ).toBeTruthy();
  expect(screen.getByText("up.db")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
  expect(screen.queryByText(/attachment upload lock/)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText(/attachment upload lock/)).toBeTruthy();
});

test("a startup failure with no upgrade involved still shows the recovery screen", async () => {
  startupFails = true;
  await start();
  expect(screen.getByText("ticketd can't open this workspace")).toBeTruthy();
});

test("static upgrade launch shows UpgradeScreen immediately without 300 ms blank delay or app flash", async () => {
  document.documentElement.dataset.startupFrame = "upgrade";
  window.ticketdStartupMode = "upgrade";
  let resolveState: (value: Upgrade) => void = () => {};
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "workspace_upgrade_state") {
      return new Promise((resolve) => {
        resolveState = resolve;
      });
    }
    if (command === "workspace_location")
      return Promise.resolve("C:\\data\\up.db");
    if (command === "draft_cutover_pending") return Promise.resolve(false);
    if (command === "draft_retentions") return Promise.resolve([]);
    return Promise.resolve(null);
  });

  render(
    <DraftRecoveryProvider>
      <p>App content</p>
    </DraftRecoveryProvider>,
  );

  // Before workspace_upgrade_state even settles (0 ms), UpgradeScreen renders immediately.
  expect(screen.getByText("Upgrading your workspace")).toBeTruthy();
  expect(screen.getByText("Preparing backup…")).toBeTruthy();
  expect(screen.queryByText("App content")).toBeNull();

  await settle();
  expect(screen.getByText("Preparing backup…")).toBeTruthy();

  await act(async () => {
    resolveState({ revision: 2, state: "backing_up", percent: 42 });
  });
  expect(screen.getByText("42%")).toBeTruthy();
  expect(screen.queryByText("App content")).toBeNull();

  // Completing the upgrade holds 600 ms + exit duration, then hands off cleanly to the app.
  await send({ revision: 3, state: "done" }, 1000);
  expect(screen.queryByText("Upgrading your workspace")).toBeNull();
  expect(screen.getByText("App content")).toBeTruthy();
});

test("static waiting launch shows Waiting for it to finish immediately without 300 ms blank delay", async () => {
  document.documentElement.dataset.startupFrame = "waiting";
  window.ticketdStartupMode = "waiting";
  render(
    <DraftRecoveryProvider>
      <p>App content</p>
    </DraftRecoveryProvider>,
  );
  // Synchronous first render before initial command resolves.
  expect(screen.getByText("Upgrading your workspace")).toBeTruthy();
  expect(screen.getByText("Waiting for it to finish")).toBeTruthy();
  expect(screen.queryByText("App content")).toBeNull();

  // Once state resolves to idle (CLI finished before React settled), app mounts cleanly.
  await settle();
  expect(screen.queryByText("Upgrading your workspace")).toBeNull();
  expect(screen.getByText("App content")).toBeTruthy();
});
