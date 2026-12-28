// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { workspaceClient } from "@/lib/api/workspace";
import { syncApi, type SyncDevice } from "@/lib/sync-api";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SyncSettings } from "./SyncSettings";
import { SyncStatusProvider } from "./SyncStatusProvider";
import {
  notConnected,
  syncSettings,
  hostFailure,
  syncStatus,
  workspaceInfo,
} from "./sync-fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  syncApi: {
    status: vi.fn(),
    connect: vi.fn(),
    setupOptions: vi.fn(),
    uploadWorkspace: vi.fn(),
    reconnect: vi.fn(),
    downloadWorkspace: vi.fn(),
    syncNow: vi.fn(),
    recover: vi.fn(),
    disconnect: vi.fn(),
    openFolder: vi.fn(),
    settings: vi.fn(),
    setSettings: vi.fn(),
    devices: vi.fn(),
    flushOnExit: vi.fn(),
  },
}));
vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: { reveal: vi.fn(), info: vi.fn() },
}));
const api = vi.mocked(syncApi);

const hoursAgo = (hours: number) =>
  new Date(Date.now() - hours * 3_600_000).toISOString();
/** This computer and one other, as the device list reads. */
const computers = (): SyncDevice[] => [
  { id: "d1", name: "Laptop", code: "KQ", last_synced_at: null, this: true },
  {
    id: "d2",
    name: "Mac mini",
    code: "PZ",
    last_synced_at: hoursAgo(3),
    this: false,
  },
];

const choosing = () =>
  syncStatus({
    connection: "choosing",
    folder: null,
    state: "saved_locally",
    last_synced_at: null,
  });
const options = {
  local: { tickets: 17, documents: 2, attachments: 3 },
  existing: [
    {
      folder_id: "folder-1",
      folder_name: "ticketd · web-app",
      last_synced_by: "Studio desktop",
      last_synced_at: new Date(Date.now() - 2 * 3_600_000).toISOString(),
      counts: { tickets: 42, documents: 9, attachments: 12 },
    },
  ],
  reconnect: null,
};

function show(extra?: ReactNode, onReplaced = async () => {}) {
  return render(
    <TestReads>
      <SyncStatusProvider>
        <SyncSettings onReplaced={onReplaced} />
      </SyncStatusProvider>
      {extra}
    </TestReads>,
  );
}

beforeEach(() => {
  vi.mocked(workspaceClient.info).mockResolvedValue(workspaceInfo());
  api.settings.mockResolvedValue(syncSettings());
  api.devices.mockResolvedValue(computers());
  api.setupOptions.mockResolvedValue(options);
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test("while the status is read, the page shows the setup track and a row-shaped skeleton", async () => {
  api.status.mockReturnValue(new Promise(() => {}));
  const { container } = show();
  const track = screen.getByRole("list", { name: "Sync setup" });
  expect(within(track).getAllByRole("listitem")).toHaveLength(4);
  const map = container.querySelector(".sync-map")!;
  expect(map.nextElementSibling).toBe(track);
  expect(
    screen.getByRole("status", { name: "Reading Google Drive" }),
  ).toBeTruthy();
  expect(
    container.querySelectorAll('[data-slot="skeleton"]').length,
  ).toBeGreaterThanOrEqual(3);
  expect(screen.queryByRole("button")).toBeNull();
});

test("downloading an existing Workspace asks once before replacing this one", async () => {
  api.status.mockResolvedValue(choosing());
  api.downloadWorkspace.mockResolvedValue({
    ...syncStatus(),
    // As Windows reports it: with the prefix only the system uses.
    safety_backup: "\\\\?\\C:\\ticketd\\workspace.sqlite3.safety-1.sqlite3",
  });
  show();
  const download = await screen.findByRole("radio", {
    name: /Join “ticketd · web-app”/,
  });
  expect(download.textContent).toContain(
    "42 tickets and 9 Documents, last synced from Studio desktop 2 h ago.",
  );
  fireEvent.click(download);
  fireEvent.click(screen.getByRole("button", { name: "Join…" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Replace this Workspace?",
  });
  // The consequence comes first, the safety net in the note slot, and the
  // one way through is destructive, named for the result.
  const [consequence] = within(dialog).getAllByRole("note");
  expect(consequence?.textContent).toContain(
    "This replaces everything in the local Workspace",
  );
  expect(dialog.textContent).toContain("A safety backup is saved first.");
  expect(
    within(dialog)
      .getByRole("button", { name: "Replace Workspace" })
      .getAttribute("data-variant"),
  ).toBe("destructive");
  // Cancel holds focus, so Enter never replaces by accident.
  expect(document.activeElement?.textContent).toBe("Cancel");
  expect(dialog.textContent).toContain(
    "42 tickets, 9 Documents, 12 Attachments",
  );
  expect(dialog.textContent).toContain(
    "17 tickets, 2 Documents, 3 Attachments",
  );
  expect(api.downloadWorkspace).not.toHaveBeenCalled();
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Replace Workspace" }),
  );
  await waitFor(() =>
    expect(api.downloadWorkspace).toHaveBeenCalledWith("folder-1"),
  );
  expect(
    await screen.findByRole("list", { name: "Workspace sync" }),
  ).toBeTruthy();
  // Post-join notice is concise: keeps the reassurance and reveal button without a raw path block.
  const replaced = screen
    .getByText("This Workspace was replaced")
    .closest('[data-slot="alert"]') as HTMLElement;
  expect(replaced.textContent).toContain(
    "A safety backup of the Workspace this computer had before is kept.",
  );
  expect(replaced.textContent).not.toContain(
    "workspace.sqlite3.safety-1.sqlite3",
  );
  vi.mocked(workspaceClient.reveal).mockResolvedValue(undefined);
  fireEvent.click(within(replaced).getByRole("button", { name: /^Show in / }));
  expect(workspaceClient.reveal).toHaveBeenCalledWith(
    "C:\\ticketd\\workspace.sqlite3.safety-1.sqlite3",
  );
});

test("a download that skipped an unreadable Drive file says so on the replaced card", async () => {
  api.status.mockResolvedValue(choosing());
  api.downloadWorkspace.mockResolvedValue({
    ...syncStatus(),
    safety_backup: "C:\\ticketd\\workspace.sqlite3.safety-1.sqlite3",
  });
  const notice = {
    kind: "unreadable_file",
    timestamp: new Date().toISOString(),
    reason: "not a ticket",
  };
  vi.mocked(invoke).mockImplementation((command) =>
    Promise.resolve(
      command === "sync_notices"
        ? [
            { ...notice, id: "n1", path: "tickets/A.md", read: false },
            // Already read in the Inbox: not counted again.
            { ...notice, id: "n2", path: "tickets/B.md", read: true },
          ]
        : undefined,
    ),
  );
  show();
  fireEvent.click(
    await screen.findByRole("radio", { name: /Join “ticketd · web-app”/ }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Join…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Replace Workspace" }),
  );
  expect(
    await screen.findByText(
      "1 file in Drive could not be read and was skipped. See Inbox.",
    ),
  ).toBeTruthy();
});

test("a synced Workspace proves it works: this computer, sign-in, place and status on one rail", async () => {
  api.status.mockResolvedValue(syncStatus({ account: "sam.lee@gmail.com" }));
  api.openFolder.mockResolvedValue();
  show();
  const rail = await screen.findByRole("list", { name: "Workspace sync" });
  const stops = within(rail).getAllByRole("listitem");
  expect(stops).toHaveLength(4);
  expect(stops[0]?.getAttribute("data-setting")).toBe("Computers");
  expect(stops[1]?.getAttribute("data-setting")).toBe(
    "Stop syncing on this computer",
  );
  expect(stops[1]?.textContent).toContain("Google Drive");
  expect(stops[1]?.textContent).toContain("sam.lee@gmail.com");
  expect(stops[2]?.textContent).toContain("ticketd · web-app");
  expect(stops[2]?.textContent).toContain("Readable files, not encrypted.");
  expect(within(stops[3]!).getByRole("status").textContent).toContain(
    "In sync",
  );
  expect(within(stops[3]!).getByRole("status").textContent).toContain(
    "Checked a minute ago",
  );
  // Nothing is wrong, so nothing is asked.
  expect(screen.queryByRole("alert")).toBeNull();
  expect(
    within(rail).queryByRole("button", { name: /Retry|Sign in/ }),
  ).toBeNull();
  fireEvent.click(
    within(stops[2]!).getByRole("button", { name: "Open in Drive" }),
  );
  expect(api.openFolder).toHaveBeenCalled();
});

test("the page keeps its order: map, 4-stop rail, then Options", async () => {
  api.status.mockResolvedValue(syncStatus());
  const { container } = show();
  const rail = await screen.findByRole("list", { name: "Workspace sync" });
  const map = container.querySelector(".sync-map") as HTMLElement;
  const options = screen.getByRole("heading", { level: 2, name: "Options" });
  expect(
    map.compareDocumentPosition(rail) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    rail.compareDocumentPosition(options) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  // Check now lives on the rail, not duplicated inside Options.
  expect(screen.getAllByRole("button", { name: "Check now" })).toHaveLength(1);
});

test("this computer is on the rail with Rename…, and each other computer has its own line on the map", async () => {
  api.status.mockResolvedValue(syncStatus());
  const { container } = show();
  const rail = await screen.findByRole("list", { name: "Workspace sync" });
  const firstStop = within(rail).getAllByRole("listitem")[0]!;
  await waitFor(() =>
    expect(firstStop.textContent).toContain(
      "New tickets here are T-KQ1, T-KQ2…",
    ),
  );
  expect(firstStop.textContent).toContain("Laptop");
  expect(
    within(firstStop).getByRole("button", { name: "Rename…" }),
  ).toBeTruthy();

  const map = container.querySelector(".sync-map") as HTMLElement;
  expect(within(map).getByText("Laptop")).toBeTruthy();
  expect(within(map).getByText("This computer")).toBeTruthy();
  const others = await within(map).findByRole("list", {
    name: "Your other computers",
  });
  const rows = within(others).getAllByRole("listitem");
  expect(rows).toHaveLength(1);
  expect(rows[0]?.textContent).toContain("Mac mini");
  expect(rows[0]?.textContent).toContain("3 hours ago · T-PZ");
  // Only this computer can be renamed here.
  expect(within(others).queryByRole("button")).toBeNull();
});

test("more than three other computers show three with Show all N / Show fewer", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.devices.mockResolvedValue([
    { id: "d1", name: "Laptop", code: "KQ", last_synced_at: null, this: true },
    {
      id: "d2",
      name: "Mac mini",
      code: "PZ",
      last_synced_at: hoursAgo(1),
      this: false,
    },
    {
      id: "d3",
      name: "Studio Desktop",
      code: "AB",
      last_synced_at: null,
      this: false,
    },
    {
      id: "d4",
      name: "Travel Air",
      code: "CD",
      last_synced_at: hoursAgo(5),
      this: false,
    },
    {
      id: "d5",
      name: "Very Long Workstation Name That Spans Multiple Words For Stress Testing",
      code: "EF",
      last_synced_at: hoursAgo(8),
      this: false,
    },
  ]);
  show();
  const others = await screen.findByRole("list", {
    name: "Your other computers",
  });
  expect(within(others).getAllByRole("listitem")).toHaveLength(3);
  expect(others.textContent).toContain("No changes yet · T-AB");
  const toggle = screen.getByRole("button", { name: "Show all 4" });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(toggle);
  expect(within(others).getAllByRole("listitem")).toHaveLength(4);
  expect(others.textContent).toContain(
    "Very Long Workstation Name That Spans Multiple Words For Stress Testing",
  );
  const fewer = screen.getByRole("button", { name: "Show fewer" });
  expect(fewer.getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(fewer);
  expect(within(others).getAllByRole("listitem")).toHaveLength(3);
});

test("while settings are loading, this computer has a truthful label and Rename… stays disabled", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.settings.mockReturnValue(new Promise(() => {}));
  api.devices.mockResolvedValue([]);
  const { container } = show();
  const rail = await screen.findByRole("list", { name: "Workspace sync" });
  const firstStop = within(rail).getAllByRole("listitem")[0]!;
  expect(firstStop.textContent).toContain("This computer");
  expect(
    within(firstStop).getByRole<HTMLButtonElement>("button", {
      name: "Rename…",
    }).disabled,
  ).toBe(true);
  const map = container.querySelector(".sync-map") as HTMLElement;
  expect(within(map).getByText("Your other computers")).toBeTruthy();
  expect(await within(map).findByText("Join from Settings there")).toBeTruthy();
});

test("a device list that cannot be read still shows this computer", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.devices.mockRejectedValue(new Error("no list"));
  show();
  expect(
    await screen.findByText("New tickets here are T-KQ1, T-KQ2…"),
  ).toBeTruthy();
  expect(screen.queryByText("Mac mini")).toBeNull();
  expect(await screen.findByText("Couldn't read computers")).toBeTruthy();
  expect(screen.queryByText("Join from Settings there")).toBeNull();
});

async function openRenameDialog() {
  const button = await screen.findByRole<HTMLButtonElement>("button", {
    name: "Rename…",
  });
  await waitFor(() => expect(button.disabled).toBe(false));
  fireEvent.click(button);
  return screen.findByRole("dialog", { name: "Rename this computer" });
}

test("Rename… changes this computer's name on both the rail and the map", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.setSettings.mockResolvedValue(syncSettings({ desktop_name: "Studio" }));
  const { container } = show();
  const dialog = await openRenameDialog();
  const name = within(dialog).getByLabelText<HTMLInputElement>("Name");
  expect(name.value).toBe("Laptop");
  fireEvent.change(name, { target: { value: " Studio " } });
  api.devices.mockResolvedValue([
    { ...computers()[0]!, name: "Studio" },
    computers()[1]!,
  ]);
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
  await waitFor(() =>
    expect(api.setSettings).toHaveBeenCalledWith({
      desktop_name: "Studio",
      poll_interval_secs: 60,
      attachment_download: "automatic",
    }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  const rail = screen.getByRole("list", { name: "Workspace sync" });
  const map = container.querySelector(".sync-map") as HTMLElement;
  expect(await within(rail).findByText("Studio")).toBeTruthy();
  expect(await within(map).findByText("Studio")).toBeTruthy();
});

test("a name that is empty is refused in the dialog without saving", async () => {
  api.status.mockResolvedValue(syncStatus());
  show();
  const dialog = await openRenameDialog();
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "   " },
  });
  expect(dialog.textContent).toContain("Enter a name for this computer.");
  expect(
    (
      within(dialog).getByRole("button", {
        name: "Rename",
      }) as HTMLButtonElement
    ).disabled,
  ).toBe(true);
  expect(api.setSettings).not.toHaveBeenCalled();
});

test("a rename the host refuses keeps the dialog open and says why", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.setSettings.mockRejectedValue(
    hostFailure("use a shorter name for this desktop"),
  );
  show();
  const dialog = await openRenameDialog();
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Studio" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
  await within(dialog).findByRole("alert");
  expect(
    screen.getByRole("dialog", { name: "Rename this computer" }),
  ).toBeTruthy();
});

test("Check now syncs at once", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.syncNow.mockResolvedValue(syncStatus());
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Check now" }));
  await waitFor(() => expect(api.syncNow).toHaveBeenCalledTimes(1));
});

test("a check interval under 30 seconds is refused with its caption, without saving", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.setSettings.mockResolvedValue(syncSettings({ poll_interval_secs: 30 }));
  show();
  const interval = await screen.findByLabelText<HTMLInputElement>(
    "Check for changes every",
  );
  await waitFor(() => expect(interval.value).toBe("60"));
  fireEvent.change(interval, { target: { value: "29" } });
  fireEvent.blur(interval);
  expect((await screen.findByRole("alert")).textContent).toBe(
    "Enter 30 seconds or more.",
  );
  expect(api.setSettings).not.toHaveBeenCalled();
  fireEvent.change(interval, { target: { value: "30" } });
  fireEvent.blur(interval);
  await waitFor(() =>
    expect(api.setSettings).toHaveBeenCalledWith(
      expect.objectContaining({ poll_interval_secs: 30 }),
    ),
  );
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

test("a saved interval says Saved under its field, and a failed save keeps the draft with Retry", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.setSettings
    .mockRejectedValueOnce(hostFailure("disk busy"))
    .mockResolvedValueOnce(syncSettings({ poll_interval_secs: 90 }));
  show();
  const interval = await screen.findByLabelText<HTMLInputElement>(
    "Check for changes every",
  );
  await waitFor(() => expect(interval.value).toBe("60"));
  fireEvent.change(interval, { target: { value: "90" } });
  fireEvent.blur(interval);
  await waitFor(() =>
    expect(interval.closest(".sync-field")?.textContent).toContain("Not saved"),
  );
  expect(interval.value).toBe("90");
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(interval.closest(".sync-field")?.textContent).toContain("Saved"),
  );
});

test("files from other computers can download only when opened", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.setSettings.mockResolvedValue(
    syncSettings({ attachment_download: "on_open" }),
  );
  show();
  const group = await screen.findByRole("radiogroup", {
    name: "Files from your other computers",
  });
  const onOpen = within(group).getByRole("radio", {
    name: /Download when opened/,
  });
  await waitFor(() => expect(onOpen.hasAttribute("disabled")).toBe(false));
  fireEvent.click(onOpen);
  await waitFor(() => expect(onOpen.getAttribute("aria-checked")).toBe("true"));
  expect(api.setSettings).toHaveBeenCalledWith(
    expect.objectContaining({ attachment_download: "on_open" }),
  );
});

test("the options and the name were not touched by a save of the other", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.setSettings.mockResolvedValue(
    syncSettings({ attachment_download: "on_open" }),
  );
  show();
  const onOpen = await screen.findByRole("radio", {
    name: /Download when opened/,
  });
  await waitFor(() => expect(onOpen.hasAttribute("disabled")).toBe(false));
  fireEvent.click(onOpen);
  await waitFor(() => expect(api.setSettings).toHaveBeenCalled());
  expect(api.setSettings).toHaveBeenCalledWith({
    desktop_name: "Laptop",
    poll_interval_secs: 60,
    attachment_download: "on_open",
  });
});

test("Disconnect is the last row and confirms that nothing is deleted before stopping sync", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.disconnect.mockResolvedValue(notConnected());
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Disconnect…" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Disconnect this computer?",
  });
  expect(dialog.textContent).toContain("Nothing is deleted.");
  expect(dialog.textContent).toContain("This Workspace stays as it is");
  expect(dialog.textContent).toContain(
    "“ticketd · web-app” stays, for your other computers",
  );
  // Uploads sit inside the sync folder and are the person's own files.
  expect(dialog.textContent).toContain("Your Uploads folder stays as it is");
  expect(api.disconnect).not.toHaveBeenCalled();
  fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect" }));
  // Setup begins again, at its first step.
  expect(
    await screen.findByRole("radiogroup", { name: "Start or join" }),
  ).toBeTruthy();
});

test("cancelling Disconnect keeps this computer connected", async () => {
  api.status.mockResolvedValue(syncStatus());
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Disconnect…" }));
  fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(api.disconnect).not.toHaveBeenCalled();
});

const item = (id: string) => ({
  kind: "ticket" as const,
  id,
  reference: null,
  title: id,
});

test("an ended sign-in is the status stop: Signed out, what is kept, broken map link and one Sign in", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      state: "needs_attention",
      recovery: "authorization_expired",
      pending_uploads: [item("a"), item("b"), item("c")],
    }),
  );
  api.recover.mockResolvedValue(syncStatus());
  const { container } = show();
  const alert = await screen.findByRole("alert");
  const stop = alert.closest("li")!;
  expect(alert.textContent).toContain("Signed out");
  expect(alert.textContent).toContain(
    "Your Google sign-in ended. 3 changes are saved here and upload after you sign in.",
  );
  // The status never sits green beside a warning, and no second box repeats it.
  expect(screen.queryByText("In sync")).toBeNull();
  expect(screen.getAllByRole("alert")).toHaveLength(1);
  expect(stop.getAttribute("data-state")).toBe("attention");
  expect(
    container.querySelector(".sync-map .map-link")?.getAttribute("data-state"),
  ).toBe("broken");
  expect(within(stop).getAllByRole("button", { name: /Sign in/ })).toHaveLength(
    1,
  );
  fireEvent.click(within(stop).getByRole("button", { name: /Sign in/ }));
  expect(await screen.findByText("In sync")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(api.recover).toHaveBeenCalled();
});

test.each([
  [
    "folder_missing",
    "Folder missing",
    "“ticketd · web-app” was deleted or moved. Nothing was removed from this computer.",
    "Upload again",
  ],
  [
    "storage_full",
    "Storage full",
    "Google Drive is full. Your work is saved on this computer.",
    "Retry",
  ],
  [
    "offline",
    "Offline",
    "ticketd can't reach Google Drive. Your work is saved on this computer.",
    "Retry",
  ],
  [
    "rate_limited",
    "Slowed down",
    "Google Drive asked ticketd to slow down. Your work is saved on this computer.",
    "Retry",
  ],
] as const)(
  "%s is the status stop with one fix",
  async (recovery, label, description, action) => {
    api.status.mockResolvedValue(
      syncStatus({ state: "needs_attention", recovery }),
    );
    show();
    const alert = await screen.findByRole("alert");
    const stop = alert.closest("li")!;
    expect(alert.textContent).toContain(label + description);
    expect(
      within(stop)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual([action]);
    // Open in Drive stays reachable on the folder stop above.
    expect(screen.getByRole("button", { name: "Open in Drive" })).toBeTruthy();
    expect(screen.queryByText("In sync")).toBeNull();
  },
);

test.each([
  ["offline", "ticketd can't reach Google Drive.", "when you are back online"],
  [
    "rate_limited",
    "Google Drive asked ticketd to slow down.",
    "a little later",
  ],
] as const)(
  "a conflict retains the %s explanation and a secondary Retry",
  async (recovery, cause, when) => {
    const conflict = syncStatus({
      state: "needs_attention",
      recovery,
      needs_review: [item("conflict")],
      pending_total: 2,
    });
    api.status.mockResolvedValue(conflict);
    api.recover.mockResolvedValue({ ...conflict, recovery: null });
    show();
    const alert = await screen.findByRole("alert");
    const stop = alert.closest("li")!;
    expect(alert.textContent).toContain(
      `1 record changed on two computers. ${cause} 2 changes are saved here and upload ${when}.`,
    );
    expect(
      within(stop)
        .getByRole("button", { name: "Review" })
        .getAttribute("data-variant"),
    ).toBe("default");
    const retry = within(stop).getByRole("button", { name: "Retry" });
    expect(retry.getAttribute("data-variant")).toBe("outline");
    fireEvent.click(retry);
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(api.recover).toHaveBeenCalledTimes(1);
    expect(within(stop).getByRole("status").textContent).toContain(
      "Needs review",
    );
    expect(screen.getByRole("button", { name: "Review" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  },
);

test("a sync failure with no state of its own says what stopped it, with Retry", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      state: "needs_attention",
      recovery: "error",
      recovery_message: "storage: the storage answered nonsense",
    }),
  );
  api.recover.mockResolvedValue(syncStatus());
  show();
  const alert = await screen.findByRole("alert");
  const stop = alert.closest("li")!;
  expect(alert.textContent).toContain("Not syncing");
  expect(alert.textContent).toContain(
    "Your work is saved on this computer. The last sync stopped with: storage: the storage answered nonsense",
  );
  fireEvent.click(within(stop).getByRole("button", { name: "Retry" }));
  expect(await screen.findByText("In sync")).toBeTruthy();
  expect(api.recover).toHaveBeenCalled();
});

test("a fix that fails says so under the status stop", async () => {
  api.status.mockResolvedValue(
    syncStatus({ state: "needs_attention", recovery: "storage_full" }),
  );
  api.recover.mockRejectedValue(hostFailure("Google Drive did not answer"));
  show();
  const stop = (await screen.findByRole("alert")).closest("li")!;
  fireEvent.click(within(stop).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(api.recover).toHaveBeenCalled());
  // The storage-full alert is already there: wait for the rejection to render beside it.
  await waitFor(() => expect(screen.getAllByRole("alert")).toHaveLength(2));
  expect(screen.getAllByRole("alert")[1]?.textContent).toMatch(/sync/i);
});

test("records changed on two computers are reviewed from the status stop", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      state: "needs_attention",
      needs_review: [
        { kind: "ticket", id: "t1", reference: "T-KQ1", title: "Login" },
      ],
    }),
  );
  show();
  const rail = await screen.findByRole("list", { name: "Workspace sync" });
  const stop = within(rail).getAllByRole("listitem")[3]!;
  expect(stop.getAttribute("data-state")).toBe("attention");
  expect(stop.textContent).toContain("Needs review");
  expect(stop.textContent).toContain("1 record changed on two computers.");
  expect(within(stop).getByRole("button", { name: "Review" })).toBeTruthy();
});

test("a failed first download keeps the far link off and this computer empty", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      state: "needs_attention",
      recovery: "offline",
      first_sync: { direction: "download", done: 10, total: 100 },
    }),
  );
  const { container } = show();
  await screen.findByText("Offline");
  const links = container.querySelectorAll(".sync-map .map-link");
  expect(links[0]?.getAttribute("data-state")).toBe("broken");
  expect(links[1]?.getAttribute("data-state")).toBe("off");
  const firstScreen = container.querySelector(".sync-map .pic-screen");
  expect(firstScreen?.getAttribute("data-empty")).toBe("true");
});

test("a first sync that stopped shows why on the status row, with its fix and Disconnect", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      state: "needs_attention",
      recovery: "storage_full",
      first_sync: { direction: "upload", done: 3, total: 23 },
    }),
  );
  api.recover.mockResolvedValue(syncStatus());
  show();
  expect(await screen.findByText("Storage full")).toBeTruthy();
  expect(screen.queryByRole("progressbar")).toBeNull();
  expect(screen.getByRole("button", { name: "Disconnect…" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(api.recover).toHaveBeenCalled();
});

test("disconnecting a Workspace set up on this page starts the next setup at Start or join", async () => {
  api.status.mockResolvedValue(notConnected());
  // Nothing in the storage: choosing Start goes straight on to the first sync.
  api.setupOptions.mockResolvedValue({ ...options, existing: [] });
  api.connect.mockResolvedValue(choosing());
  api.uploadWorkspace.mockResolvedValue(syncStatus());
  api.disconnect.mockResolvedValue(notConnected());
  show();
  fireEvent.click(
    await screen.findByRole("radio", { name: /Start with this/ }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /Connect Google Drive/ }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Disconnect…" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Disconnect this computer?",
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect" }));
  // The earlier choice belongs to the setup that finished: ask again.
  expect(
    await screen.findByRole("radiogroup", { name: "Start or join" }),
  ).toBeTruthy();
});

test("downloading into a computer with no prior Workspace omits the safety backup card details", async () => {
  api.status.mockResolvedValue(choosing());
  api.downloadWorkspace.mockResolvedValue({
    ...syncStatus(),
    safety_backup: undefined,
  });
  show();
  fireEvent.click(
    await screen.findByRole("radio", { name: /Join “ticketd · web-app”/ }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Join…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Replace Workspace" }),
  );
  expect(await screen.findByText("This Workspace was replaced")).toBeTruthy();
  expect(screen.queryByText(/A safety backup of the Workspace/)).toBeNull();
  expect(screen.queryByRole("button", { name: /^Show in / })).toBeNull();
});

test("while other computers are loading on mount, the map says Checking instead of Join from Settings there", async () => {
  api.status.mockResolvedValue(syncStatus());
  let resolveDevices: (devices: SyncDevice[]) => void = () => {};
  api.devices.mockReturnValue(
    new Promise((resolve) => {
      resolveDevices = resolve;
    }),
  );
  const { container } = show();
  await screen.findByRole("list", { name: "Workspace sync" });
  const map = container.querySelector(".sync-map") as HTMLElement;
  expect(within(map).getByText("Checking…")).toBeTruthy();
  expect(within(map).queryByText("Join from Settings there")).toBeNull();

  resolveDevices([computers()[0]!]);
  expect(await within(map).findByText("Join from Settings there")).toBeTruthy();
  expect(within(map).queryByText("Checking…")).toBeNull();
});

test("disconnecting and connecting a different Workspace clears previous devices immediately", async () => {
  api.status.mockResolvedValue(syncStatus({ folder: { name: "Workspace A" } }));
  api.disconnect.mockResolvedValue(notConnected());
  api.connect.mockResolvedValue(choosing());
  api.setupOptions.mockResolvedValue({ ...options, existing: [] });
  api.uploadWorkspace.mockResolvedValue(
    syncStatus({
      folder: { name: "Workspace B" },
      last_synced_at: new Date().toISOString(),
    }),
  );
  const { container } = show();
  const map = container.querySelector(".sync-map") as HTMLElement;
  expect(await within(map).findByText("Mac mini")).toBeTruthy();

  // Disconnect Workspace A.
  fireEvent.click(screen.getByRole("button", { name: "Disconnect…" }));
  fireEvent.click(
    within(
      await screen.findByRole("dialog", { name: "Disconnect this computer?" }),
    ).getByRole("button", { name: "Disconnect" }),
  );
  await screen.findByRole("radiogroup", { name: "Start or join" });
  expect(within(map).queryByText("Mac mini")).toBeNull();

  // Connect Workspace B while its device list is still pending: old devices must not reappear.
  let resolveWorkspaceBDevices: (devices: SyncDevice[]) => void = () => {};
  api.devices.mockReturnValue(
    new Promise((resolve) => {
      resolveWorkspaceBDevices = resolve;
    }),
  );
  fireEvent.click(screen.getByRole("radio", { name: /Start with this/ }));
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /Connect Google Drive/ }),
  );
  await screen.findByRole("list", { name: "Workspace sync" });
  expect(within(map).queryByText("Mac mini")).toBeNull();
  expect(within(map).getByText("Checking…")).toBeTruthy();

  resolveWorkspaceBDevices([computers()[0]!]);
  expect(await within(map).findByText("Join from Settings there")).toBeTruthy();
  expect(within(map).queryByText("Mac mini")).toBeNull();
});

test("connected sync reads settings once and reports a settings read failure", async () => {
  api.status.mockResolvedValue(syncStatus());
  show();
  await screen.findByText("New tickets here are T-KQ1, T-KQ2…");
  expect(api.settings).toHaveBeenCalledTimes(1);
  cleanup();

  api.settings.mockRejectedValue(hostFailure("settings unreadable"));
  show();
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't read the sync settings");
});
