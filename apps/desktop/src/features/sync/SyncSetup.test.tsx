// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { workspaceClient } from "@/lib/api/workspace";
import { s3Api } from "@/lib/s3-api";
import {
  syncApi,
  type SyncProvider,
  type SyncSetupOptions,
} from "@/lib/sync-api";
import { revealFailureDetails } from "@/test/failure-details";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SyncSettings } from "./SyncSettings";
import { SyncStatusProvider } from "./SyncStatusProvider";
import {
  hostFailure,
  notConnected,
  syncSettings,
  syncStatus,
  workspaceInfo,
} from "./sync-fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/lib/s3-api", async (original) => ({
  ...(await original<typeof import("@/lib/s3-api")>()),
  s3Api: {
    profiles: vi.fn(),
    identity: vi.fn(),
    signIn: vi.fn(),
    buckets: vi.fn(),
  },
}));
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  syncApi: {
    status: vi.fn(),
    connect: vi.fn(),
    connectS3: vi.fn(),
    setupOptions: vi.fn(),
    uploadWorkspace: vi.fn(),
    reconnect: vi.fn(),
    downloadWorkspace: vi.fn(),
    disconnect: vi.fn(),
    switchAccount: vi.fn(),
    settings: vi.fn(),
    devices: vi.fn(),
  },
}));
vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: { reveal: vi.fn(), info: vi.fn() },
}));
Element.prototype.scrollIntoView ??= () => {};
const api = vi.mocked(syncApi);
const info = vi.mocked(workspaceClient.info);
/** The api as shipped, over the mocked bridge. */
const real = (
  await vi.importActual<typeof import("@/lib/sync-api")>("@/lib/sync-api")
).syncApi;

const choosing = () =>
  syncStatus({
    connection: "choosing",
    folder: null,
    state: "saved_locally",
    last_synced_at: null,
  });
const holdsWorkspace: SyncSetupOptions = {
  // The split moment: tickets here, and a Workspace there.
  local: { tickets: 26, documents: 0, attachments: 0 },
  existing: [
    {
      folder_id: "folder-1",
      folder_name: "ticketd",
      last_synced_by: "Mac mini",
      last_synced_at: new Date(Date.now() - 30 * 3_600_000).toISOString(),
      counts: { tickets: 214, documents: 31, attachments: 0 },
    },
  ],
  reconnect: null,
};
const emptyStorage: SyncSetupOptions = {
  ...holdsWorkspace,
  existing: [],
};

function show(onReplaced = async () => {}, setupProvider?: SyncProvider) {
  return render(
    <TestReads>
      <SyncStatusProvider>
        <SyncSettings onReplaced={onReplaced} setupProvider={setupProvider} />
      </SyncStatusProvider>
    </TestReads>,
  );
}

const radio = (name: RegExp) => screen.findByRole("radio", { name });
/** Continue, once this computer has been read. */
async function next() {
  const button = await screen.findByRole("button", { name: "Continue" });
  await waitFor(() => expect(button.hasAttribute("disabled")).toBe(false));
  fireEvent.click(button);
}
const press = (name: string) =>
  fireEvent.click(screen.getByRole("button", { name }));

/** Steps 1 and 2 as a person takes them on the way to Google sign-in. */
async function signInThrough(choice?: RegExp) {
  if (choice) fireEvent.click(await radio(choice));
  await next();
  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Google Drive" }),
  );
}

beforeEach(() => {
  api.devices.mockResolvedValue([]);
  api.settings.mockResolvedValue(syncSettings());
  api.status.mockResolvedValue(notConnected());
  api.setupOptions.mockResolvedValue(holdsWorkspace);
  info.mockResolvedValue(workspaceInfo({ tickets: 26, documents: 0 }));
  vi.mocked(s3Api.profiles).mockResolvedValue({
    cli: { state: "ready" },
    profiles: ["work", "personal"],
  });
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test("step 1 shows the sync map and continuous rail, and starts with this Workspace when it holds tickets", async () => {
  const { container } = show();
  const start = await radio(/Start with this Workspace/);
  expect(start.getAttribute("aria-checked")).toBe("true");
  expect(
    start.closest('[data-slot="choice-tiles"]')?.getAttribute("data-variant"),
  ).toBe("default");
  const join = screen.getByRole("radio", {
    name: /Join from another computer/,
  });
  expect(join.getAttribute("aria-checked")).toBe("false");
  expect(join.textContent).toContain(
    "Replaces the 26 tickets on this computer",
  );
  // The map replaces the old With/Without sync comparison lists and follows Start vs Join.
  expect(screen.queryByRole("list", { name: "With sync" })).toBeNull();
  expect(screen.queryByRole("list", { name: "Without sync" })).toBeNull();
  const map = container.querySelector(".sync-map")!;
  expect(map).not.toBeNull();
  expect(within(map as HTMLElement).getByText("Your storage")).toBeTruthy();
  expect(within(map as HTMLElement).getByText("Drive or S3")).toBeTruthy();
  expect(within(map as HTMLElement).getByText("Join later")).toBeTruthy();
  expect(map.querySelector('[data-glyph="ArrowRight"]')).not.toBeNull();
  expect(map.querySelector('[data-glyph="ArrowLeft"]')).toBeNull();

  fireEvent.click(join);
  expect(map.querySelector('[data-glyph="ArrowLeft"]')).not.toBeNull();
  expect(within(map as HTMLElement).getByText("Already in sync")).toBeTruthy();

  expect(
    screen.getByText(
      "Two Workspaces can't be merged later, so join the one you already sync.",
    ),
  ).toBeTruthy();
  expect(
    screen.getByText("Nothing leaves this computer until you connect."),
  ).toBeTruthy();
  // The setup is only read: nothing is connected, and no storage is asked.
  expect(api.connect).not.toHaveBeenCalled();
  expect(api.setupOptions).not.toHaveBeenCalled();
});

test("a computer holding nothing joins by default, with nothing to replace", async () => {
  info.mockResolvedValue(workspaceInfo({ tickets: 0, documents: 0 }));
  show();
  const join = await radio(/Join from another computer/);
  expect(join.getAttribute("aria-checked")).toBe("true");
  expect(join.textContent).not.toContain("Replaces");
});

test("a Document alone counts as something this computer holds", async () => {
  info.mockResolvedValue(workspaceInfo({ tickets: 0, documents: 3 }));
  show();
  expect(
    (await radio(/Start with this Workspace/)).getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    screen.getByRole("radio", { name: /Join from another computer/ })
      .textContent,
  ).toContain("Replaces the 3 Documents on this computer");
});

test("step 1 falls back to starting, which replaces nothing, when this computer cannot be read", async () => {
  info.mockRejectedValue(hostFailure("unreadable"));
  show();
  expect(
    (await radio(/Start with this Workspace/)).getAttribute("aria-checked"),
  ).toBe("true");
});

test("Continue goes on to where it syncs, updates the map and rail, and Back or Change returns with the choice kept", async () => {
  const { container } = show();
  fireEvent.click(await radio(/Join from another computer/));
  await next();
  const where = await screen.findByRole("radiogroup", {
    name: "Where it syncs",
  });
  expect(where.getAttribute("data-variant")).toBe("default");
  expect(
    within(where)
      .getByRole("radio", { name: /Google Drive/ })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(screen.getByText("Sign in with your Google account.")).toBeTruthy();
  expect(screen.getByText("Use a profile from your AWS CLI.")).toBeTruthy();
  expect(screen.getByText("Use the same one on each computer.")).toBeTruthy();
  expect(
    screen.getByText("Files in your Drive are readable, not encrypted."),
  ).toBeTruthy();
  // Step 1 collapses to done with Change, and the map names the chosen storage.
  const rail = screen.getByRole("list", { name: "Sync setup" });
  const steps = within(rail).getAllByRole("listitem");
  expect(steps[0]?.getAttribute("data-state")).toBe("done");
  expect(steps[0]?.textContent).toContain("Join from another computer");
  expect(steps[0]?.textContent).toContain(", done");
  expect(steps[1]?.getAttribute("aria-current")).toBe("step");
  const map = container.querySelector(".sync-map") as HTMLElement;
  expect(within(map).getByText("Google Drive")).toBeTruthy();
  expect(within(map).getByText("Not connected yet")).toBeTruthy();

  fireEvent.click(within(where).getByRole("radio", { name: /^S3/ }));
  expect(within(map).getByText("S3")).toBeTruthy();

  press("Change");
  expect(
    (await radio(/Join from another computer/)).getAttribute("aria-checked"),
  ).toBe("true");
  await next();
  fireEvent.click(await radio(/Google Drive/));
  press("Back");
  expect(
    (await radio(/Join from another computer/)).getAttribute("aria-checked"),
  ).toBe("true");
});

test("the S3 setup shortcut preselects S3 after Start or join", async () => {
  show(undefined, "s3");
  expect(
    (await radio(/Start with this Workspace/)).getAttribute("aria-checked"),
  ).toBe("true");
  await next();
  expect((await radio(/^S3/)).getAttribute("aria-checked")).toBe("true");
  expect(vi.mocked(s3Api.profiles)).toHaveBeenCalled();
});

test("choosing S3 shows its rows with Back, and no AWS profile is read for Drive", async () => {
  show();
  await next();
  await screen.findByRole("radiogroup", { name: "Where it syncs" });
  expect(s3Api.profiles).not.toHaveBeenCalled();
  expect(screen.queryByRole("button", { name: "Connect S3" })).toBeNull();
  fireEvent.click(screen.getByRole("radio", { name: /S3/ }));
  expect(await screen.findByText("AWS profile")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Connect Google Drive" }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: "Connect S3" })).toBeTruthy();
  press("Back");
  expect(
    await screen.findByRole("radiogroup", { name: "Start or join" }),
  ).toBeTruthy();
});

test("a failed sign-in is reported and leaves step 2 as it was", async () => {
  api.connect.mockImplementation(real.connect);
  vi.mocked(invoke).mockRejectedValue(hostFailure("sign-in was cancelled"));
  show();
  await signInThrough();
  await revealFailureDetails();
  expect(screen.getByRole("alert").textContent).toContain(
    "sign-in was cancelled",
  );
  expect(
    screen
      .getByRole("button", { name: "Connect Google Drive" })
      .hasAttribute("disabled"),
  ).toBe(false);
});

test("waiting for the Google sign-in says so and holds the buttons", async () => {
  api.connect.mockImplementation(() => new Promise(() => {}));
  show();
  await signInThrough();
  expect((await screen.findByRole("status")).textContent).toBe(
    "Waiting for sign-in in your browser…",
  );
  expect(
    screen
      .getByRole("button", { name: "Connect Google Drive" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  expect(
    screen.getByRole("button", { name: "Back" }).getAttribute("aria-disabled"),
  ).toBe("true");
  const change = screen.getByRole<HTMLButtonElement>("button", {
    name: "Change",
  });
  expect(change.disabled).toBe(true);
  fireEvent.click(change);
  expect(
    screen.getByRole("radiogroup", { name: "Where it syncs" }),
  ).toBeTruthy();
});

test("a build without a Drive app configuration says so and holds back sign-in", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "drive_configuration"
      ? { configured: false, message: "This build does not include Drive." }
      : undefined,
  );
  show();
  await next();
  expect(
    await screen.findByText("Google Drive isn't set up on this computer"),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: "Connect Google Drive" })
      .hasAttribute("disabled"),
  ).toBe(true);
});

test("a sign-in that cannot start names the missing configuration, not an unconfirmed result", async () => {
  api.connect.mockImplementation(real.connect);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "drive_configuration")
      return { configured: true, message: "Ready" };
    throw {
      code: "drive_unconfigured",
      message:
        "This build does not include a valid Google Drive app configuration",
    };
  });
  show();
  await signInThrough();
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("no Google Drive app configuration");
  expect(alert.textContent).not.toContain("couldn't be confirmed");
  expect(within(alert).queryByRole("button", { name: "Retry" })).toBeNull();
});

test("the split moment: a Workspace in Drive is joined by default even when Start was chosen and tickets are here", async () => {
  api.connect.mockResolvedValue(choosing());
  show();
  await signInThrough(/Start with this Workspace/);

  const join = await radio(/Join “ticketd”/);
  expect(join.getAttribute("aria-checked")).toBe("true");
  expect(join.textContent).toContain(
    "214 tickets and 31 Documents, last synced from Mac mini yesterday.",
  );
  // Replacement warning is shown once beside Join, not repeated inside the Workspace tile.
  expect(join.textContent).not.toContain("Replaces the 26 tickets");
  const separate = screen.getByRole("radio", {
    name: /Start a separate Workspace/,
  });
  expect(separate.getAttribute("aria-checked")).toBe("false");
  expect(separate.textContent).toContain(
    "The Workspaces in your Drive stay separate. You can’t merge them later.",
  );
  expect(screen.getByText("Your Drive already has a Workspace")).toBeTruthy();
  expect(
    screen.getByText(
      "Join it so this computer and your others share one Workspace.",
    ),
  ).toBeTruthy();
  expect(
    screen.getByText(
      "Replaces the 26 tickets on this computer. Backed up first.",
    ),
  ).toBeTruthy();
  expect(screen.getByText("Signed in")).toBeTruthy();
  const rail = screen.getByRole("list", { name: "Sync setup" });
  const steps = within(rail).getAllByRole("listitem");
  expect(steps[1]?.getAttribute("data-state")).toBe("done");
  expect(steps[1]?.textContent).toContain("Google Drive");
  expect(steps[1]?.textContent).toContain("you@example.com");
  // Reading the storage changed nothing: the choice is still the person's.
  expect(api.uploadWorkspace).not.toHaveBeenCalled();
  expect(api.downloadWorkspace).not.toHaveBeenCalled();
  expect(api.reconnect).not.toHaveBeenCalled();
});

test("a download that replaces the Workspace asks once and reports any replacement warning during first sync", async () => {
  api.status.mockResolvedValue(choosing());
  api.downloadWorkspace.mockResolvedValue({
    ...syncStatus({
      first_sync: { direction: "download", done: 0, total: 245 },
    }),
    safety_backup: "/ticketd/workspace.sqlite3.safety-1.sqlite3",
    sync_warning: "The final Workspace directory sync failed.",
  });
  const onReplaced = vi.fn(async () => {});
  show(onReplaced);
  await radio(/Join “ticketd”/);
  press("Join…");
  const dialog = await screen.findByRole("dialog", {
    name: "Replace this Workspace?",
  });
  expect(dialog.textContent).toContain("Downloads “ticketd” from Drive.");
  const [consequence] = within(dialog).getAllByRole("note");
  expect(consequence?.textContent).toContain(
    "This replaces everything in the local Workspace",
  );
  expect(dialog.textContent).toContain("A safety backup is saved first.");
  expect(dialog.textContent).toContain(
    "214 tickets, 31 Documents, 0 Attachments",
  );
  expect(dialog.textContent).toContain(
    "26 tickets, 0 Documents, 0 Attachments",
  );
  expect(
    within(dialog)
      .getByRole("button", { name: "Replace Workspace" })
      .getAttribute("data-variant"),
  ).toBe("destructive");
  expect(api.downloadWorkspace).not.toHaveBeenCalled();
  expect(onReplaced).not.toHaveBeenCalled();
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Replace Workspace" }),
  );
  await waitFor(() => expect(onReplaced).toHaveBeenCalledTimes(1));
  expect(
    screen.getByText("The final save to disk could not be confirmed."),
  ).toBeTruthy();
  expect(
    screen.queryByText("The final Workspace directory sync failed."),
  ).toBeNull();
  expect(
    screen.getByText(
      "A safety backup of the Workspace this computer had before is kept.",
    ),
  ).toBeTruthy();
  expect(screen.queryByText("workspace.sqlite3.safety-1.sqlite3")).toBeNull();
  vi.mocked(workspaceClient.reveal).mockResolvedValue(undefined);
  fireEvent.click(screen.getByRole("button", { name: /^Show in / }));
  expect(workspaceClient.reveal).toHaveBeenCalledWith(
    "/ticketd/workspace.sqlite3.safety-1.sqlite3",
  );
  await revealFailureDetails();
  expect(
    screen.getByText("The final Workspace directory sync failed."),
  ).toBeTruthy();
  expect(api.downloadWorkspace).toHaveBeenCalledWith("folder-1");
  expect(api.uploadWorkspace).not.toHaveBeenCalled();
});

test("the S3 replacement names its identity and complete destination before any write", async () => {
  api.status.mockResolvedValue({
    ...choosing(),
    provider: "s3",
    account: "Mori Studio role",
    s3: {
      bucket: "mori-studio",
      prefix: "archive/",
      profile: "mori-studio",
      aws_cli_path: null,
    },
  });
  show();
  await radio(/Join “ticketd”/);
  press("Join…");
  const dialog = await screen.findByRole("dialog", {
    name: "Replace this Workspace?",
  });
  expect(dialog.textContent).toContain("s3://mori-studio/archive/folder-1");
  expect(dialog.textContent).toContain("Mori Studio role");
  expect(api.downloadWorkspace).not.toHaveBeenCalled();
});

test("a replacement that cannot load offers its safety backup and keeps the underlying error in Details", async () => {
  api.status.mockResolvedValue(choosing());
  api.downloadWorkspace.mockImplementation(real.downloadWorkspace);
  const safetyBackup = "/ticketd/workspace.sqlite3.safety-1.sqlite3";
  vi.mocked(invoke).mockRejectedValue({
    code: "installed_workspace_unavailable",
    index: null,
    message: `The replacement Workspace was installed. Accessing it failed (disk error). Safety backup at ${safetyBackup}.`,
    safety_backup: safetyBackup,
  });
  vi.mocked(workspaceClient.reveal).mockResolvedValue(undefined);
  const onReplaced = vi.fn(async () => {});
  show(onReplaced);

  await radio(/Join “ticketd”/);
  press("Join…");
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Replace Workspace",
    }),
  );

  const failure = await screen.findByRole("alert");
  expect(failure.textContent).toContain(
    "Couldn't load the replacement Workspace",
  );
  expect(failure.textContent).toContain(
    "This Workspace was replaced. Its safety backup is available.",
  );
  expect(failure.textContent).not.toContain("disk error");
  expect(failure.textContent).not.toContain(safetyBackup);
  fireEvent.click(
    within(failure).getByRole("button", { name: /Show in .*: safety backup/ }),
  );
  expect(workspaceClient.reveal).toHaveBeenCalledWith(safetyBackup);
  await revealFailureDetails(failure);
  expect(failure.textContent).toContain("disk error");
  expect(failure.textContent).toContain(safetyBackup);
  // The old Workspace is gone, so its view resets as after any replacement.
  expect(onReplaced).toHaveBeenCalledTimes(1);
});

test("a download that fails before installing leaves the Workspace view alone", async () => {
  api.status.mockResolvedValue(choosing());
  api.downloadWorkspace.mockImplementation(real.downloadWorkspace);
  vi.mocked(invoke).mockRejectedValue({
    code: "workspace_locked",
    index: null,
    message: "The Workspace is busy.",
  });
  const onReplaced = vi.fn(async () => {});
  show(onReplaced);

  await radio(/Join “ticketd”/);
  press("Join…");
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Replace Workspace",
    }),
  );

  await screen.findByRole("alert");
  expect(onReplaced).not.toHaveBeenCalled();
});

test("Start a separate Workspace is chosen on purpose and uploads this one without replacing it", async () => {
  api.status.mockResolvedValue(choosing());
  api.uploadWorkspace.mockResolvedValue(
    syncStatus({
      state: "upload_pending",
      first_sync: { direction: "upload", done: 2, total: 26 },
    }),
  );
  show();
  fireEvent.click(await radio(/Start a separate Workspace/));
  expect(
    screen.getByText("Files in your Drive are readable, not encrypted."),
  ).toBeTruthy();
  press("Start syncing");
  expect(await screen.findByText("Uploading 2 of 26 files")).toBeTruthy();
  expect(api.uploadWorkspace).toHaveBeenCalledTimes(1);
  expect(api.downloadWorkspace).not.toHaveBeenCalled();
});

test("a folder this computer synced before is offered first, and nothing is replaced", async () => {
  api.status.mockResolvedValue(choosing());
  api.setupOptions.mockResolvedValue({
    ...holdsWorkspace,
    reconnect: { id: "folder-1", name: "ticketd" },
  });
  api.reconnect.mockResolvedValue(syncStatus({ state: "upload_pending" }));
  show();
  const choices = await screen.findAllByRole("radio");
  expect(choices.map((choice) => choice.textContent.split("”")[0])).toEqual([
    "Reconnect to “ticketd",
    "Join “ticketd",
  ]);
  expect(choices[0]?.getAttribute("aria-checked")).toBe("true");
  expect(choices[0]?.textContent).toContain(
    "Changes made here and in Drive are merged, and nothing is replaced",
  );
  // Starting would land in the same folder, minus the merge.
  expect(screen.queryByRole("radio", { name: /separate/ })).toBeNull();
  press("Reconnect");
  expect(
    await screen.findByRole("list", { name: "Workspace sync" }),
  ).toBeTruthy();
  expect(api.reconnect).toHaveBeenCalled();
  expect(api.uploadWorkspace).not.toHaveBeenCalled();
  expect(api.downloadWorkspace).not.toHaveBeenCalled();
});

test("several Workspaces are each named, and the first is joined", async () => {
  api.status.mockResolvedValue(choosing());
  api.setupOptions.mockResolvedValue({
    ...holdsWorkspace,
    existing: [
      ...holdsWorkspace.existing,
      {
        folder_id: "folder-2",
        folder_name: "notes",
        last_synced_by: null,
        last_synced_at: null,
        counts: { tickets: 1, documents: 0, attachments: 0 },
      },
    ],
  });
  show();
  expect((await radio(/Join “ticketd”/)).getAttribute("aria-checked")).toBe(
    "true",
  );
  expect(
    screen.getByRole("radio", { name: /Join “notes”/ }).textContent,
  ).toContain("1 ticket and 0 Documents, last sync not recorded.");
  expect(screen.getByText("Your Drive already has Workspaces")).toBeTruthy();
  // However many Workspaces there are to join, the replacement warning appears once beside Join.
  expect(
    document.body.textContent?.split("Replaces the 26 tickets on this computer")
      .length,
  ).toBe(2);
});

test("joining into an empty local Workspace keeps the safety-copy footer note without a replacement count", async () => {
  api.status.mockResolvedValue(choosing());
  api.setupOptions.mockResolvedValue({
    ...holdsWorkspace,
    local: { tickets: 0, documents: 0, attachments: 0 },
  });
  show();
  await radio(/Join “ticketd”/);
  expect(
    screen.getByText(
      "A safety copy of this computer's Workspace is saved first.",
    ),
  ).toBeTruthy();
  expect(screen.queryByText(/Replaces/)).toBeNull();
});

test("with nothing in Drive, Start goes straight to the first sync", async () => {
  api.setupOptions.mockResolvedValue(emptyStorage);
  api.connect.mockResolvedValue(choosing());
  api.uploadWorkspace.mockResolvedValue(
    syncStatus({
      state: "upload_pending",
      first_sync: { direction: "upload", done: 0, total: 26 },
    }),
  );
  show();
  await signInThrough(/Start with this Workspace/);
  await waitFor(() => expect(api.uploadWorkspace).toHaveBeenCalledTimes(1));
  expect(await screen.findByText("Uploading 0 of 26 files")).toBeTruthy();
});

test("with nothing in Drive to join, Join waits for the person to start instead", async () => {
  api.setupOptions.mockResolvedValue(emptyStorage);
  api.connect.mockResolvedValue(choosing());
  show();
  await signInThrough(/Join from another computer/);
  expect(
    await screen.findByText("Your Drive has no Workspace yet"),
  ).toBeTruthy();
  expect(
    screen.queryByRole("radiogroup", { name: "This Workspace" }),
  ).toBeNull();
  expect(api.uploadWorkspace).not.toHaveBeenCalled();
  api.uploadWorkspace.mockResolvedValue(
    syncStatus({ first_sync: { direction: "upload", done: 0, total: 26 } }),
  );
  press("Start syncing");
  await waitFor(() => expect(api.uploadWorkspace).toHaveBeenCalledTimes(1));
});

test("Back at step 3 signs out of this account and returns to where it syncs", async () => {
  api.connect.mockResolvedValue(choosing());
  api.disconnect.mockResolvedValue(notConnected());
  show();
  await signInThrough();
  await radio(/Join “ticketd”/);
  press("Back");
  expect(
    await screen.findByRole("radiogroup", { name: "Where it syncs" }),
  ).toBeTruthy();
  expect(api.disconnect).toHaveBeenCalledTimes(1);
  expect(api.uploadWorkspace).not.toHaveBeenCalled();
});

test("another Google account is one switch for Files and sync, said before it starts, which deletes nothing", async () => {
  api.status.mockResolvedValue(choosing());
  api.switchAccount.mockResolvedValue(
    syncStatus({
      connection: "choosing",
      folder: null,
      account: "mira@example.com",
    }),
  );
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: "Use another account…" }),
  );
  const dialog = await screen.findByRole("dialog", {
    name: "Use another Google account?",
  });
  expect(dialog.textContent).toContain("you@example.com");
  expect(dialog.textContent).toContain("Files and Workspace sync");
  expect(dialog.textContent).toContain("Workspace sync");
  expect(dialog.textContent).toContain("New files");
  expect(dialog.textContent).toContain("Nothing is deleted");
  expect(api.switchAccount).not.toHaveBeenCalled();
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Use another account" }),
  );
  await waitFor(() => expect(api.switchAccount).toHaveBeenCalledTimes(1), {
    timeout: 5000,
  });
  // Signing in is the switch: nothing signs out first, and setup stays at step 3.
  expect(api.disconnect).not.toHaveBeenCalled();
});

test("another account's storage is read before its choices are offered, and the old account's are dropped", async () => {
  api.status.mockResolvedValue(choosing());
  let finish: (read: SyncSetupOptions) => void = () => {};
  api.setupOptions
    .mockResolvedValueOnce(holdsWorkspace)
    .mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
  api.switchAccount.mockResolvedValue(
    syncStatus({
      connection: "choosing",
      folder: null,
      account: "mira@example.com",
    }),
  );
  show();
  expect(await radio(/Join “ticketd”/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Use another account…" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Use another Google account?",
  });
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Use another account" }),
  );

  // Until the new account is read, nothing of the old one can be joined.
  expect(await screen.findByText(/mira@example.com/)).toBeTruthy();
  expect(screen.queryByRole("radio", { name: /Join “ticketd”/ })).toBeNull();
  const start = screen.getByRole("button", { name: "Start syncing" });
  expect(
    start.hasAttribute("disabled") || start.hasAttribute("aria-disabled"),
  ).toBe(true);

  finish({
    ...holdsWorkspace,
    existing: [
      {
        folder_id: "folder-9",
        folder_name: "mira-workspace",
        last_synced_by: null,
        last_synced_at: null,
        counts: { tickets: 3, documents: 1, attachments: 0 },
      },
    ],
  });
  const joined = await radio(/Join “mira-workspace”/);
  expect(joined.getAttribute("aria-checked")).toBe("true");
  expect(screen.queryByRole("radio", { name: /Join “ticketd”/ })).toBeNull();
});

test("the Replace dialog says the Uploads folder is never touched", async () => {
  api.status.mockResolvedValue(choosing());
  api.setupOptions.mockResolvedValue(holdsWorkspace);
  show();
  await radio(/Join “ticketd”/);
  press("Join…");
  const dialog = await screen.findByRole("dialog", {
    name: "Replace this Workspace?",
  });
  expect(dialog.textContent).toContain("Your Uploads folder is never touched");
});

test("a Drive that cannot be read says so, can be read again, and keeps the way out", async () => {
  api.status.mockResolvedValue(choosing());
  api.setupOptions
    .mockRejectedValueOnce(new Error("Drive did not answer"))
    .mockResolvedValueOnce(holdsWorkspace);
  show();
  await revealFailureDetails();
  expect(screen.getByRole("alert").textContent).toContain(
    "Drive did not answer",
  );
  // Nothing starts from a storage that could not be read.
  expect(
    screen
      .getByRole("button", { name: "Start syncing" })
      .hasAttribute("disabled"),
  ).toBe(true);
  expect(
    screen.getByRole("button", { name: "Use another account…" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await radio(/Join “ticketd”/)).toBeTruthy();
});

test("the first download names where it comes from, fills the map line inward, and has no way back", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      folder: { name: "ticketd" },
      state: "upload_pending",
      first_sync: { direction: "download", done: 120, total: 214 },
    }),
  );
  const { container } = show();
  expect(await screen.findByText("Downloading 120 of 214 files")).toBeTruthy();
  expect(
    screen.getByText("From “ticketd” in you@example.com’s Drive"),
  ).toBeTruthy();
  expect(
    screen.getByText(
      "What was here before is kept as a restore point in Backups & export.",
    ),
  ).toBeTruthy();
  expect(
    screen.getByRole("progressbar", { name: "First download" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
  const nearLink = container.querySelector(".sync-map > .map-link");
  expect(nearLink?.getAttribute("data-state")).toBe("in");
  expect(
    Number(nearLink?.getAttribute("style")?.match(/--moved:\s*([\d.]+)/)?.[1]),
  ).toBeCloseTo(120 / 214);
  expect(
    within(container.querySelector(".sync-map") as HTMLElement).getByText(
      "56%",
    ),
  ).toBeTruthy();
});

test("the first upload says where it goes and fills the map line outward", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      folder: { name: "ticketd" },
      state: "upload_pending",
      first_sync: { direction: "upload", done: 1, total: 4 },
    }),
  );
  const { container } = show();
  expect(await screen.findByText("Uploading 1 of 4 files")).toBeTruthy();
  expect(
    screen.getByText("To “ticketd” in you@example.com’s Drive"),
  ).toBeTruthy();
  const nearLink = container.querySelector(".sync-map > .map-link");
  expect(nearLink?.getAttribute("data-state")).toBe("out");
  expect(nearLink?.getAttribute("style")).toContain("--moved: 0.25");
  expect(
    within(container.querySelector(".sync-map") as HTMLElement).getByText(
      "25%",
    ),
  ).toBeTruthy();
});

test("a first download that has not counted its files yet says Preparing and never implies completion", async () => {
  api.status.mockResolvedValue(
    syncStatus({ first_sync: { direction: "download", done: 0, total: 0 } }),
  );
  const { container } = show();
  await waitFor(() =>
    expect(screen.getByRole("status").textContent).toBe("Preparing…"),
  );
  expect(screen.queryByText(/0 of 0/)).toBeNull();
  expect(screen.queryByText(/100%/)).toBeNull();
  const nearLink = container.querySelector(".sync-map > .map-link");
  expect(nearLink?.getAttribute("data-state")).toBe("in");
  expect(nearLink?.getAttribute("style")).toBeNull();
  expect(
    within(container.querySelector(".sync-map") as HTMLElement).getByText(
      "Preparing…",
    ),
  ).toBeTruthy();
});

test("recovery during first sync breaks the map link with the right badge instead of showing stalled progress", async () => {
  api.status.mockResolvedValue(
    syncStatus({
      state: "needs_attention",
      recovery: "offline",
      first_sync: { direction: "upload", done: 3, total: 10 },
    }),
  );
  const { container } = show();
  await screen.findByRole("alert");
  const map = container.querySelector(".sync-map") as HTMLElement;
  const nearLink = map.querySelector(".map-link");
  expect(nearLink?.getAttribute("data-state")).toBe("broken");
  expect(nearLink?.querySelector('[data-glyph="CloudOff"]')).not.toBeNull();
  expect(within(map).queryByText("30%")).toBeNull();
  expect(screen.queryByRole("progressbar")).toBeNull();
  cleanup();

  api.status.mockResolvedValue(
    syncStatus({
      state: "needs_attention",
      recovery: "storage_full",
      first_sync: { direction: "upload", done: 3, total: 10 },
    }),
  );
  const second = show();
  await screen.findByRole("alert");
  const secondLink = second.container.querySelector(".sync-map > .map-link");
  expect(secondLink?.getAttribute("data-state")).toBe("broken");
  expect(secondLink?.querySelector('[data-glyph="X"]')).not.toBeNull();
});

test("the sync map shows up to three other computers and toggles the rest with Show all", async () => {
  api.status.mockResolvedValue(syncStatus());
  api.devices.mockResolvedValue([
    { id: "d0", name: "Laptop", code: "KQ", last_synced_at: null, this: true },
    {
      id: "d1",
      name: "Mac mini",
      code: "AA",
      last_synced_at: null,
      this: false,
    },
    { id: "d2", name: "Studio", code: "BB", last_synced_at: null, this: false },
    {
      id: "d3",
      name: "Workstation",
      code: "CC",
      last_synced_at: null,
      this: false,
    },
    {
      id: "d4",
      name: "Travel Air",
      code: "DD",
      last_synced_at: null,
      this: false,
    },
  ]);
  show();
  const list = await screen.findByRole("list", {
    name: "Your other computers",
  });
  expect(within(list).getAllByRole("listitem")).toHaveLength(3);
  expect(within(list).queryByText("Travel Air")).toBeNull();
  const toggle = screen.getByRole("button", { name: "Show all 4" });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(toggle);
  expect(within(list).getAllByRole("listitem")).toHaveLength(4);
  expect(within(list).getByText("Travel Air")).toBeTruthy();
  const fewer = screen.getByRole("button", { name: "Show fewer" });
  expect(fewer.getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(fewer);
  expect(within(list).getAllByRole("listitem")).toHaveLength(3);
});

test("the continuous rail follows setup from step 1 through first sync, then hands off to connected", async () => {
  const currentStep = () =>
    screen
      .getByRole("list", { name: "Sync setup" })
      .querySelector('[aria-current="step"]');
  show();
  await screen.findByRole("radiogroup", { name: "Start or join" });
  expect(currentStep()?.textContent).toContain("Start or join");
  await next();
  await screen.findByRole("radiogroup", { name: "Where it syncs" });
  expect(currentStep()?.textContent).toContain("Where it syncs");
  cleanup();

  api.status.mockResolvedValue(choosing());
  show();
  await screen.findByRole("radiogroup", { name: "This Workspace" });
  expect(currentStep()?.textContent).toContain(
    "Your Drive already has a Workspace",
  );
  cleanup();

  api.status.mockResolvedValue(
    syncStatus({
      state: "upload_pending",
      first_sync: { direction: "upload", done: 1, total: 4 },
    }),
  );
  show();
  await screen.findByText("Uploading 1 of 4 files");
  expect(currentStep()?.textContent).toContain("Uploading 1 of 4 files");
  cleanup();

  api.status.mockResolvedValue(syncStatus());
  const { container } = show();
  await screen.findByRole("heading", { name: "Options" });
  expect(
    container
      .querySelector(".sync-map > .map-link")
      ?.getAttribute("data-state"),
  ).toBe("on");
});

test("while Connect S3 is pending the storage cannot be switched to Google Drive", async () => {
  vi.mocked(s3Api.identity).mockResolvedValue({
    state: "signed_in",
    identity: "arn:aws:sts::123456789012:assumed-role/Admin/mina",
  });
  vi.mocked(s3Api.buckets).mockResolvedValue(["team-ticketd"]);
  api.connectS3.mockImplementation(() => new Promise(() => {}));
  show();
  await next();
  fireEvent.click(await radio(/S3/));
  fireEvent.click(await screen.findByRole("combobox", { name: "AWS profile" }));
  fireEvent.click(await screen.findByRole("option", { name: "work" }));
  fireEvent.click(await screen.findByRole("combobox", { name: "Bucket" }));
  fireEvent.click(await screen.findByRole("option", { name: "team-ticketd" }));
  fireEvent.click(screen.getByRole("button", { name: "Connect S3" }));

  const drive = await radio(/Google Drive/);
  await waitFor(() => expect(drive.hasAttribute("disabled")).toBe(true));
  const change = screen.getByRole<HTMLButtonElement>("button", {
    name: "Change",
  });
  expect(change.disabled).toBe(true);
  fireEvent.click(change);
  fireEvent.click(drive);
  expect(screen.getByRole("button", { name: "Connect S3" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Connect Google Drive" }),
  ).toBeNull();
});

test("while Start syncing or Join is pending at step 3, Use another account or bucket stays disabled", async () => {
  api.status.mockResolvedValue(choosing());
  api.uploadWorkspace.mockImplementation(() => new Promise(() => {}));
  show();
  fireEvent.click(await radio(/Start a separate Workspace/));
  press("Start syncing");
  const switchAccount = screen.getByRole<HTMLButtonElement>("button", {
    name: "Use another account…",
  });
  await waitFor(() => expect(switchAccount.disabled).toBe(true));
  fireEvent.click(switchAccount);
  expect(screen.queryByRole("dialog")).toBeNull();
  cleanup();

  api.status.mockResolvedValue({
    ...choosing(),
    provider: "s3",
    account: "Mori Studio role",
    s3: {
      bucket: "mori-studio",
      prefix: "archive/",
      profile: "mori-studio",
      aws_cli_path: null,
    },
  });
  api.downloadWorkspace.mockImplementation(() => new Promise(() => {}));
  show();
  await radio(/Join “ticketd”/);
  press("Join…");
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Replace Workspace",
    }),
  );
  const switchBucket = screen.getByRole<HTMLButtonElement>("button", {
    name: "Use another bucket…",
  });
  await waitFor(() => expect(switchBucket.disabled).toBe(true));
  fireEvent.click(switchBucket);
  expect(screen.queryByRole("dialog")).toBeNull();
});
