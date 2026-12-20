import { revealFailureDetails } from "@/test/failure-details";
// @vitest-environment jsdom
import { IDBFactory } from "fake-indexeddb";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeEach, afterEach, expect, test, vi } from "vitest";
import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { AttachmentPicker } from "./AttachmentPicker";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage = () => {};
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
beforeEach(() => {
  vi.stubGlobal("indexedDB", new IDBFactory());
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});
const file = (name: string) => ({
  id: name,
  display_name: name,
  original_filename: name,
  size_bytes: 7,
  kind: "local_snapshot",
  locator: `${name}/bytes/${name}`,
});

test("new captures use the current workspace preference while recovered retries keep their original destination", async () => {
  const drive = {
    kind: "google_drive",
    destination: {
      connection_id: "account",
      folder_id: "folder",
      resource_key: null,
    },
    folder_name: "Team uploads",
  };
  let preference: unknown = drive;
  const bindings = new Map<string, unknown>();
  vi.mocked(open).mockResolvedValue(["C:/trace.log"]);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "defaults-workspace";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "attachment_upload_destination") return preference;
    if (command === "begin_attachment_upload") {
      const { requestId, explicit } = args as {
        requestId: string;
        explicit: unknown;
      };
      const selected = bindings.get(requestId) ?? explicit ?? preference;
      bindings.set(requestId, selected);
      return selected;
    }
    if (command === "upload_drive_file")
      throw new Error("Offline; retry Drive");
    if (command === "import_attachment") return file("trace.log");
    return null;
  });
  const view = render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={async () => {}} />,
  );
  await screen.findByText("Uploads go to Google Drive · Team uploads");
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const row = await screen.findByRole("listitem", { name: "trace.log" });
  await revealFailureDetails(row);
  await within(row).findByText(/Offline/);
  const original = vi
    .mocked(invoke)
    .mock.calls.find(([command]) => command === "upload_drive_file")?.[1];
  view.unmount();
  preference = { kind: "local" };
  render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={async () => {}} />,
  );
  await screen.findByText("Uploads stay on this computer");
  const recovered = await screen.findByRole("listitem", { name: "trace.log" });
  fireEvent.click(within(recovered).getByRole("button", { name: "Retry" }));
  await revealFailureDetails(recovered);
  await within(recovered).findByText(/Offline/);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(
        ([command]) => command === "upload_drive_file",
      )[1]?.[1],
  ).toMatchObject({
    requestId: (original as { requestId: string }).requestId,
    destination: drive.destination,
  });
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "import_attachment"),
  ).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  await waitFor(() =>
    expect(
      vi
        .mocked(invoke)
        .mock.calls.some(([command]) => command === "import_attachment"),
    ).toBe(true),
  );
});

test("a late initial preference read cannot overwrite the destination captured for a new selection", async () => {
  const drive = {
    kind: "google_drive",
    destination: {
      connection_id: "account",
      folder_id: "folder",
      resource_key: null,
    },
    folder_name: "Team files",
  };
  let firstRead = true;
  let finishOldRead: (value: unknown) => void = () => {};
  vi.mocked(open).mockResolvedValue(["C:/trace.log"]);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "late-preference";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "attachment_upload_destination") {
      if (firstRead) {
        firstRead = false;
        return new Promise((resolve) => {
          finishOldRead = resolve;
        });
      }
      return drive;
    }
    if (command === "begin_attachment_upload") return drive;
    if (command === "upload_drive_file") throw new Error("Drive is offline");
    return null;
  });
  render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={async () => {}} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const row = await screen.findByRole("listitem", { name: "trace.log" });
  await revealFailureDetails(row);
  await within(row).findByText(/Drive is offline/);
  await act(async () => {
    finishOldRead({ kind: "local" });
  });
  expect(
    screen.getByText("Uploads go to Google Drive · Team files"),
  ).toBeTruthy();
});

test("failed destination bindings keep the batch choice through a later preference change", async () => {
  const drive = {
    kind: "google_drive",
    destination: {
      connection_id: "account",
      folder_id: "folder",
      resource_key: null,
    },
    folder_name: "Team files",
  };
  let bindingFailed = true;
  let preference: unknown = drive;
  vi.mocked(open).mockResolvedValue(["C:/trace.log", "C:/queued.log"]);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "binding-retry";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "attachment_upload_destination") return preference;
    if (command === "begin_attachment_upload") {
      if (bindingFailed) throw new Error("Workspace is temporarily read-only");
      return (args as { explicit?: unknown })?.explicit ?? preference;
    }
    if (command === "upload_drive_file") throw new Error("Drive is offline");
    return null;
  });
  render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={async () => {}} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const row = await screen.findByRole("listitem", { name: "trace.log" });
  await revealFailureDetails(row);
  await within(row).findByText(/temporarily read-only/);
  const queued = await screen.findByRole("listitem", { name: "queued.log" });
  await revealFailureDetails(queued);
  await within(queued).findByText(/temporarily read-only/);
  bindingFailed = false;
  preference = { kind: "local" };
  fireEvent.click(within(row).getByRole("button", { name: "Retry" }));
  await revealFailureDetails(row);
  await within(row).findByText(/Drive is offline/);
  fireEvent.click(within(queued).getByRole("button", { name: "Retry" }));
  await revealFailureDetails(queued);
  await within(queued).findByText(/Drive is offline/);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "import_attachment"),
  ).toBe(false);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "begin_attachment_upload"),
  ).toHaveLength(4);
});

test("a failed destination binding keeps the original capture available after remount", async () => {
  vi.mocked(open).mockResolvedValue(["C:/retry.txt"]);
  let failBinding = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "binding-recovery";
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "begin_attachment_upload") {
      if (failBinding) {
        failBinding = false;
        throw new Error("Workspace is temporarily read-only");
      }
      return (args as { explicit?: unknown }).explicit ?? { kind: "local" };
    }
    if (command === "import_attachment") return file("retry.txt");
    return null;
  });
  const picked = vi.fn().mockResolvedValue(undefined);
  const first = render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={picked} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const failed = await screen.findByRole("listitem", { name: "retry.txt" });
  await revealFailureDetails(failed);
  await within(failed).findByText(/temporarily read-only/);
  const original = vi
    .mocked(invoke)
    .mock.calls.find(
      ([command]) => command === "begin_attachment_upload",
    )?.[1] as { requestId: string };
  first.unmount();

  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  const recovered = await screen.findByRole("listitem", { name: "retry.txt" });
  fireEvent.click(within(recovered).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(picked).toHaveBeenCalledTimes(1));

  const bindings = vi
    .mocked(invoke)
    .mock.calls.filter(([command]) => command === "begin_attachment_upload")
    .map(([, args]) => (args as { requestId: string }).requestId);
  expect(bindings).toEqual([original.requestId, original.requestId]);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.find(([command]) => command === "import_attachment")?.[1],
  ).toMatchObject({ requestId: original.requestId, source: "C:/retry.txt" });
});

test("a purged upload replay stays unavailable instead of reporting stored or attaching", async () => {
  vi.mocked(open).mockResolvedValue(["C:/trace.log"]);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (
      command === "attachment_upload_destination" ||
      command === "begin_attachment_upload"
    )
      return { kind: "local" };
    if (command === "attachment_workspace_id") return "purged-replay";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "import_attachment" || command === "inspect_attachment")
      return { ...file("trace.log"), quarantined: true, purge_state: "purged" };
    throw new Error(`Unexpected ${command}`);
  });
  const picked = vi.fn().mockResolvedValue(undefined);
  render(
    <AttachmentPicker
      purpose="store"
      open
      onOpenChange={() => {}}
      onPick={picked}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const row = await screen.findByRole("listitem", { name: "trace.log" });
  await revealFailureDetails(row);
  expect(within(row).getByText(/deleted permanently/)).toBeTruthy();
  expect(picked).not.toHaveBeenCalled();
  expect(within(row).queryByText("Stored")).toBeNull();
  expect(within(row).queryByText(/snapshot remains available/i)).toBeNull();
});

test("retry refreshes a cached completed upload after permanent purge", async () => {
  let purged = false;
  vi.mocked(open).mockResolvedValue(["C:/trace.log"]);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (
      command === "attachment_upload_destination" ||
      command === "begin_attachment_upload"
    )
      return { kind: "local" };
    if (command === "attachment_workspace_id") return "cached-purged-replay";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "import_attachment" || command === "inspect_attachment")
      return {
        ...file("trace.log"),
        purge_state: purged ? "purged" : "retained",
      };
    throw new Error(`Unexpected ${command}`);
  });
  const picked = vi.fn().mockRejectedValue(new Error("Insertion failed"));
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const row = await screen.findByRole("listitem", { name: "trace.log" });
  await revealFailureDetails(row);
  await within(row).findByText(/Insertion failed/);
  purged = true;
  fireEvent.click(within(row).getByRole("button", { name: "Retry" }));
  await revealFailureDetails(row);
  expect(within(row).getByText(/deleted permanently/)).toBeTruthy();
  expect(picked).toHaveBeenCalledTimes(1);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "import_attachment"),
  ).toHaveLength(1);
});

test("a cached Drive upload receipt cannot promise library availability after record removal", async () => {
  let removed = false;
  const destination = {
    connection_id: "connection",
    folder_id: "folder",
    resource_key: null,
  };
  vi.mocked(open).mockResolvedValue(["C:/trace.log"]);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return { kind: "google_drive", destination, folder_name: "Diagnostics" };
    if (command === "attachment_workspace_id") return "removed-drive-replay";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "drive_configuration")
      return { configured: true, message: "Ready" };
    if (command === "select_drive_upload_folder")
      return {
        destination,
        folder: { id: "folder", name: "Diagnostics", can_add_children: true },
      };
    if (command === "inspect_attachment" && removed)
      throw new Error(
        "No longer registered in ticketd. The file remains in Drive; choose it again to re-add it.",
      );
    if (command === "upload_drive_file" || command === "inspect_attachment")
      return {
        ...file("trace.log"),
        kind: "external_reference",
        locator: "drive:connection:reserved",
      };
    return null;
  });
  const picked = vi.fn().mockRejectedValue(new Error("Insertion failed"));
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  fireEvent.click(screen.getByRole("button", { name: "Choose Drive folder" }));
  await screen.findByText(/Uploads go to Google Drive/);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const row = await screen.findByRole("listitem", { name: "trace.log" });
  await revealFailureDetails(row);
  await within(row).findByText(/Insertion failed/);
  removed = true;
  fireEvent.click(within(row).getByRole("button", { name: "Retry" }));
  await revealFailureDetails(row);
  expect(within(row).getByText(/No longer registered/)).toBeTruthy();
  expect(picked).toHaveBeenCalledTimes(1);
  expect(
    within(row).queryByText(/remains in Drive and Existing files/i),
  ).toBeNull();
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([name]) => name === "upload_drive_file"),
  ).toHaveLength(1);
});

test("Drive failures retain their folder and operation; status checks precede retry and local fallback is explicit", async () => {
  const destination = {
    connection_id: "connection",
    folder_id: "folder",
    resource_key: null,
  };
  let fail = true;
  vi.mocked(open).mockResolvedValue(["C:/trace.log"]);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "drive-workspace";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "drive_configuration")
      return { configured: true, message: "Ready to select a folder" };
    if (command === "select_drive_upload_folder")
      return {
        destination,
        folder: {
          id: "folder",
          name: "ticketd attachments",
          can_add_children: true,
        },
      };
    if (command === "check_drive_upload")
      return { state: "uncertain", attachment: null };
    if (command === "upload_drive_file") {
      if (fail)
        throw new Error("Completion uncertain. Check status before retrying.");
      return {
        ...file("trace.log"),
        kind: "external_reference",
        locator: "drive:connection:reserved",
      };
    }
    return file("trace.log");
  });
  const picked = vi.fn().mockResolvedValue(undefined);
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  fireEvent.click(screen.getByRole("button", { name: "Choose Drive folder" }));
  await screen.findByText(/Uploads go to Google Drive/);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const row = await screen.findByRole("listitem", { name: "trace.log" });
  await revealFailureDetails(row);
  await within(row).findByText(/Completion uncertain/);
  expect(picked).not.toHaveBeenCalled();
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "import_attachment"),
  ).toBe(false);
  const original = vi
    .mocked(invoke)
    .mock.calls.find(([command]) => command === "upload_drive_file")?.[1];
  fireEvent.click(within(row).getByRole("button", { name: "Check status" }));
  await revealFailureDetails(row);
  await within(row).findByText(/Not confirmed yet/);
  fail = false;
  fireEvent.click(within(row).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(picked).toHaveBeenCalledTimes(1));
  const requests = vi
    .mocked(invoke)
    .mock.calls.filter(([command]) => command === "upload_drive_file");
  expect(requests[1]?.[1]).toMatchObject({
    requestId: (original as { requestId: string }).requestId,
    destination,
  });
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "import_attachment"),
  ).toBe(false);
});

test("unmount cancels an unfinished Drive folder selection without starting uploads", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "folder-cancel";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "drive_configuration")
      return { configured: true, message: "Ready to select a folder" };
    if (command === "select_drive_upload_folder") return new Promise(() => {});
    return null;
  });
  const view = render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={async () => {}} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Choose Drive folder" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(
      "select_drive_upload_folder",
      expect.anything(),
    ),
  );
  const request = vi
    .mocked(invoke)
    .mock.calls.find(
      ([command]) => command === "select_drive_upload_folder",
    )?.[1];
  view.unmount();
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("cancel_drive_selection", request),
  );
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "upload_drive_file"),
  ).toBe(false);
});

test("explicit local fallback uses a new operation and retains the original Drive recovery record after remount", async () => {
  const destination = {
    connection_id: "connection",
    folder_id: "original-folder",
    resource_key: null,
  };
  vi.mocked(open).mockResolvedValue(["C:/trace.log"]);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "fallback-workspace";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "drive_configuration")
      return { configured: true, message: "Ready to select a folder" };
    if (command === "select_drive_upload_folder")
      return {
        destination,
        folder: {
          id: "original-folder",
          name: "Uploads",
          can_add_children: true,
        },
      };
    if (command === "upload_drive_file") throw new Error("Drive offline");
    return file("trace.log");
  });
  const picked = vi.fn().mockResolvedValue(undefined);
  const first = render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={picked} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Choose Drive folder" }));
  await screen.findByText(/Uploads go to Google Drive/);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  await revealFailureDetails();
  await screen.findByText(/Drive offline/);
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: "Upload locally instead" }),
    ).toHaveProperty("disabled", false),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Upload locally instead" }),
  );
  await waitFor(() => expect(picked).toHaveBeenCalledTimes(1));
  const remote = vi
    .mocked(invoke)
    .mock.calls.find(([command]) => command === "upload_drive_file")?.[1] as {
    requestId: string;
  };
  const local = vi
    .mocked(invoke)
    .mock.calls.find(([command]) => command === "import_attachment")?.[1] as {
    requestId: string;
  };
  expect(remote.requestId).not.toBe(local.requestId);
  expect(
    screen.getByText(/Anything already in Drive stays there/),
  ).toBeTruthy();
  first.unmount();
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  await screen.findByText(/Google Drive · Uploads\./);
  expect(screen.getByRole("button", { name: "Check status" })).toBeTruthy();
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "upload_drive_file"),
  ).toHaveLength(1);
});

test("explicit local fallback inserts at its original selection position", async () => {
  const destination = {
    connection_id: "connection",
    folder_id: "uploads",
    resource_key: null,
  };
  vi.mocked(open).mockResolvedValue(["C:/alpha.txt", "C:/bravo.txt"]);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "fallback-order";
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown }).explicit ?? { kind: "local" };
    if (command === "drive_configuration")
      return { configured: true, message: "Ready to select a folder" };
    if (command === "select_drive_upload_folder")
      return {
        destination,
        folder: { id: "uploads", name: "Uploads", can_add_children: true },
      };
    if (command === "upload_drive_file") {
      const source = (args as { source: string }).source;
      if (source === "C:/alpha.txt") throw new Error("Drive offline for Alpha");
      return {
        ...file("bravo.txt"),
        kind: "external_reference",
        locator: "drive:connection:bravo",
      };
    }
    if (command === "import_attachment") return file("alpha.txt");
    return null;
  });
  const picked = vi.fn().mockResolvedValue(undefined);
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  fireEvent.click(screen.getByRole("button", { name: "Choose Drive folder" }));
  await screen.findByText("Uploads go to Google Drive · Uploads");
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));

  const alpha = await screen.findByRole("listitem", { name: "alpha.txt" });
  await revealFailureDetails(alpha);
  await within(alpha).findByText(/Drive offline for Alpha/);
  await waitFor(() => expect(picked).toHaveBeenCalledTimes(1));
  await waitFor(() =>
    expect(
      within(alpha).getByRole("button", { name: "Upload locally instead" }),
    ).toHaveProperty("disabled", false),
  );
  fireEvent.click(
    within(alpha).getByRole("button", { name: "Upload locally instead" }),
  );
  await waitFor(() => expect(picked).toHaveBeenCalledTimes(2));

  expect(picked).toHaveBeenNthCalledWith(
    1,
    expect.objectContaining({ id: "bravo.txt" }),
    expect.any(String),
    undefined,
  );
  expect(picked).toHaveBeenLastCalledWith(
    expect.objectContaining({ id: "alpha.txt" }),
    expect.any(String),
    "bravo.txt",
  );
});

test("existing files search keeps related usage distinct and inserts selected identities in selection order", async () => {
  const related = file("ticket.log");
  const recent = file("recent.png");
  const quarantined = { ...file("quarantined.txt"), quarantined: true };
  const purged = {
    ...quarantined,
    ...file("purged.txt"),
    purge_state: "purged",
  };
  const unused = {
    eligible: true,
    legacy_drafts_pending: false,
    protections: [],
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "search_attachments") {
      const { search, limit } = (
        args as {
          query: { search: string; limit: number };
        }
      ).query;
      const rows = [
        {
          attachment: related,
          related: true,
          usage: {
            eligible: false,
            legacy_drafts_pending: false,
            protections: [
              {
                kind: "document_body",
                owner: "document",
                ticket_id: null,
                trashed: true,
              },
              {
                kind: "draft",
                owner: "draft",
                ticket_id: null,
                trashed: false,
              },
              {
                kind: "undo",
                owner: "undo",
                ticket_id: null,
                trashed: false,
              },
            ],
          },
        },
        {
          attachment: recent,
          related: false,
          usage: unused,
        },
        { attachment: quarantined, related: false, usage: unused },
        {
          attachment: purged,
          related: false,
          usage: { ...unused, eligible: false },
        },
        ...Array.from({ length: 47 }, (_, i) => ({
          attachment: file(`unrelated-${i}.txt`),
          related: false,
          usage: unused,
        })),
      ];
      return (
        search ? rows.filter((row) => row.attachment.id === search) : rows
      ).slice(0, limit);
    }
    if (command === "inspect_attachment")
      return (args as { id: string }).id === related.id ? related : recent;
    throw new Error(`Unexpected ${command}`);
  });
  const picked = vi
    .fn()
    .mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce(new Error("Temporary write failure"))
    .mockResolvedValue(undefined);
  const closed = vi.fn();
  render(
    <AttachmentPicker
      open
      ticketReference="T-KQ1"
      onOpenChange={closed}
      onPick={picked}
    />,
  );
  fireEvent.click(screen.getByRole("radio", { name: "Existing files" }));
  const group = await screen.findByRole("region", {
    name: "Related to this ticket",
  });
  expect(
    within(group).getByText(
      /In a Document · in Trash; In an unsaved draft; Kept for Undo/,
    ),
  ).toBeTruthy();
  const elsewhere = screen.getByRole("region", {
    name: "Elsewhere in the workspace",
  });
  expect(within(elsewhere).getAllByText(/Unused/).length).toBeGreaterThan(0);
  expect(
    (
      screen.getByRole("checkbox", {
        name: "Select quarantined.txt",
      }) as HTMLInputElement
    ).disabled,
  ).toBe(false);
  expect(
    (
      screen.getByRole("checkbox", {
        name: "Select purged.txt",
      }) as HTMLInputElement
    ).disabled,
  ).toBe(true);
  expect(within(elsewhere).getByText(/Deleted permanently/)).toBeTruthy();
  expect(
    screen.queryByRole("checkbox", { name: "Select unrelated-46.txt" }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Show 50 more files" }));
  await screen.findByRole("checkbox", { name: "Select unrelated-46.txt" });

  fireEvent.click(screen.getByRole("checkbox", { name: "Select recent.png" }));
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search existing files" }),
    {
      target: { value: `<ticketd://attachment/workspace-test/${related.id}>` },
    },
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("search_attachments", {
      query: expect.objectContaining({
        search: related.id,
        ticket: "T-KQ1",
        limit: 50,
      }),
    }),
  );
  await waitFor(() =>
    expect(
      screen.queryByRole("checkbox", { name: "Select recent.png" }),
    ).toBeNull(),
  );
  fireEvent.click(screen.getByRole("checkbox", { name: "Select ticket.log" }));
  fireEvent.click(screen.getByRole("button", { name: "Insert selected" }));
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
  expect(
    picked.mock.calls.map((call) => (call[0] as { id: string }).id),
  ).toEqual([recent.id, related.id, related.id]);
  expect(picked.mock.calls[1]?.[1]).toBe(picked.mock.calls[2]?.[1]);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "import_attachment"),
  ).toBe(false);
});

test("a completed reuse cannot close a newer insertion session", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "search_attachments")
      return [
        {
          attachment: file("file.txt"),
          related: false,
          usage: {
            eligible: true,
            legacy_drafts_pending: false,
            protections: [],
          },
        },
      ];
    return file("file.txt");
  });
  let finish: (() => void) | undefined;
  const picked = vi.fn(
    () =>
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
  );
  const closed = vi.fn();
  const view = render(
    <AttachmentPicker open onOpenChange={closed} onPick={picked} />,
  );
  fireEvent.click(screen.getByRole("radio", { name: "Existing files" }));
  fireEvent.click(
    await screen.findByRole("checkbox", { name: "Select file.txt" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Insert selected" }));
  await waitFor(() => expect(picked).toHaveBeenCalled());
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  view.rerender(
    <AttachmentPicker open={false} onOpenChange={closed} onPick={picked} />,
  );
  view.rerender(
    <AttachmentPicker open onOpenChange={closed} onPick={picked} />,
  );
  closed.mockClear();
  finish?.();
  await waitFor(() =>
    expect(
      screen
        .getByRole("checkbox", { name: "Select file.txt" })
        .hasAttribute("disabled"),
    ).toBe(false),
  );
  expect(closed).not.toHaveBeenCalled();
});

test("replacement mode selects one existing file before changing a reference", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "search_attachments")
      return ["first.txt", "second.txt"].map((name) => ({
        attachment: file(name),
        related: false,
        usage: {
          eligible: true,
          legacy_drafts_pending: false,
          protections: [],
        },
      }));
    if (command === "inspect_attachment")
      return file((args as { id: string }).id);
    throw new Error(`Unexpected ${command}`);
  });
  const picked = vi.fn().mockResolvedValue(undefined);
  render(
    <AttachmentPicker open single onOpenChange={() => {}} onPick={picked} />,
  );
  fireEvent.click(screen.getByRole("radio", { name: "Existing files" }));
  fireEvent.click(
    await screen.findByRole("radio", { name: "Select first.txt" }),
  );
  fireEvent.click(screen.getByRole("radio", { name: "Select second.txt" }));
  fireEvent.click(screen.getByRole("button", { name: "Insert selected" }));
  await waitFor(() => expect(picked).toHaveBeenCalledOnce());
  expect(picked.mock.calls[0]?.[0]).toEqual(file("second.txt"));
});

test("legacy-shaped local capture queues keep their destination under a new Drive default after remount", async () => {
  let workspace = "first-workspace";
  let driveDefault = false;
  const requests: string[] = [];
  let interrupted = true;
  vi.mocked(open).mockResolvedValue(["C:/recover.txt", "C:/queued.txt"]);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination")
      return driveDefault
        ? {
            kind: "google_drive",
            destination: {
              connection_id: "account",
              folder_id: "folder",
              resource_key: null,
            },
            folder_name: "Team files",
          }
        : { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return workspace;
    if (command === "attachment_upload_limit") return 104857600;
    const params = args as Record<string, unknown>;
    requests.push(String(params.requestId));
    if (interrupted) return new Promise(() => {});
    return file(String(params.source).split("/").at(-1)!);
  });
  const picked = vi
    .fn<
      (file: unknown, requestId: string, beforeId?: string) => Promise<void>
    >()
    .mockResolvedValue(undefined);
  const mount = () =>
    render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  const first = mount();
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  await waitFor(() => expect(requests).toHaveLength(1));
  const original = requests[0];
  first.unmount();
  driveDefault = true;
  workspace = "another-workspace";
  const another = mount();
  await screen.findByText(/Up to/);
  expect(screen.queryByRole("listitem", { name: "recover.txt" })).toBeNull();
  another.unmount();
  workspace = "first-workspace";
  const recovered = mount();
  const row = await screen.findByRole("listitem", { name: "recover.txt" });
  expect(
    await screen.findByRole("listitem", { name: "queued.txt" }),
  ).toBeTruthy();
  expect(picked).not.toHaveBeenCalled();
  interrupted = false;
  fireEvent.click(within(row).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(picked).toHaveBeenCalled());
  expect(requests).toEqual([original, original]);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "upload_drive_file"),
  ).toBe(false);
  recovered.unmount();
  mount();
  await screen.findByRole("listitem", { name: "queued.txt" });
  expect(screen.queryByRole("listitem", { name: "recover.txt" })).toBeNull();
});

test("unavailable recovery storage blocks new uploads instead of losing retry identity", async () => {
  vi.stubGlobal("indexedDB", undefined);
  vi.mocked(open).mockResolvedValue(["C:/unsafe.txt"]);
  // Only recovery is missing; a destination that reads fine cannot hide it.
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_upload_destination" ? { kind: "local" } : 104857600,
  );
  render(
    <AttachmentPicker open onOpenChange={() => {}} onPick={async () => {}} />,
  );
  await screen.findByText(/Uploads /);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  await screen.findByText(/No uploads were started/);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "import_attachment"),
  ).toBe(false);
});

test("mixed batches insert successes in selection order and retry the original failed operation before later files", async () => {
  vi.mocked(open).mockResolvedValue([
    "C:/first.txt",
    "C:/bad.txt",
    "C:/last.txt",
  ]);
  let fails = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_upload_limit") return 104857600;
    const source = String((args as Record<string, unknown>)?.source);
    if (source.endsWith("bad.txt") && fails) throw new Error("Disk full");
    return file(source.split("/").at(-1)!);
  });
  const picked = vi
    .fn<
      (file: unknown, requestId: string, beforeId?: string) => Promise<void>
    >()
    .mockResolvedValue(undefined);
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  await revealFailureDetails();
  await screen.findByText(/Disk full/);
  await waitFor(() => expect(picked.mock.calls).toHaveLength(2));
  expect(picked.mock.calls.map((call) => call[0])).toEqual([
    file("first.txt"),
    file("last.txt"),
  ]);
  const original = vi
    .mocked(invoke)
    .mock.calls.find(
      ([, args]) => (args as Record<string, unknown>)?.source === "C:/bad.txt",
    )?.[1];
  fails = false;
  const retry = within(
    screen.getByRole("listitem", { name: "bad.txt" }),
  ).getByRole("button", { name: "Retry" });
  await waitFor(() => expect(retry.hasAttribute("disabled")).toBe(false));
  fireEvent.click(retry);
  await waitFor(() => expect(picked.mock.calls).toHaveLength(3));
  expect(picked).toHaveBeenLastCalledWith(
    file("bad.txt"),
    expect.any(String),
    "last.txt",
  );
  const retries = vi
    .mocked(invoke)
    .mock.calls.filter(
      ([command, args]) =>
        command === "import_attachment" &&
        (args as Record<string, unknown>)?.source === "C:/bad.txt",
    );
  expect((retries[1]?.[1] as Record<string, unknown>)?.requestId).toBe(
    (original as Record<string, unknown>)?.requestId,
  );
  expect(open).toHaveBeenCalledWith(
    expect.objectContaining({ multiple: true }),
  );
});

test("canceling one file suppresses late insertion, preserves its completed snapshot and retries without copying again", async () => {
  vi.mocked(open).mockResolvedValue(["C:/first.txt", "C:/last.txt"]);
  let complete: ((value: ReturnType<typeof file>) => void) | undefined;
  const pending = new Promise<ReturnType<typeof file>>((resolve) => {
    complete = resolve;
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "cancel_attachment_upload") return;
    const params = args as Record<string, unknown>;
    if (command === "inspect_attachment") return file(String(params.id));
    if (params.source === "C:/first.txt") {
      (params.progress as Channel<unknown>).onmessage({ copied: 3, total: 7 });
      return pending;
    }
    return file("last.txt");
  });
  const picked = vi
    .fn<
      (file: unknown, requestId: string, beforeId?: string) => Promise<void>
    >()
    .mockResolvedValue(undefined);
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={picked} />);
  fireEvent.click(screen.getByRole("button", { name: "Choose files" }));
  const progress = await screen.findByRole("progressbar", {
    name: "Upload first.txt",
  });
  // 3 of 7 bytes.
  await waitFor(() =>
    expect(progress.getAttribute("aria-valuenow")).toBe("43"),
  );
  fireEvent.click(
    within(screen.getByRole("listitem", { name: "first.txt" })).getByRole(
      "button",
      { name: "Cancel" },
    ),
  );
  complete?.(file("first.txt"));
  await waitFor(() => expect(picked.mock.calls).toHaveLength(1));
  expect(picked.mock.calls[0]?.[0]).toEqual(file("last.txt"));
  await within(screen.getByRole("listitem", { name: "first.txt" })).findByText(
    "Canceled",
  );
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(picked.mock.calls).toHaveLength(2));
  expect(picked).toHaveBeenLastCalledWith(
    file("first.txt"),
    expect.any(String),
    "last.txt",
  );
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "import_attachment"),
  ).toHaveLength(2);
});

test("Existing files says the workspace has none, then names an unmatched search, with no paging", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "search_attachments") return [];
    throw new Error(`Unexpected ${command}`);
  });
  render(<AttachmentPicker open onOpenChange={() => {}} onPick={vi.fn()} />);
  fireEvent.click(screen.getByRole("radio", { name: "Existing files" }));
  expect(
    await screen.findByText("No files in this workspace yet"),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Previous files" })).toBeNull();
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search existing files" }),
    { target: { value: "notes" } },
  );
  expect(await screen.findByText("No files match “notes”")).toBeTruthy();
});
