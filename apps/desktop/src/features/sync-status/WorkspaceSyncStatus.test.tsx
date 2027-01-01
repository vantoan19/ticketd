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
import { SyncStatusProvider } from "@/features/sync/SyncStatusProvider";
import {
  hostFailure,
  notConnected,
  syncSettings,
  syncStatus,
} from "@/features/sync/sync-fixtures";
import { useSyncNavigation, useSyncStatus } from "@/features/sync/sync-status";
import { workspaceClient } from "@/lib/api/workspace";
import { s3Api } from "@/lib/s3-api";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { onSyncStatus, syncApi, type SyncStatus } from "@/lib/sync-api";
import { deferred } from "@/lib/workspace-reads/test-support";
import { SidebarSyncStatus } from "./SidebarSyncStatus";

vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  syncApi: {
    status: vi.fn(),
    syncNow: vi.fn(),
    recover: vi.fn(),
    settings: vi.fn(),
    devices: vi.fn(),
    openFolder: vi.fn(),
  },
  onSyncStatus: vi.fn(),
}));

const api = vi.mocked(syncApi);
const openSettings = vi.fn();
const openReview = vi.fn();
const openPage = vi.fn();
let sendStatus: (status: SyncStatus) => void = () => {};

beforeEach(() => {
  vi.spyOn(workspaceClient, "restorePoints").mockResolvedValue({
    points: [],
    total_bytes: 0,
  });
  api.settings.mockResolvedValue(
    syncSettings({ desktop_name: "This Mac", poll_interval_secs: 90 }),
  );
  api.devices.mockResolvedValue([
    {
      id: "first",
      this: true,
      name: "This Mac",
      code: "AB",
      last_synced_at: null,
    },
    {
      id: "second",
      this: false,
      name: "Mac mini",
      code: "CD",
      last_synced_at: null,
    },
  ]);
  api.openFolder.mockResolvedValue();
  vi.mocked(onSyncStatus).mockImplementation(async (handler) => {
    sendStatus = handler;
    return () => {};
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.resetAllMocks();
});

function Shell() {
  useSyncNavigation({ openSettings, openReview });
  return (
    <SettingsNavigation value={openPage}>
      <SidebarSyncStatus />
    </SettingsNavigation>
  );
}

async function mount(status: SyncStatus, headline: string) {
  api.status.mockResolvedValue(status);
  render(
    <SyncStatusProvider>
      <Shell />
    </SyncStatusProvider>,
    { wrapper: RestorePointsProvider },
  );
  return screen.findByRole("button", { name: `Sync status: ${headline}` });
}

async function details(trigger: HTMLElement, name: string) {
  fireEvent.click(trigger);
  const row = await screen.findByRole("button", { name });
  fireEvent.click(row, { detail: 1 });
  return within(await screen.findByRole("region", { name: `${name} details` }));
}

const change = {
  kind: "ticket" as const,
  id: "ticket-id",
  reference: "T-AB1",
  title: "A Workspace change",
};

test.each([
  ["Set up Google Drive…", "google_drive"],
  ["Use S3 instead", "s3"],
])("routes %s into the matching setup path", async (action, provider) => {
  const trigger = await mount(notConnected(), "Not syncing yet");
  const card = await details(trigger, "Google Drive");
  expect(card.getByText("Not set up")).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: action }));
  expect(openSettings).toHaveBeenCalledWith(provider);
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("shows Workspace facts, uploads from the row and opens the existing storage folder", async () => {
  const status = syncStatus();
  const trigger = await mount(status, "Everything is synced");
  expect(api.settings).not.toHaveBeenCalled();
  const card = await details(trigger, "Google Drive");
  expect(card.getByText("Synced · 1 min ago")).toBeTruthy();
  expect(card.getByText(status.account!)).toBeTruthy();
  expect(card.getByText(status.folder!.name)).toBeTruthy();
  expect(await card.findByText("This Mac, Mac mini")).toBeTruthy();
  expect(card.getByText("Every 90 s")).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: "Open in Google Drive" }));
  expect(api.openFolder).toHaveBeenCalledTimes(1);

  api.syncNow.mockResolvedValue({
    ...status,
    last_synced_at: new Date().toISOString(),
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Sync Google Drive now" }),
  );
  expect(await card.findByText("Synced · just now")).toBeTruthy();
  expect(api.syncNow).toHaveBeenCalledTimes(1);
});

test("runs a Workspace sync directly from its detail card", async () => {
  const status = syncStatus();
  api.syncNow.mockResolvedValue(status);
  const card = await details(
    await mount(status, "Everything is synced"),
    "Google Drive",
  );
  await act(async () => {
    fireEvent.click(card.getByRole("button", { name: "Sync now" }));
  });
  expect(api.syncNow).toHaveBeenCalledTimes(1);
  expect(card.getByRole("button", { name: "Sync now" })).toBeTruthy();
});

test("Review keeps Settings and the guarded Sync now action in reach", async () => {
  const status = syncStatus({
    state: "needs_attention",
    needs_review: [change],
  });
  const sync = deferred<SyncStatus>();
  api.syncNow.mockReturnValue(sync.promise);
  const card = await details(
    await mount(status, "1 thing needs you"),
    "Google Drive",
  );
  const settings = card.getByRole("button", { name: "Settings" });
  expect(settings.textContent).toBe("");
  const syncNow = card.getByRole("button", { name: "Sync now" });
  expect(syncNow.textContent).toBe("");
  await act(async () => {
    fireEvent.click(card.getByRole("button", { name: "Open in Google Drive" }));
  });
  expect(api.openFolder).toHaveBeenCalledTimes(1);

  fireEvent.click(syncNow);
  expect(syncNow.getAttribute("aria-busy")).toBe("true");
  expect(
    screen.queryByRole("button", { name: "Sync Google Drive now" }),
  ).toBeNull();
  fireEvent.click(syncNow);
  expect(api.syncNow).toHaveBeenCalledTimes(1);

  await act(async () => sync.resolve(status));
  expect(syncNow.getAttribute("aria-busy")).toBeNull();
  expect(
    screen.getByRole("button", { name: "Sync Google Drive now" }),
  ).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: "Review" }));
  expect(openReview).toHaveBeenCalledTimes(1);
});

test("only the latest folder-opening attempt can show its failure", async () => {
  const trigger = await mount(syncStatus(), "Everything is synced");
  const card = await details(trigger, "Google Drive");
  const openFolder = card.getByRole("button", { name: "Open in Google Drive" });
  const first = deferred<void>();
  api.openFolder.mockReturnValueOnce(first.promise).mockResolvedValueOnce();

  fireEvent.click(openFolder);
  fireEvent.click(openFolder);
  await act(async () => first.reject(hostFailure("Drive failed")));
  expect(card.queryByRole("alert")).toBeNull();

  api.openFolder.mockRejectedValueOnce(hostFailure("Drive failed"));
  fireEvent.click(openFolder);
  expect((await card.findByRole("alert")).textContent).toContain(
    "Couldn't open in google drive",
  );
});

test("folder-opening failures follow the current Workspace connection", async () => {
  const drive = syncStatus({ folder: { id: "drive-folder", name: "ticketd" } });
  const s3 = syncStatus({
    provider: "s3",
    account: "AWS account",
    folder: { id: "s3-folder", name: "ticketd" },
    s3: {
      bucket: "example",
      prefix: "sync/",
      profile: "work",
      aws_cli_path: null,
    },
  });
  vi.spyOn(s3Api, "folderLinks").mockResolvedValue({
    address: "s3://example/sync/ticketd/",
    console: true,
  });
  const trigger = await mount(drive, "Everything is synced");
  const card = await details(trigger, "Google Drive");
  api.openFolder.mockRejectedValueOnce(hostFailure("Drive failed"));
  fireEvent.click(card.getByRole("button", { name: "Open in Google Drive" }));
  expect(await card.findByRole("alert")).toBeTruthy();

  act(() => sendStatus(s3));
  const s3Card = within(screen.getByRole("region", { name: "S3 details" }));
  expect(s3Card.queryByRole("alert")).toBeNull();
  const opening = deferred<void>();
  api.openFolder.mockReturnValueOnce(opening.promise);
  fireEvent.click(
    await s3Card.findByRole("button", { name: "Open in AWS console" }),
  );
  act(() => sendStatus(notConnected()));
  act(() => sendStatus(s3));
  await act(async () => opening.reject(hostFailure("S3 failed")));
  expect(s3Card.queryByRole("alert")).toBeNull();
});

test("live status changes show definite first-sync progress and settle without polling", async () => {
  const status = syncStatus();
  const trigger = await mount(status, "Everything is synced");
  const card = await details(trigger, "Google Drive");
  api.status.mockClear();
  act(() =>
    sendStatus({
      ...status,
      syncing: true,
      state: "upload_pending",
      first_sync: { direction: "upload", done: 3, total: 8 },
      pending_total: 5,
      pending_uploads: [change],
    }),
  );
  expect(screen.getByRole("heading", { name: "Syncing…" })).toBeTruthy();
  expect(card.getByRole("progressbar").getAttribute("aria-valuenow")).toBe(
    "37",
  );
  expect(card.getByText("3 of 8 files")).toBeTruthy();
  expect(card.getByText("37%")).toBeTruthy();
  expect(card.getByText("T-AB1 A Workspace change")).toBeTruthy();
  act(() => sendStatus({ ...status, syncing: false }));
  expect(
    screen.getByRole("heading", { name: "Everything is synced" }),
  ).toBeTruthy();
  expect(card.queryByRole("progressbar")).toBeNull();
  expect(api.status).not.toHaveBeenCalled();
});

test("offline work is safe, and the row retries through Workspace recovery", async () => {
  const status = syncStatus({
    state: "saved_locally",
    recovery: "offline",
    pending_total: 3,
    pending_uploads: [change],
  });
  const trigger = await mount(status, "Offline");
  const card = await details(trigger, "Google Drive");
  expect(card.getByText("3 changes waiting to upload")).toBeTruthy();
  api.recover.mockRejectedValue(hostFailure("No connection"));
  fireEvent.click(
    screen.getByRole("button", { name: "Try Google Drive again" }),
  );
  expect(await card.findByRole("alert")).toBeTruthy();
  api.recover.mockResolvedValue(syncStatus());
  fireEvent.click(
    screen.getByRole("button", { name: "Try Google Drive again" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Everything is synced" }),
  ).toBeTruthy();
});

test("signed-out S3 disables refresh and keeps its sign-in action and progress", async () => {
  const trigger = await mount(
    syncStatus({
      provider: "s3",
      state: "needs_attention",
      recovery: "authorization_expired",
      pending_total: 3,
      pending_uploads: [change],
    }),
    "1 thing needs you",
  );
  const card = await details(trigger, "S3");
  // The count is said once, and the list of changes is left out.
  expect(card.getByText(/3 changes upload once you sign in/)).toBeTruthy();
  expect(card.queryByText("3 changes waiting to upload")).toBeNull();
  expect(card.queryByText("T-AB1 A Workspace change")).toBeNull();
  expect(
    screen.getByRole<HTMLButtonElement>("button", {
      name: "Sign in to sync S3",
    }).disabled,
  ).toBe(true);
  let finish: (status: SyncStatus) => void = () => {};
  api.recover.mockReturnValue(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  fireEvent.click(card.getByRole("button", { name: "Sign in" }));
  expect(
    card
      .getByRole("button", { name: "Waiting for sign-in…" })
      .getAttribute("aria-busy"),
  ).toBe("true");
  act(() => finish(syncStatus({ provider: "s3" })));
  expect(
    await screen.findByRole("heading", { name: "Everything is synced" }),
  ).toBeTruthy();
  expect(api.recover).toHaveBeenCalledTimes(1);
});

test.each([
  ["offline", "3 changes are saved here and upload when you are back online."],
  ["rate_limited", "3 changes are saved here and upload a little later."],
] as const)(
  "a conflict takes precedence over %s and Review opens the Inbox",
  async (recovery, explanation) => {
    const trigger = await mount(
      syncStatus({
        state: "needs_attention",
        needs_review: [change],
        recovery,
        pending_total: 3,
      }),
      "1 thing needs you",
    );
    const card = await details(trigger, "Google Drive");
    expect(card.getByText("A Workspace change")).toBeTruthy();
    const description = card.getByText(/^1 record changed on two computers\./);
    expect(description.textContent).toContain(explanation);
    expect(description.textContent?.match(/changes are saved/gi)).toHaveLength(
      1,
    );
    expect(card.queryByRole("button", { name: "Sync now" })).toBeNull();
    fireEvent.click(card.getByRole("button", { name: "Review" }));
    expect(openReview).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();
  },
);

test("links to Workspace sync and ticket source Settings", async () => {
  const trigger = await mount(syncStatus(), "Everything is synced");
  fireEvent.click(trigger);
  fireEvent.click(screen.getByRole("button", { name: "Sync settings" }));
  expect(openSettings).toHaveBeenCalledTimes(1);
  fireEvent.click(trigger);
  fireEvent.click(screen.getByRole("button", { name: "Manage connections" }));
  expect(openPage).toHaveBeenCalledWith("ticket-sources");
});

test("an identical status event preserves subscribers' rendered value", async () => {
  const status = syncStatus();
  api.status.mockResolvedValue(structuredClone(status));
  const renderCount = vi.fn();
  function Reader() {
    renderCount();
    return <span>{useSyncStatus().status?.state}</span>;
  }
  render(
    <SyncStatusProvider>
      <Reader />
    </SyncStatusProvider>,
  );
  await screen.findByText("uploaded");
  const before = renderCount.mock.calls.length;
  act(() => sendStatus(structuredClone(status)));
  await waitFor(() => expect(renderCount).toHaveBeenCalledTimes(before));
});

test("a rate-limited Workspace uses the same neutral state in the footer and the card", async () => {
  const status = syncStatus({ recovery: "rate_limited" });
  const trigger = await mount(status, "Slowed down");
  expect(trigger.querySelector("[data-tone=neutral]")).not.toBeNull();
  const card = await details(trigger, "Google Drive");
  expect(card.getByText(/^Slowed down/)).toBeTruthy();

  act(() =>
    sendStatus({ ...status, pending_uploads: [change], pending_total: 1 }),
  );
  expect(screen.getByRole("heading", { name: "Changes waiting" })).toBeTruthy();

  act(() => sendStatus({ ...status, syncing: true }));
  expect(screen.getByRole("heading", { name: "Syncing…" })).toBeTruthy();
});

test("pending uploads show an attachment's name and the Agent guide label", async () => {
  const trigger = await mount(
    syncStatus({
      pending_total: 2,
      pending_uploads: [
        {
          kind: "attachment",
          id: "attachment",
          reference: null,
          title: "release-notes.pdf",
        },
        {
          kind: "workspace_instructions",
          id: "workspace-instructions",
          reference: null,
          title: "Workflow guide",
        },
      ],
    }),
    "Changes waiting",
  );
  const card = await details(trigger, "Google Drive");
  expect(card.getByText("release-notes.pdf")).toBeTruthy();
  expect(card.getAllByText("Agent guide")).toHaveLength(2);
});

test("ordinary upload progress stays tied to the current pass as more changes are queued", async () => {
  const status = syncStatus();
  const trigger = await mount(status, "Everything is synced");
  const card = await details(trigger, "Google Drive");
  const liveProgress = card.getByRole("status");
  expect(liveProgress.getAttribute("aria-live")).toBe("polite");
  expect(liveProgress.textContent).toBe("");
  const upload = {
    ...status,
    syncing: true,
    state: "upload_pending" as const,
    upload_progress: { done: 3, total: 8 },
    pending_uploads: [
      change,
      {
        kind: "attachment" as const,
        id: "sized-file",
        reference: null,
        title: "popup-states.png",
        size_bytes: 2_202_010,
      },
      {
        kind: "attachment" as const,
        id: "legacy-file",
        reference: null,
        title: "legacy.png",
      },
    ],
    pending_total: 21,
  };
  act(() => sendStatus(upload));
  expect(
    screen.getByRole("button", {
      name: "Google Drive",
      description: "3 of 8",
    }),
  ).toBeTruthy();
  expect(card.getByText("Uploading · saved on this computer")).toBeTruthy();
  expect(card.getByText("3 of 8 changes")).toBeTruthy();
  expect(card.getByText("Up next")).toBeTruthy();
  expect(card.getByText("popup-states.png")).toBeTruthy();
  expect(card.getByText("2.1 MB")).toBeTruthy();
  expect(card.getByText("Attachment")).toBeTruthy();
  expect(card.getByRole("button", { name: "Settings" })).toBeTruthy();
  expect(
    card.queryByRole("button", { name: "Open in Google Drive" }),
  ).toBeNull();
  expect(card.getByText("37%")).toBeTruthy();
  expect(
    card.getByRole("progressbar", { name: "Processing Workspace uploads" }),
  ).toBeTruthy();
  expect(card.getByText("T-AB1 A Workspace change")).toBeTruthy();

  const settings = card.getByRole("button", { name: "Settings" });
  act(() => settings.focus());
  expect(liveProgress.textContent).toBe("Uploading 3 of 8 changes");
  act(() => sendStatus({ ...upload, upload_progress: { done: 4, total: 8 } }));
  expect(card.getByRole("status")).toBe(liveProgress);
  expect(liveProgress.textContent).toBe("Uploading 4 of 8 changes");
  expect(document.activeElement).toBe(settings);

  act(() => sendStatus({ ...upload, upload_progress: null }));
  expect(card.queryByRole("progressbar")).toBeNull();
  expect(liveProgress.textContent).toBe("");
});
