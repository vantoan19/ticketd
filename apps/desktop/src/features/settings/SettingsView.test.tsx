import { revealFailureDetails } from "@/test/failure-details";
// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { SettingsView } from "@/features/settings/SettingsView";
import { SettingsStateContext } from "@/features/settings/use-settings-state";
import { SyncStatusContext } from "@/features/sync/sync-status";
import { syncSettings, syncStatus } from "@/features/sync/sync-fixtures";
import { syncApi } from "@/lib/sync-api";
import { loadPreferences } from "@/lib/preferences";
import { workspaceClient } from "@/lib/api/workspace";
import { cliClient } from "@/lib/api/cli";
import { formatDateTime } from "@/lib/format";
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi
    .fn()
    .mockImplementation(async (command: string) =>
      command === "attachment_upload_destination"
        ? { kind: "local" }
        : 104857600,
    ),
}));

vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: {
    info: vi.fn(),
    reveal: vi.fn(),
    openLink: vi.fn(),
    restorePoints: vi.fn(),
    saveRestorePoint: vi.fn(),
    chooseBackupFile: vi.fn(),
    inspectBackup: vi.fn(),
  },
}));
vi.mock("@/lib/api/cli", () => ({ cliClient: { check: vi.fn() } }));
vi.mock("@/lib/api/agent-skills", () => ({
  agentSkillsClient: { list: vi.fn(async () => []), install: vi.fn() },
}));
vi.mock("@/lib/api/notifications", () => ({
  notificationClient: {
    permission: vi.fn(async () => ({
      state: "allowed",
      reported: true,
      settings: true,
    })),
    notify: vi.fn(),
  },
}));
vi.mock("@/lib/api/client", () => ({
  client: {
    exportWorkspace: vi.fn(),
    restoreWorkspace: vi.fn(),
  },
}));
vi.mock("@/lib/sync-api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/sync-api")>()),
  syncApi: {
    status: vi.fn(),
    settings: vi.fn(),
    setSettings: vi.fn(),
    setupOptions: vi.fn(),
    devices: vi.fn(),
    flushOnExit: vi.fn(),
  },
}));

const info = {
  path: "/Users/me/Library/Application Support/ticketd/workspace.sqlite3",
  tickets: 42,
  projects: 3,
  active_plans: 2,
  documents: 0,
  size_bytes: 2_621_440,
  format_version: 20,
};

beforeEach(() => {
  vi.mocked(cliClient.check).mockResolvedValue({
    found: false,
    on_path: false,
    path: null,
    version: null,
    version_matches: null,
    workspace_path: null,
    workspace_matches: null,
    app_version: "0.1.0",
    app_workspace_path: null,
    suggested_directory: "~/.local/bin",
  });
  vi.mocked(workspaceClient.info).mockResolvedValue(info);
  vi.mocked(workspaceClient.reveal).mockResolvedValue(undefined);
  vi.mocked(workspaceClient.openLink).mockResolvedValue(undefined);
  vi.mocked(workspaceClient.restorePoints).mockResolvedValue({
    points: [],
    total_bytes: 0,
  });
  vi.mocked(syncApi.settings).mockResolvedValue(syncSettings());
  vi.mocked(syncApi.devices).mockResolvedValue([]);
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.clearAllMocks();
});

test("choosing Dark or Full width is stored and exposed as selected", () => {
  render(<SettingsView selected="appearance" onRestore={async () => {}} />);
  const checked = (name: string | RegExp) =>
    screen.getByRole("radio", { name }).getAttribute("aria-checked");
  expect(checked(/^System/)).toBe("true");
  fireEvent.click(screen.getByRole("radio", { name: /^Dark/ }));
  fireEvent.click(screen.getByRole("radio", { name: /Full width/ }));
  expect(checked(/^Dark/)).toBe("true");
  expect(checked(/Full width/)).toBe("true");
  expect(loadPreferences()).toMatchObject({
    theme: "dark",
    openTickets: "expanded",
  });
});

test("a page opens at its top, not where the previous page was scrolled", () => {
  const view = render(
    <SettingsView selected="appearance" onRestore={async () => {}} />,
  );
  const scroller = view.container.querySelector(".settings-page")!;
  scroller.scrollTop = 600;
  view.rerender(<SettingsView selected="files" onRestore={async () => {}} />);
  expect(scroller.scrollTop).toBe(0);
});

test("the removed Google Drive page opens Storage for new attachments", () => {
  render(<SettingsView selected="google-drive" onRestore={async () => {}} />);
  expect(
    screen.getByRole("heading", { level: 1, name: "Storage" }),
  ).toBeTruthy();
  expect(screen.queryByRole("region", { name: "Appearance" })).toBeNull();
});

test("Workspace sync opens as its own page, apart from Storage", () => {
  render(<SettingsView selected="workspace-sync" onRestore={async () => {}} />);
  expect(
    screen.getByRole("heading", { level: 1, name: "Workspace sync" }),
  ).toBeTruthy();
  expect(screen.queryByRole("heading", { level: 1, name: "Files" })).toBeNull();
});

test("Backups & export shows the Workspace file, its counts, size and format version", async () => {
  render(
    <SettingsView selected="backups-export" onRestore={async () => {}} />,
    { wrapper: RestorePointsProvider },
  );
  await screen.findAllByText("workspace.sqlite3");
  // The full path is in the PathText tooltip, not a native title.
  const folder = document.querySelector<HTMLElement>(
    '[data-slot="path-text"]',
  )!;
  expect(folder.textContent).toBe("~/Library/Application Support/ticketd");
  fireEvent.pointerMove(folder);
  expect((await screen.findByRole("tooltip")).textContent).toBe(
    "/Users/me/Library/Application Support/ticketd",
  );
  fireEvent.keyDown(document.body, { key: "Escape" });
  const text = screen
    .getByRole("region", { name: "Location" })
    .querySelector(".settings-list-footer-text")?.textContent;
  expect(text).toBe("42 tickets · 0 Documents · 2 Plans · 2.5 MB · format 20");
});

test("Copy path puts the workspace path on the clipboard", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  render(
    <SettingsView selected="backups-export" onRestore={async () => {}} />,
    { wrapper: RestorePointsProvider },
  );
  fireEvent.click(await screen.findByRole("button", { name: "Copy path" }));
  await waitFor(() => expect(writeText).toHaveBeenCalledWith(info.path));
  expect(await screen.findByText("Copied")).toBeTruthy();
});

test("Show in the file manager reveals the workspace file", async () => {
  render(
    <SettingsView selected="backups-export" onRestore={async () => {}} />,
    { wrapper: RestorePointsProvider },
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Show in / }));
  await waitFor(() =>
    expect(workspaceClient.reveal).toHaveBeenCalledWith(info.path),
  );
});

test("a workspace that cannot be read shows an error instead of counts", async () => {
  vi.mocked(workspaceClient.info).mockRejectedValue(new Error("locked"));
  render(
    <SettingsView selected="backups-export" onRestore={async () => {}} />,
    { wrapper: RestorePointsProvider },
  );
  await revealFailureDetails();
  expect(screen.getByRole("alert").textContent).toContain("locked");
  expect(screen.queryByLabelText("Workspace path")).toBeNull();
});

test("Follow tickets I create is on by default and the choice persists", () => {
  render(<SettingsView selected="attention" onRestore={async () => {}} />);
  const follow = screen.getByRole("switch", {
    name: "Follow tickets I create",
  });
  expect(follow.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(follow);
  expect(follow.getAttribute("aria-checked")).toBe("false");
  expect(loadPreferences().followCreated).toBe(false);
});

test("Location, Backups and Export are one page in that order", async () => {
  render(
    <SettingsView selected="backups-export" onRestore={async () => {}} />,
    { wrapper: RestorePointsProvider },
  );
  await screen.findAllByText("workspace.sqlite3");
  expect(
    screen
      .getAllByRole("heading", { level: 2 })
      .map((heading) => heading.textContent)
      .filter((text) =>
        ["Location", "Restore points", "Export"].includes(text ?? ""),
      ),
  ).toEqual(["Location", "Restore points", "Export"]);
});

test("Storage compares owned worktrees and opens a checkout folder", async () => {
  const fast = "57cbd258-751d-414b-b381-3ff3bf4311a3";
  const big = "2c151da4-6ab4-4a43-8c8c-6ae5aadb7ece";
  const missing = "3ae0f40c-aa9c-4ca0-8178-5c6d20787ce7";
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id: fast,
            path: "/workspace/fast",
            branch: "recent-edit",
            availability: "available",
            project_name: "Current",
            project_archived: false,
            in_use: null,
          },
          {
            id: big,
            path: "/workspace/big",
            branch: "ticketd/large-build",
            availability: "available",
            project_name: "Example",
            project_archived: true,
            in_use: false,
          },
          {
            id: missing,
            path: "/workspace/moved",
            branch: "moved-work",
            availability: "moved",
            project_name: "Example",
            project_archived: false,
            in_use: null,
          },
        ];
      case "worktree_storage_measure":
        return [
          {
            id: fast,
            measurement: {
              size_bytes: 12,
              size_complete: true,
              edit_complete: true,
              last_file_edit: "2026-11-27T15:10:00Z",
            },
          },
          {
            id: big,
            measurement: {
              size_bytes: 1039,
              size_complete: true,
              edit_complete: true,
              last_file_edit: "2026-11-25T15:10:00Z",
            },
          },
        ];
      case "worktree_storage_preview_removal":
        return {
          path: "/workspace/moved",
          branch: null,
          commit: null,
          size_bytes: null,
          clean: null,
          ignored_paths: [],
          related_chats: [],
          blocker: "moved",
          review: null,
        };
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const table = await screen.findByRole("table", { name: "Worktrees" });
  await within(table).findByText("1.0 KB");
  const rows = () => within(table).getAllByRole("row").slice(1);
  expect(rows()[0]?.textContent).toContain("large-build");
  expect(rows()[0]?.textContent).toContain("Archived");
  expect(rows()[1]?.textContent).toContain("12 B");
  expect(rows()[1]?.textContent).toContain("Usage unknown");

  const tooltipOnFocus = async (element: HTMLElement, text: string) => {
    fireEvent.keyDown(document.body, { key: "Tab" });
    act(() => element.focus());
    expect(document.activeElement).toBe(element);
    expect((await screen.findByRole("tooltip")).textContent).toBe(text);
    act(() => element.blur());
  };
  const name = within(table)
    .getByText("large-build")
    .closest<HTMLElement>("[tabindex]")!;
  fireEvent.keyDown(document.body, { key: "Tab" });
  act(() => name.focus());
  const identity = await screen.findByRole("tooltip");
  expect(within(identity).getByText("ticketd/large-build")).toBeTruthy();
  expect(within(identity).getByText("/workspace/big")).toBeTruthy();
  act(() => name.blur());
  await tooltipOnFocus(
    within(table).getByText("1.0 KB"),
    `${(1039).toLocaleString()} bytes`,
  );
  const exactDate = "2026-11-25T15:10:00Z";
  const time = table.querySelector<HTMLElement>(
    `time[datetime="${exactDate}"]`,
  );
  expect(time).not.toBeNull();
  expect(time?.tabIndex).toBe(0);
  if (time) await tooltipOnFocus(time, formatDateTime(exactDate));
  fireEvent.click(
    within(table).getByRole("button", { name: "Last file edit" }),
  );
  expect(rows()[0]?.textContent).toContain("recent-edit");
  expect(
    within(table)
      .getByRole("columnheader", { name: "Last file edit" })
      .getAttribute("aria-sort"),
  ).toBe("descending");
  fireEvent.keyDown(
    within(table).getByRole("button", { name: "Actions for recent-edit" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Open folder" }));
  expect(invoke).toHaveBeenCalledWith("worktree_storage_open_folder", {
    id: fast,
  });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  fireEvent.keyDown(
    within(table).getByRole("button", { name: "Actions for moved-work" }),
    { key: "Enter" },
  );
  const disabled = await screen.findByRole("menuitem", {
    name: /^Open folder/,
  });
  expect(disabled.getAttribute("aria-disabled")).toBe("true");
  expect(within(disabled).getByText("Folder moved")).toBeTruthy();
  fireEvent.click(screen.getByRole("menuitem", { name: "Review removal…" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Can’t remove moved-work",
  });
  expect(within(dialog).getByText("/workspace/moved")).toBeTruthy();
  expect(
    within(dialog).getByText("Recorded branch").nextElementSibling?.textContent,
  ).toBe("moved-work");
  fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      within(table).getByRole("button", { name: "Actions for moved-work" }),
    ),
  );
});

test("Storage keeps last readings during a refresh and identifies incomplete results", async () => {
  const older = "dff916c7-75c3-4311-8a22-6f301c765c97";
  const newPartial = "2cf7a779-96fb-4845-b9e3-704dcba422c4";
  const entries = [
    {
      id: older,
      path: "/workspace/older",
      branch: "cached",
      availability: "available",
      project_name: "Example",
      project_archived: false,
      in_use: false,
    },
    {
      id: newPartial,
      path: "/workspace/partial",
      branch: "partial",
      availability: "available",
      project_name: "Example",
      project_archived: false,
      in_use: false,
    },
  ];
  let finishRefresh: (result: unknown) => void = () => {};
  const refresh = new Promise((resolve) => {
    finishRefresh = resolve;
  });
  let read = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return entries;
      case "worktree_storage_measure":
        if (read++ > 0) return refresh;
        return [
          {
            id: older,
            measurement: {
              size_bytes: 24,
              size_complete: true,
              edit_complete: true,
              last_file_edit: "2026-11-25T15:10:00Z",
            },
          },
          {
            id: newPartial,
            measurement: {
              size_bytes: null,
              size_complete: false,
              edit_complete: false,
              last_file_edit: null,
            },
          },
        ];
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });

  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const table = await screen.findByRole("table", { name: "Worktrees" });
  expect(await within(table).findByText("24 B")).toBeTruthy();
  expect(
    await within(table).findByText("Example · Measurement unavailable"),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Refresh worktrees" }));
  expect(screen.getByText("Measuring worktrees…")).toBeTruthy();
  expect(within(table).getByText("24 B")).toBeTruthy();
  await act(async () =>
    finishRefresh(
      [older, newPartial].map((id) => ({
        id,
        measurement: {
          size_bytes: 50,
          size_complete: false,
          edit_complete: false,
          last_file_edit: null,
        },
      })),
    ),
  );
  expect(
    await within(table).findByText("Example · Previous reading"),
  ).toBeTruthy();
  expect(within(table).getByText("24 B")).toBeTruthy();
  expect(within(table).getByText("≥ 50 B")).toBeTruthy();
  expect(screen.queryByText("Measuring worktrees…")).toBeNull();
});

test("Storage keeps each complete reading when other measurements fail", async () => {
  const id = "ea4f838b-f1be-4e58-adf9-b19747f2706c";
  const firstEdit = "2026-11-25T15:10:00Z";
  const latestEdit = "2026-11-26T11:30:00Z";
  const results = [
    {
      size_bytes: 24,
      size_complete: true,
      edit_complete: true,
      last_file_edit: firstEdit,
    },
    {
      size_bytes: 100,
      size_complete: true,
      edit_complete: false,
      last_file_edit: null,
    },
    {
      size_bytes: 50,
      size_complete: false,
      edit_complete: true,
      last_file_edit: latestEdit,
    },
  ];
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id,
            path: "/workspace/cache",
            branch: "readings",
            availability: "available",
            project_name: "Example",
            project_archived: false,
            in_use: false,
          },
        ];
      case "worktree_storage_measure": {
        const measurement = results.shift();
        if (!measurement) throw new Error("Could not read the checkout");
        return [{ id, measurement }];
      }
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });

  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const row = await screen.findByRole("row", { name: /^readings/ });
  await within(row).findByText("24 B");
  const refresh = () =>
    screen.getByRole<HTMLButtonElement>("button", {
      name: "Refresh worktrees",
    });
  const measure = async () => {
    fireEvent.click(refresh());
    await waitFor(() => expect(refresh().disabled).toBe(false));
  };

  await measure();
  expect(within(row).getByText("100 B")).toBeTruthy();
  expect(row.querySelector("time")?.dateTime).toBe(firstEdit);
  await measure();
  expect(within(row).getByText("100 B")).toBeTruthy();
  expect(row.querySelector("time")?.dateTime).toBe(latestEdit);

  await measure();
  expect(screen.getByText("Couldn't measure worktree storage.")).toBeTruthy();
  expect(within(row).getByText("Example · Previous reading")).toBeTruthy();
  expect(within(row).getByText("100 B")).toBeTruthy();
  expect(row.querySelector("time")?.dateTime).toBe(latestEdit);
});

test("Storage clears ignored-file approval when removal needs a fresh review", async () => {
  const id = "6289da21-5cd1-4399-aace-a46d227b1a97";
  const next = "81356447-c853-42e4-abcb-48e66bd82ba9";
  const path = "/workspace/long worktree folder/cleanup";
  let previews = 0;
  let attempts = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id,
            path,
            branch: "cleanup",
            availability: "available",
            project_name: "Example",
            project_archived: false,
            in_use: false,
          },
          {
            id: next,
            path: "/workspace/next",
            branch: "next",
            availability: "available",
            project_name: "Example",
            project_archived: false,
            in_use: false,
          },
        ];
      case "worktree_storage_measure":
        return [];
      case "worktree_storage_preview_removal":
        return {
          path,
          branch: "cleanup",
          commit: "324fcc2",
          size_bytes: 21,
          clean: true,
          ignored_paths: [previews === 0 ? ".env.local" : "dist/"],
          related_chats: [],
          blocker: null,
          review: `review-${++previews}`,
        };
      case "worktree_storage_remove":
        return ++attempts === 1
          ? { kind: "review_again" }
          : { kind: "removed", branch: "cleanup" };
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const trigger = await screen.findByRole("button", {
    name: "Actions for cleanup",
  });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Review removal…" }),
  );
  const dialog = await screen.findByRole("dialog");
  expect(dialog.getAttribute("data-size")).toBe("sm");
  await within(dialog).findByText(".env.local");
  expect(within(dialog).getByText(path)).toBeTruthy();
  expect(within(dialog).getByText("21 B")).toBeTruthy();
  expect(document.activeElement).toBe(
    within(dialog).getByRole("button", { name: "Cancel" }),
  );
  const remove = () =>
    within(dialog).getByRole<HTMLButtonElement>("button", {
      name: "Remove worktree",
    });
  const acknowledge = () =>
    within(dialog).getByRole<HTMLInputElement>("checkbox", {
      name: "Delete these ignored files",
    });
  expect(remove().disabled).toBe(true);
  fireEvent.click(acknowledge());
  fireEvent.click(remove());
  await within(dialog).findByText(/The checkout changed/);
  expect(within(dialog).queryByText("Clean working tree")).toBeNull();
  expect(within(dialog).queryByText("21 B")).toBeNull();
  fireEvent.click(within(dialog).getByRole("button", { name: "Review again" }));
  await within(dialog).findByText("dist/");
  expect(acknowledge().checked).toBe(false);
  expect(remove().disabled).toBe(true);
  fireEvent.click(acknowledge());
  fireEvent.click(remove());
  await screen.findByText("Removed cleanup. Branch kept.");
  expect(invoke).toHaveBeenLastCalledWith("worktree_storage_remove", {
    id,
    review: "review-2",
    acknowledgeIgnored: true,
    closeRunningTerminals: false,
  });
  expect(
    screen.queryByRole("button", { name: "Actions for cleanup" }),
  ).toBeNull();
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Actions for next" }),
    ),
  );
});

test("Storage explains active use and retries a Git refusal after a fresh review", async () => {
  const id = "0af60176-5fdc-4b8e-9dd3-df0ade0094dd";
  let inUse = true;
  let previews = 0;
  let attempts = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id,
            path: "/workspace/cleanup",
            branch: "cleanup",
            availability: "available",
            project_name: "Example",
            project_archived: false,
            in_use: true,
          },
        ];
      case "worktree_storage_measure":
        return [];
      case "worktree_storage_preview_removal":
        return {
          path: "/workspace/cleanup",
          branch: "cleanup",
          commit: "324fcc2",
          size_bytes: 21,
          clean: true,
          ignored_paths: inUse ? ["dist/"] : [],
          related_chats: ["Review the rollout"],
          blocker: inUse ? "active_use" : null,
          review: inUse ? null : `preview-${++previews}`,
        };
      case "worktree_storage_remove":
        return ++attempts === 1
          ? { kind: "git_refused", details: "Permission denied by Git fixture" }
          : { kind: "removed", branch: "cleanup" };
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  await screen.findByText("Example · In use");
  const trigger = screen.getByRole("button", { name: "Actions for cleanup" });
  async function openReview() {
    fireEvent.keyDown(trigger, { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Review removal…" }),
    );
    return screen.findByRole("dialog");
  }

  let dialog = await openReview();
  await within(dialog).findByText(
    /A Chat or Automation is using this worktree/,
  );
  expect(within(dialog).getByText("Review the rollout")).toBeTruthy();
  expect(within(dialog).getByText("dist/")).toBeTruthy();
  expect(
    within(dialog).queryByText("Ignored files will be deleted"),
  ).toBeNull();
  expect(within(dialog).queryByRole("checkbox")).toBeNull();
  expect(
    within(dialog).queryByRole("button", { name: "Remove worktree" }),
  ).toBeNull();
  fireEvent.keyDown(within(dialog).getByRole("button", { name: "Close" }), {
    key: "Escape",
  });
  await waitFor(() => expect(document.activeElement).toBe(trigger));

  inUse = false;
  dialog = await openReview();
  fireEvent.click(
    await within(dialog).findByRole("button", { name: "Remove worktree" }),
  );
  await within(dialog).findByText("Couldn’t remove the worktree");
  fireEvent.click(within(dialog).getByRole("button", { name: "Details" }));
  expect(
    within(dialog).getByText("Permission denied by Git fixture"),
  ).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Review again" }));
  fireEvent.click(
    await within(dialog).findByRole("button", { name: "Remove worktree" }),
  );
  await screen.findByText("Removed cleanup. Branch kept.");
  expect(invoke).toHaveBeenLastCalledWith("worktree_storage_remove", {
    id,
    review: "preview-2",
    acknowledgeIgnored: false,
    closeRunningTerminals: false,
  });
  const empty = screen.getByText("No worktrees yet.");
  await waitFor(() =>
    expect(document.activeElement?.contains(empty)).toBe(true),
  );
});

test("Storage checks a partially removed checkout after its remaining files are moved", async () => {
  const id = "bdd28079-9362-451b-bd97-9a92064236b2";
  const path = "/workspace/cleanup";
  let blocker: "partial_removal" | "removed" | null = null;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id,
            path,
            branch: "cleanup",
            availability: "available",
            project_name: "Example",
            project_archived: false,
            in_use: false,
          },
        ];
      case "worktree_storage_measure":
        return [];
      case "worktree_storage_preview_removal":
        return {
          path,
          branch: "cleanup",
          commit: null,
          size_bytes: null,
          clean: null,
          ignored_paths: [],
          related_chats: [],
          blocker,
          review: blocker === null ? "preview" : null,
        };
      case "worktree_storage_remove":
        blocker = "partial_removal";
        return { kind: "partial_removal", details: "Permission denied" };
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Actions for cleanup" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Review removal…" }),
  );
  const dialog = within(await screen.findByRole("dialog"));
  fireEvent.click(
    await dialog.findByRole("button", { name: "Remove worktree" }),
  );
  await dialog.findByText("Files remain in the checkout folder");
  fireEvent.click(dialog.getByRole("button", { name: "Check folder again" }));
  await dialog.findByText(/move the folder to a safe location/);
  expect(dialog.queryByRole("button", { name: "Remove worktree" })).toBeNull();

  blocker = "removed";
  fireEvent.click(dialog.getByRole("button", { name: "Check folder again" }));
  await screen.findByText("Removed cleanup. Branch kept.");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "worktree_storage_remove"),
  ).toHaveLength(1);
});

test("Storage warns about running terminals across owners, preserves on Cancel, and closes on Confirm", async () => {
  const id = "3c6d4234-9c44-4a56-8b5a-3dc06b3f0e41";
  const path = "/workspace/ticketd-wt/cache-fix";
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id,
            path,
            branch: "fix/cache-sign-in",
            availability: "available",
            project_name: "ticketd",
            project_archived: false,
            in_use: true,
          },
        ];
      case "worktree_storage_measure":
        return [];
      case "worktree_storage_preview_removal":
        return {
          path,
          branch: "fix/cache-sign-in",
          commit: "a1b2c3d",
          size_bytes: 412 * 1024 * 1024,
          clean: true,
          ignored_paths: [],
          related_chats: ["Fix the cache after sign-in"],
          blocker: null,
          review: "review-terminals-1",
          running_terminals: [
            {
              id: "term-1",
              title: "npm run dev",
              shell_name: "zsh",
              owner: { kind: "chat", id: "chat-1" },
            },
            {
              id: "term-2",
              title: "zsh",
              shell_name: "zsh",
              owner: { kind: "ticket", id: "T-UB412" },
            },
          ],
        };
      case "worktree_storage_remove":
        return { kind: "removed", branch: "fix/cache-sign-in" };
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });

  render(<SettingsView selected="files" onRestore={async () => {}} />);
  await screen.findByText("ticketd · In use");
  const trigger = screen.getByRole("button", {
    name: "Actions for fix/cache-sign-in",
  });
  async function openReview() {
    fireEvent.keyDown(trigger, { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Review removal…" }),
    );
    return screen.findByRole("dialog");
  }

  let dialog = await openReview();
  await within(dialog).findByText("2 terminals are running in this folder");
  expect(
    within(dialog).getByText(
      "Removing the worktree closes npm run dev and zsh.",
    ),
  ).toBeTruthy();

  // Cancel preserves the worktree and never invokes removal.
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "worktree_storage_remove"),
  ).toHaveLength(0);
  expect(
    screen.getByRole("button", { name: "Actions for fix/cache-sign-in" }),
  ).toBeTruthy();

  // Confirm passes closeRunningTerminals: true and removes the worktree.
  dialog = await openReview();
  await within(dialog).findByText("2 terminals are running in this folder");
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Remove worktree" }),
  );
  await screen.findByText("Removed fix/cache-sign-in. Branch kept.");
  expect(invoke).toHaveBeenLastCalledWith("worktree_storage_remove", {
    id,
    review: "review-terminals-1",
    acknowledgeIgnored: false,
    closeRunningTerminals: true,
  });
});

test("Storage keeps active_use blocking when an unrelated claim is active alongside running terminals", async () => {
  const id = "9a01b70d-13f1-4628-a06c-c3b7a00b319c";
  let unrelatedActive = true;
  let count = 1;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id,
            path: "/workspace/wt/busy",
            branch: "feat/busy",
            availability: "available",
            project_name: "ticketd",
            project_archived: false,
            in_use: true,
          },
        ];
      case "worktree_storage_measure":
        return [];
      case "worktree_storage_preview_removal":
        return {
          path: "/workspace/wt/busy",
          branch: "feat/busy",
          commit: "deadbee",
          size_bytes: 1024,
          clean: true,
          ignored_paths: [],
          related_chats: [],
          blocker: unrelatedActive ? "active_use" : null,
          review: unrelatedActive ? null : `review-${count}`,
          running_terminals:
            count === 1
              ? [
                  {
                    id: "term-1",
                    title: "zsh",
                    shell_name: "zsh",
                    owner: { kind: "chat", id: "chat-1" },
                  },
                ]
              : [
                  {
                    id: "term-1",
                    title: "npm run dev",
                    shell_name: "zsh",
                    owner: { kind: "chat", id: "chat-1" },
                  },
                  {
                    id: "term-2",
                    title: "vitest",
                    shell_name: "zsh",
                    owner: { kind: "ticket", id: "T-1" },
                  },
                  {
                    id: "term-3",
                    title: "cargo watch",
                    shell_name: "zsh",
                    owner: { kind: "plan", id: "P-1" },
                  },
                  {
                    id: "term-4",
                    title: "zsh",
                    shell_name: "zsh",
                    owner: { kind: "ticket", id: "T-2" },
                  },
                ],
        };
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });

  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const trigger = await screen.findByRole("button", {
    name: "Actions for feat/busy",
  });
  async function openReview() {
    fireEvent.keyDown(trigger, { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Review removal…" }),
    );
    return screen.findByRole("dialog");
  }

  let dialog = await openReview();
  await within(dialog).findByText(
    /A Chat or Automation is using this worktree/,
  );
  expect(within(dialog).queryByText(/Removing the worktree closes/)).toBeNull();
  expect(
    within(dialog).queryByRole("button", { name: "Remove worktree" }),
  ).toBeNull();
  fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  // Single terminal copy when unblocked.
  unrelatedActive = false;
  dialog = await openReview();
  await within(dialog).findByText("1 terminal is running in this folder");
  expect(
    within(dialog).getByText("Removing the worktree closes zsh."),
  ).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  // 4+ terminals summarize the first three and count the rest.
  count = 4;
  dialog = await openReview();
  await within(dialog).findByText("4 terminals are running in this folder");
  expect(
    within(dialog).getByText(
      "Removing the worktree closes npm run dev, vitest, cargo watch, and 1 other.",
    ),
  ).toBeTruthy();
});

test("Storage refreshes running terminals after review_again when a shell starts mid-review", async () => {
  const id = "51b1a0c7-98b3-4027-ab89-37b944524a12";
  let previews = 0;
  let attempts = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "worktree_storage_list":
        return [
          {
            id,
            path: "/workspace/wt/race",
            branch: "feat/race",
            availability: "available",
            project_name: "ticketd",
            project_archived: false,
            in_use: false,
          },
        ];
      case "worktree_storage_measure":
        return [];
      case "worktree_storage_preview_removal":
        previews += 1;
        return {
          path: "/workspace/wt/race",
          branch: "feat/race",
          commit: "1234567",
          size_bytes: 512,
          clean: true,
          ignored_paths: [],
          related_chats: [],
          blocker: null,
          review: `review-${previews}`,
          running_terminals:
            previews === 1
              ? []
              : [
                  {
                    id: "term-late",
                    title: "vitest",
                    shell_name: "zsh",
                    owner: { kind: "ticket", id: "T-UB777" },
                  },
                ],
        };
      case "worktree_storage_remove":
        attempts += 1;
        return attempts === 1
          ? { kind: "review_again" }
          : { kind: "removed", branch: "feat/race" };
      case "attachment_upload_destination":
        return { kind: "local" };
      default:
        return undefined;
    }
  });

  render(<SettingsView selected="files" onRestore={async () => {}} />);
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Actions for feat/race" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Review removal…" }),
  );
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(
    await within(dialog).findByRole("button", { name: "Remove worktree" }),
  );
  expect(invoke).toHaveBeenLastCalledWith("worktree_storage_remove", {
    id,
    review: "review-1",
    acknowledgeIgnored: false,
    closeRunningTerminals: false,
  });
  await within(dialog).findByText(/The checkout changed/);
  fireEvent.click(within(dialog).getByRole("button", { name: "Review again" }));
  await within(dialog).findByText("1 terminal is running in this folder");
  expect(
    within(dialog).getByText("Removing the worktree closes vitest."),
  ).toBeTruthy();
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Remove worktree" }),
  );
  await screen.findByText("Removed feat/race. Branch kept.");
  expect(invoke).toHaveBeenLastCalledWith("worktree_storage_remove", {
    id,
    review: "review-2",
    acknowledgeIgnored: false,
    closeRunningTerminals: true,
  });
});

test("SettingsView highlights Computers and Stop syncing on this computer on connected Workspace sync", async () => {
  const clearTarget = vi.fn();
  const status = syncStatus();
  const renderWithTarget = (title: string, id: number) => (
    <SyncStatusContext.Provider
      value={{
        status,
        apply: () => {},
        refresh: () => Promise.reject(new Error("unused")),
        openSettings: () => {},
        openReview: () => {},
      }}
    >
      <SettingsStateContext.Provider
        value={{
          query: "",
          setQuery: () => {},
          openPage: () => {},
          needsSetup: {},
          refreshIndicators: () => {},
          target: { page: "workspace-sync", title, id },
          clearTarget,
        }}
      >
        <SettingsView selected="workspace-sync" onRestore={async () => {}} />
      </SettingsStateContext.Provider>
    </SyncStatusContext.Provider>
  );

  const view = render(renderWithTarget("Computers", 1));
  await waitFor(() =>
    expect(
      view.container
        .querySelector("[data-found]")
        ?.getAttribute("data-setting"),
    ).toBe("Computers"),
  );
  expect(clearTarget).toHaveBeenCalledTimes(1);

  view.rerender(renderWithTarget("Stop syncing on this computer", 2));
  await waitFor(() =>
    expect(
      view.container
        .querySelector("[data-found]")
        ?.getAttribute("data-setting"),
    ).toBe("Stop syncing on this computer"),
  );
  expect(view.container.querySelectorAll("[data-found]")).toHaveLength(1);
});
