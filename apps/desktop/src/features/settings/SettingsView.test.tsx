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

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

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

test("Storage renders saved sizes while measurement is still pending", async () => {
  const item = { kind: "worktree", id: "57cbd258-751d-414b-b381-3ff3bf4311a3" };
  const snapshot = {
    rows: [
      {
        item,
        owner: "T-AX4 · Find the race",
        path: "/workspace/worktrees/first",
        branch: "ticketd/find-the-race",
        bytes: 4096,
        measured_at: "2027-01-01T00:00:00Z",
        last_file_edit: null,
        reclaimable_bytes: 1024,
        keep: false,
        cleanup_at: null,
        blocker: null,
      },
    ],
    bytes: 4096,
    reclaimable_bytes: 1024,
    unmeasured: 0,
  };
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "storage_snapshot") return Promise.resolve(snapshot);
    if (command === "storage_measure") return new Promise(() => {});
    return Promise.resolve({ kind: "local" });
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  expect(await screen.findByText("T-AX4 · Find the race")).toBeTruthy();
  expect(screen.getByLabelText("Used on this computer").textContent).toBe(
    "4.0 KB",
  );
  expect(screen.getByLabelText("Can be freed now").textContent).toBe("1.0 KB");
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Free up space…" })
      .disabled,
  ).toBe(false);
});

const checkoutItem = {
  kind: "worktree",
  id: "57cbd258-751d-414b-b381-3ff3bf4311a3",
};
const scratchItem = {
  kind: "chat_folder",
  id: "2c151da4-6ab4-4a43-8c8c-6ae5aadb7ece",
};

function storageTestRows() {
  return [
    {
      item: checkoutItem,
      owner: "T-AX4 · Find the race",
      path: "/workspace/worktrees/first",
      branch: "ticketd/find-the-race",
      bytes: 4096,
      measured_at: "2027-01-01T00:00:00Z",
      last_file_edit: "2027-01-01T00:00:00Z",
      reclaimable_bytes: 1024,
      keep: false,
      cleanup_at: null,
      blocker: "ignored_files",
    },
    {
      item: scratchItem,
      owner: "Short planning Chat",
      path: "/workspace/chats/second",
      branch: null,
      bytes: 1024,
      measured_at: "2027-01-01T00:00:00Z",
      last_file_edit: null,
      reclaimable_bytes: 1024,
      keep: false,
      cleanup_at: null,
      blocker: null,
    },
  ];
}

test("Storage reviews selected folders together and explains why one stayed", async () => {
  const activeItem = {
    kind: "worktree",
    id: "3ae0f40c-aa9c-4ca0-8178-5c6d20787ce7",
  };
  const activeRow = {
    item: activeItem,
    owner: "Report in progress",
    path: "/workspace/worktrees/active",
    branch: "ticketd/active",
    bytes: 128,
    measured_at: "2027-01-01T00:00:00Z",
    last_file_edit: null,
    reclaimable_bytes: 0,
    keep: false,
    cleanup_at: null,
    blocker: "active_use",
  };
  const rows = [...storageTestRows(), activeRow];
  let snapshot = { rows, bytes: 5248, reclaimable_bytes: 2048, unmeasured: 0 };
  const review = {
    depth: "everything",
    entries: [
      {
        item: checkoutItem,
        removal_depth: "build_files",
        bytes: 1024,
        removed_paths: ["build/"],
        kept_paths: [".env"],
        blocker: "ignored_files",
        fingerprint: "reviewed-build",
      },
      {
        item: scratchItem,
        removal_depth: "everything",
        bytes: 1024,
        removed_paths: [],
        kept_paths: [],
        blocker: null,
        fingerprint: "reviewed-scratch",
      },
      {
        item: activeItem,
        removal_depth: null,
        bytes: null,
        removed_paths: [],
        kept_paths: [],
        blocker: "active_use",
        fingerprint: null,
      },
    ],
  };
  vi.mocked(invoke).mockImplementation((command) => {
    switch (command) {
      case "storage_snapshot":
      case "storage_measure":
        return Promise.resolve(snapshot);
      case "storage_review":
        return Promise.resolve(review);
      case "storage_free":
        snapshot = {
          rows: [
            ...rows
              .slice(0, 1)
              .map((row) => ({ ...row, bytes: 3072, reclaimable_bytes: 0 })),
            activeRow,
          ],
          bytes: 3200,
          reclaimable_bytes: 0,
          unmeasured: 0,
        };
        return Promise.resolve({
          outcomes: [
            { kind: "freed", item: checkoutItem, bytes: 1024 },
            { kind: "freed", item: scratchItem, bytes: 1024 },
            { kind: "stayed", item: activeItem, blocker: "active_use" },
          ],
          snapshot,
        });
      default:
        return Promise.resolve({ kind: "local" });
    }
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const open = await screen.findByRole("button", { name: "Free up space…" });
  act(() => open.focus());
  fireEvent.click(open);
  const picker = await screen.findByRole("dialog", { name: "Free up space" });
  for (const check of within(picker).getAllByRole("checkbox"))
    fireEvent.click(check);
  fireEvent.click(
    within(picker).getByRole("button", { name: "Review selected" }),
  );
  const confirm = await screen.findByRole("dialog", {
    name: "Review folder removal",
  });
  expect(invoke).toHaveBeenCalledWith("storage_review", {
    items: [checkoutItem, scratchItem, activeItem],
    depth: "everything",
  });
  expect(within(confirm).getByText(".env")).toBeTruthy();
  expect(
    within(confirm).getByText(
      "Folder stays. Git cannot restore these ignored files.",
    ),
  ).toBeTruthy();
  expect(
    within(confirm).getByText("Build files will be removed."),
  ).toBeTruthy();
  expect(
    within(confirm).getByText("Chat folder will be removed."),
  ).toBeTruthy();
  await waitFor(() =>
    expect(document.activeElement).toBe(
      within(confirm).getByRole("button", { name: "Cancel" }),
    ),
  );
  fireEvent.click(
    within(confirm).getByRole("button", { name: "Free up space" }),
  );
  const result = await screen.findByRole("dialog", { name: "Storage updated" });
  expect(invoke).toHaveBeenCalledWith("storage_free", { review });
  expect(
    within(result).getByText(
      "Stayed. A Chat, Agent or Terminal is using this folder.",
    ),
  ).toBeTruthy();
  fireEvent.click(within(result).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(document.activeElement).toBe(open));
  expect(
    screen.queryByRole("rowheader", { name: /Short planning Chat/ }),
  ).toBeNull();
  expect(
    screen
      .getAllByRole("status")
      .some((status) => status.textContent === "2.0 KB freed."),
  ).toBe(true);
});

test("Storage opens folders and a row review can be canceled and refuses stale removal", async () => {
  const snapshot = {
    rows: storageTestRows(),
    bytes: 5120,
    reclaimable_bytes: 2048,
    unmeasured: 0,
  };
  vi.mocked(invoke).mockImplementation((command) => {
    switch (command) {
      case "storage_snapshot":
      case "storage_measure":
        return Promise.resolve(snapshot);
      case "storage_review":
        return Promise.resolve({
          depth: "build_files",
          entries: [
            {
              item: checkoutItem,
              removal_depth: "build_files",
              bytes: 1024,
              removed_paths: ["build/"],
              kept_paths: [".env"],
              blocker: null,
              fingerprint: "worktree-review",
            },
          ],
        });
      case "storage_free":
        return Promise.resolve({
          outcomes: [{ kind: "review_again", item: checkoutItem }],
          snapshot,
        });
      default:
        return Promise.resolve({ kind: "local" });
    }
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const rowActions = await screen.findByRole("button", {
    name: /^Actions for T-AX4/,
  });
  fireEvent.keyDown(rowActions, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Open folder" }));
  expect(invoke).toHaveBeenCalledWith("storage_open_folder", {
    item: checkoutItem,
  });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());

  async function buildReview() {
    fireEvent.keyDown(rowActions, { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Remove build files" }),
    );
    return screen.findByRole("dialog", { name: "Review build file removal" });
  }

  const first = await buildReview();
  await within(first).findByText("build/");
  fireEvent.click(within(first).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement).toBe(rowActions));
  expect(invoke).not.toHaveBeenCalledWith("storage_free", expect.anything());

  const next = await buildReview();
  fireEvent.click(
    await within(next).findByRole("button", { name: "Remove build files" }),
  );
  const result = await screen.findByRole("dialog", { name: "Storage updated" });
  expect(
    within(result).getByText("Stayed. The folder changed after review."),
  ).toBeTruthy();
  fireEvent.click(within(result).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(document.activeElement).toBe(rowActions));
});

test("Storage returns focus to Worktrees when the last folder is removed", async () => {
  let snapshot = {
    rows: storageTestRows().slice(1),
    bytes: 1024,
    reclaimable_bytes: 1024,
    unmeasured: 0,
  };
  vi.mocked(invoke).mockImplementation((command) => {
    switch (command) {
      case "storage_snapshot":
      case "storage_measure":
        return Promise.resolve(snapshot);
      case "storage_review":
        return Promise.resolve({
          depth: "everything",
          entries: [
            {
              item: scratchItem,
              removal_depth: "everything",
              bytes: 1024,
              removed_paths: [],
              kept_paths: [],
              blocker: null,
              fingerprint: "review-final-folder",
            },
          ],
        });
      case "storage_free":
        snapshot = { rows: [], bytes: 0, reclaimable_bytes: 0, unmeasured: 0 };
        return Promise.resolve({
          outcomes: [{ kind: "freed", item: scratchItem, bytes: 1024 }],
          snapshot,
        });
      default:
        return Promise.resolve({ kind: "local" });
    }
  });
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  const opener = await screen.findByRole("button", {
    name: "Actions for Short planning Chat",
  });
  fireEvent.keyDown(opener, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Remove" }));
  const review = await screen.findByRole("dialog", {
    name: "Review folder removal",
  });
  fireEvent.click(
    await within(review).findByRole("button", { name: "Remove folders" }),
  );
  expect(
    await screen.findByText("No worktrees or Chat folders yet."),
  ).toBeTruthy();
  const heading = screen.getByRole("heading", { name: "Worktrees" });
  await waitFor(() => expect(document.activeElement).toBe(heading));
});

test("Storage shows the cleanup day and Keep survives reopening Settings", async () => {
  const date = new Date(2027, 0, 8, 12).toISOString();
  const [storageRow] = storageTestRows();
  if (!storageRow) throw new Error("Expected a worktree row.");
  let row: { cleanup_at: string | null; blocker: null } & Omit<
    ReturnType<typeof storageTestRows>[number],
    "cleanup_at" | "blocker"
  > = { ...storageRow, cleanup_at: date, blocker: null };
  const snapshot = () => ({
    rows: [row],
    bytes: 4096,
    reclaimable_bytes: 4096,
    unmeasured: 0,
  });
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command === "storage_keep") {
      const { keep } = args as { keep: boolean };
      row = { ...row, keep, cleanup_at: keep ? null : date };
    }
    if (
      command === "storage_snapshot" ||
      command === "storage_measure" ||
      command === "storage_keep"
    ) {
      return Promise.resolve(snapshot());
    }
    return Promise.resolve({ kind: "local" });
  });
  const first = render(
    <SettingsView selected="files" onRestore={async () => {}} />,
  );
  expect(await screen.findByText("Goes on January 8")).toBeTruthy();
  const openActions = async () => {
    const opener = await screen.findByRole("button", {
      name: /^Actions for T-AX4/,
    });
    opener.focus();
    fireEvent.keyDown(opener, { key: "Enter" });
    return opener;
  };
  const opener = await openActions();
  fireEvent.click(await screen.findByRole("menuitem", { name: "Keep" }));
  expect(await screen.findByText("Kept")).toBeTruthy();
  await waitFor(() => expect(document.activeElement).toBe(opener));
  expect(invoke).toHaveBeenCalledWith("storage_keep", {
    id: checkoutItem.id,
    keep: true,
  });

  first.unmount();
  render(<SettingsView selected="files" onRestore={async () => {}} />);
  expect(await screen.findByText("Kept")).toBeTruthy();
  await openActions();
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Allow automatic cleanup" }),
  );
  expect(await screen.findByText("Goes on January 8")).toBeTruthy();
});
