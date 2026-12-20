// @vitest-environment jsdom
import { renderWithReads as render } from "@/test/render-with-reads";
import { attachmentBrowseFixture } from "@/test/bridge-defaults";
import { useState } from "react";
import { revealFailureDetails } from "@/test/failure-details";

import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { syncReview, type Availability } from "@/lib/sync-review-api";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "@/features/attachments/AttachmentLibrary";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { TicketFiles } from "@/features/tickets/TicketFiles";
import type { Ticket } from "@/lib/api/client";
import { TestOpenTicket } from "@/features/tickets/open-ticket/testing";
import { useReplaced } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { SyncStatusContext } from "@/features/sync/sync-status";
import { syncStatus } from "@/features/sync/sync-fixtures";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {},
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${path}`,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@/lib/sync-review-api", () => ({
  syncReview: { availability: vi.fn(), download: vi.fn() },
}));

const file = (id: string, display_name: string) => ({
  id,
  display_name,
  original_filename: display_name,
  size_bytes: 193,
  kind: "local_snapshot" as const,
  locator: `${id}/bytes/${display_name}`,
  added_at: "2026-11-11T10:00:00Z",
});
const files = [
  file("a", "recording.mp4"),
  file("b", "design.pdf"),
  file("c", "report.md"),
];
let states: Availability[];
let mode: "automatic" | "on_open";

beforeEach(() => {
  mode = "automatic";
  states = [
    { id: "a", state: "not_downloaded", progress: null },
    { id: "b", state: "downloading", progress: 40 },
    { id: "c", state: "downloaded", progress: null },
  ];
  vi.mocked(syncReview.availability).mockImplementation(async (ids) =>
    states.filter((item) => ids.includes(item.id)),
  );
  vi.mocked(syncReview.download).mockImplementation(async (id) => {
    states = states.map((item) =>
      item.id === id ? { ...item, state: "downloading", progress: 0 } : item,
    );
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "inspect_attachment")
      return files.find((file) => file.id === (args as { id: string }).id);
    if (command === "browse_attachments")
      return files.map((attachment) =>
        attachmentBrowseFixture(attachment, "file"),
      );
    if (command === "ticket_attachments") return files;
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "sync_settings")
      return {
        desktop_name: "Laptop",
        device_code: "KQ",
        poll_interval_secs: 60,
        attachment_download: mode,
      };
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      return {
        attachment: files.find((file) => file.id === id),
        status: id === "c" ? "unsupported" : "missing",
        media_type: null,
        message: null,
        can_open: id === "c",
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    }
    throw new Error(`Unexpected ${command}`);
  });
});
afterEach(async () => {
  cleanup();
  // A read batched in the test's last turn is sent one microtask later: let it
  // answer before the mocks are reset, or it reads an unmocked call.
  await Promise.resolve();
  vi.resetAllMocks();
});

test("the library's rows say what is on this desktop and offer Download", async () => {
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  expect(await screen.findByText(/Not downloaded/)).toBeTruthy();
  expect(
    screen
      .getByRole("progressbar", { name: "Downloading design.pdf" })
      .getAttribute("aria-valuenow"),
  ).toBe("40");
  // A file on this computer needs no storage word in its row.
  expect(screen.queryByText(/On this computer/)).toBeNull();
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "More actions for design.pdf" }),
    { button: 0, ctrlKey: false },
  );
  await screen.findByRole("menu");
  expect(screen.queryByRole("menuitem", { name: "Download" })).toBeNull();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "More actions for recording.mp4" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Download" }));
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("a"));
  await screen.findByRole("progressbar", { name: "Downloading recording.mp4" });
  expect(screen.queryByText(/Not downloaded/)).toBeNull();
});

test("a ticket's attached files say whether they are downloaded", async () => {
  render(
    <TestOpenTicket
      ticket={{ id: "t", reference: "T-KQ12", trashed: false } as Ticket}
    >
      <TicketFiles wide />
    </TestOpenTicket>,
  );
  expect(await screen.findByText("Not downloaded · 193 B")).toBeTruthy();
  expect(screen.getByText("Downloading… · 193 B")).toBeTruthy();
  expect(screen.getByText("Markdown · 193 B")).toBeTruthy();
});

test("the preview of a file that is not downloaded offers Download in place of the file", async () => {
  render(<AttachmentPreview target={{ id: "a" }} onClose={() => {}} />);
  expect(await screen.findByText("Not downloaded")).toBeTruthy();
  expect(
    screen
      .getByText("It’s in Google Drive. Download it to preview it here.")
      .closest('[role="status"]'),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Download · 193 B" })).toBeTruthy();
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Open file" })
      .disabled,
  ).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: /^Download/ }));
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("a"));
  expect((await screen.findAllByText("Downloading…")).length).toBeGreaterThan(
    0,
  );
  expect(screen.queryByRole("button", { name: /^Download/ })).toBeNull();
});

test("a remote File opened by ID retries its metadata before offering Download", async () => {
  const bridge = vi.mocked(invoke);
  const serve = bridge.getMockImplementation()!;
  let attempts = 0;
  let workspaceReads = 0;
  const heldWorkspace = deferred<string>();
  bridge.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id" && ++workspaceReads === 2)
      return heldWorkspace.promise;
    if (command === "inspect_attachment" && ++attempts <= 2)
      throw new Error("The File record could not be read");
    return serve(command, args);
  });
  render(<AttachmentPreview target={{ id: "a" }} onClose={() => {}} />);
  const failure = await screen.findByRole("alert", undefined, {
    timeout: 3000,
  });
  expect(failure.textContent).toMatch(/couldn.t load the file/i);
  expect(screen.queryByRole("button", { name: /^Download/ })).toBeNull();
  expect(syncReview.download).not.toHaveBeenCalled();
  expect(bridge).not.toHaveBeenCalledWith(
    "attachment_preview",
    expect.anything(),
  );

  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(attempts).toBe(2));
  await screen.findByRole("alert");
  await act(async () => heldWorkspace.resolve("workspace"));
  fireEvent.click(
    within(screen.getByRole("alert")).getByRole("button", { name: "Retry" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Download · 193 B" }),
  );
  expect(attempts).toBe(3);
  expect(syncReview.download).toHaveBeenCalledExactlyOnceWith("a");
  expect(bridge).not.toHaveBeenCalledWith(
    "attachment_preview",
    expect.anything(),
  );
});

test("the preview of a file waiting in S3 names S3, not Google Drive", async () => {
  render(
    <SyncStatusContext
      value={{
        status: syncStatus({ provider: "s3" }),
        apply: () => {},
        refresh: () => Promise.reject(new Error("unused")),
        openSettings: () => {},
        openReview: () => {},
      }}
    >
      <AttachmentPreview target={{ id: "a" }} onClose={() => {}} />
    </SyncStatusContext>,
  );
  expect(
    await screen.findByText(
      "It’s in your S3 bucket. Download it to preview it here.",
    ),
  ).toBeTruthy();
  expect(screen.queryByText(/Google Drive/)).toBeNull();
});

test("with Attachments downloaded when opened, opening one that is not here downloads it and shows progress", async () => {
  mode = "on_open";
  // The download answers only when the file is here; progress shows meanwhile.
  vi.mocked(syncReview.download).mockReturnValue(new Promise(() => {}));
  render(<AttachmentPreview target={{ id: "a" }} onClose={() => {}} />);
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("a"));
  expect((await screen.findAllByText("Downloading…")).length).toBeGreaterThan(
    0,
  );
  expect(screen.queryByRole("button", { name: /^Download/ })).toBeNull();
  expect(syncReview.download).toHaveBeenCalledTimes(1);
});

test("with automatic downloads, a file that did not arrive waits for Download", async () => {
  render(<AttachmentPreview target={{ id: "a" }} onClose={() => {}} />);
  await screen.findByRole("button", { name: /^Download/ });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("sync_settings"));
  expect(syncReview.download).not.toHaveBeenCalled();
});

test("a download on open that fails says why and leaves Download", async () => {
  mode = "on_open";
  vi.mocked(syncReview.download).mockRejectedValue(new Error("offline"));
  render(<AttachmentPreview target={{ id: "a" }} onClose={() => {}} />);
  await revealFailureDetails(await screen.findByRole("alert"));
  expect(screen.getByText("offline")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
  expect(syncReview.download).toHaveBeenCalledTimes(1);
});

test("a download that finishes after the file's state was read again frees the viewer's controls", async () => {
  let done: () => void = () => {};
  vi.mocked(syncReview.download).mockImplementation(
    () => new Promise<void>((resolve) => (done = resolve)),
  );
  const served = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === "attachment_preview" && states[0]?.state === "downloaded"
      ? {
          attachment: files[0],
          status: "available",
          media_type: "video/mp4",
          message: null,
          can_open: true,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        }
      : served(command, args),
  );
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentPreview target={{ id: "a" }} onClose={() => {}} />
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Download/ }));
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("a"));
  const reads = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "attachment_preview")
      .length;
  const before = reads();
  // The shared Workspace signal reports arrival before the download call answers.
  states = [{ id: "a", state: "downloaded", progress: null }];
  await act(async () => signal.change());
  await waitFor(() => expect(reads()).toBeGreaterThan(before), {
    timeout: 4000,
  });
  await act(async () => done());
  await waitFor(
    () =>
      expect(
        screen.getByRole<HTMLButtonElement>("button", { name: "Open file" })
          .disabled,
      ).toBe(false),
    { timeout: 4000 },
  );
});

test("a download on open is tried once per file, and its failure stays with the file that started it", async () => {
  mode = "on_open";
  states = [
    { id: "a", state: "not_downloaded", progress: null },
    { id: "b", state: "not_downloaded", progress: null },
  ];
  let failA: (reason: Error) => void = () => {};
  vi.mocked(syncReview.download).mockImplementation((id) =>
    id === "a"
      ? new Promise<void>((_, reject) => (failA = reject))
      : new Promise<void>(() => {}),
  );
  const served = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === "attachment_preview"
      ? {
          attachment: files.find(
            (item) => item.id === (args as { id: string }).id,
          ),
          status: "missing",
          media_type: null,
          message: null,
          can_open: false,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        }
      : served(command, args),
  );
  function Switch() {
    const [id, setId] = useState("a");
    return (
      <>
        <button onClick={() => setId((now) => (now === "a" ? "b" : "a"))}>
          Switch
        </button>
        <AttachmentPreview target={{ id }} onClose={() => {}} />
      </>
    );
  }
  render(<Switch />);
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("a"));
  fireEvent.click(screen.getByText("Switch"));
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("b"));
  // A's download fails after the viewer moved on: B shows nothing of it.
  await act(async () => failA(new Error("offline")));
  expect(screen.queryByText("Couldn’t download")).toBeNull();
  expect(screen.queryByText("offline")).toBeNull();
  // Back on A: it was tried, so it waits for the Download button.
  fireEvent.click(screen.getByText("Switch"));
  await screen.findByRole("button", { name: /^Download/ });
  expect(syncReview.download).toHaveBeenCalledTimes(2);
});

test.each([
  {
    scenario:
      "ignores a settings failure after leaving and returning to the manually downloaded file",
    revisit: true,
    manualFile: "a",
    onOpen: false,
    downloads: ["a"],
  },
  {
    scenario: "ignores a settings failure during the same manual visit",
    revisit: false,
    manualFile: "a",
    onOpen: false,
    downloads: ["a"],
  },
  {
    scenario:
      "skips a second download when settings enable it after a manual download",
    revisit: false,
    manualFile: "a",
    onOpen: true,
    downloads: ["a"],
  },
  {
    scenario:
      "downloads the previous file on open even after another file was downloaded manually",
    revisit: false,
    manualFile: "b",
    onOpen: true,
    downloads: ["b", "a"],
  },
])(
  "a pending automatic download $scenario",
  async ({ revisit, manualFile, onOpen, downloads }) => {
    states = states.map((item) =>
      item.id === "b"
        ? { ...item, state: "not_downloaded", progress: null }
        : item,
    );
    let resolveSettings!: (settings: unknown) => void;
    let rejectSettings!: (reason: Error) => void;
    const settings = new Promise((resolve, reject) => {
      resolveSettings = resolve;
      rejectSettings = reject;
    });
    const served = vi.mocked(invoke).getMockImplementation()!;
    let settingsReads = 0;
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "sync_settings" && settingsReads++ === 0) return settings;
      if (command === "attachment_preview") {
        const shown = files.find(
          (item) => args && "id" in args && item.id === args.id,
        );
        const downloaded =
          states.find((item) => item.id === shown?.id)?.state === "downloaded";
        return {
          attachment: shown,
          status: downloaded ? "available" : "missing",
          media_type: "video/mp4",
          message: null,
          can_open: downloaded,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      }
      return served(command, args);
    });
    vi.mocked(syncReview.download).mockImplementation(async (id) => {
      states = states.map((item) =>
        item.id === id
          ? { ...item, state: "downloaded", progress: null }
          : item,
      );
    });
    const preview = (id: string) => (
      <AttachmentPreview target={{ id }} onClose={() => {}} />
    );
    const view = render(preview("a"));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("sync_settings"));
    if (revisit) {
      view.rerender(preview("c"));
      await screen.findByRole("dialog", { name: "report.md" });
    }
    view.rerender(preview(manualFile));
    fireEvent.click(await screen.findByRole("button", { name: /^Download/ }));
    const manualName = files.find(({ id }) => id === manualFile)!.display_name;
    await screen.findByLabelText(manualName, { selector: "video" });

    await act(async () => {
      if (onOpen) {
        mode = "on_open";
        resolveSettings(await served("sync_settings"));
      } else rejectSettings(new Error("offline"));
    });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(vi.mocked(syncReview.download).mock.calls.flat()).toEqual(downloads);
  },
);

test("availability that cannot be read again keeps what was last known", async () => {
  const ticket = { id: "t", reference: "T-KQ12", trashed: false } as Ticket;
  // Nothing is downloading, so only a change can make availability be read again.
  states = [
    { id: "a", state: "not_downloaded", progress: null },
    { id: "b", state: "not_downloaded", progress: null },
    { id: "c", state: "downloaded", progress: null },
  ];
  const signal = fakeChangeSignal();
  render(
    <TestOpenTicket ticket={ticket} signal={signal}>
      <TicketFiles />
    </TestOpenTicket>,
  );
  await screen.findAllByText("Not downloaded · 193 B");
  expect(syncReview.availability).toHaveBeenCalledTimes(1);

  vi.mocked(syncReview.availability).mockRejectedValue(new Error("busy"));
  act(() => signal.change());
  // The shared signal re-reads the shown Files.
  await waitFor(
    () => expect(syncReview.availability).toHaveBeenCalledTimes(2),
    {
      timeout: 1000,
    },
  );
  await act(async () => {});
  expect(screen.getAllByText("Not downloaded · 193 B")).toHaveLength(2);
});

const withSync = (status: ReturnType<typeof syncStatus>, apply = () => {}) => (
  <SyncStatusContext
    value={{
      status,
      apply,
      refresh: () => Promise.reject(new Error("unused")),
      openSettings: () => {},
      openReview: () => {},
    }}
  >
    <AttachmentPreview target={{ id: "a" }} onClose={() => {}} />
  </SyncStatusContext>
);

test("a download the runs gave up on shows Couldn’t download with Retry and Details", async () => {
  states = [
    {
      id: "a",
      state: "not_downloaded",
      progress: null,
      failure: "the storage did not answer",
    },
  ];
  render(<AttachmentPreview target={{ id: "a" }} onClose={() => {}} />);
  expect(await screen.findByText("Couldn’t download")).toBeTruthy();
  expect(
    screen.getByText(
      "Google Drive didn’t answer. Nothing changed on this computer.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Download/ })).toBeNull();
  // Open and Export wait for the bytes, so they stay in place, disabled.
  for (const name of ["Open file", "Export file"])
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name }).disabled,
    ).toBe(true);
  await revealFailureDetails(await screen.findByRole("alert"));
  expect(screen.getByText("the storage did not answer")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("a"));
});

test("a file whose storage needs sign-in offers Sign in through the sync recovery", async () => {
  const apply = vi.fn();
  const signedIn = syncStatus();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "sync_recover") return signedIn;
    if (command === "inspect_attachment") return files[0];
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "sync_settings")
      return {
        desktop_name: "Laptop",
        device_code: "KQ",
        poll_interval_secs: 60,
        attachment_download: mode,
      };
    return {
      attachment: files[0],
      status: "missing",
      media_type: "video/mp4",
      message: null,
      can_open: false,
      usage: { total: 0, entries: [], legacy_drafts_pending: false },
    };
  });
  render(withSync(syncStatus({ recovery: "authorization_expired" }), apply));
  expect(await screen.findByText("Needs sign-in")).toBeTruthy();
  expect(
    screen.getByText("Sign in to Google to download this file."),
  ).toBeTruthy();
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Open file" })
      .disabled,
  ).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
  await waitFor(() => expect(apply).toHaveBeenCalledWith(signedIn));
});

test("a download in progress reads as one measure and never as fractions of a byte", async () => {
  states = [{ id: "a", state: "downloading", progress: 18 }];
  render(<AttachmentPreview target={{ id: "a" }} onClose={() => {}} />);
  // 18% of 193 B is 34.74 bytes.
  expect(await screen.findByText("35 of 193 B")).toBeTruthy();
  expect(screen.getByText("Downloading…", { selector: "h3" })).toBeTruthy();
  expect(screen.queryByText(/\.\d+ B/)).toBeNull();
});

test("Files wait for a successful storage read after failure or Workspace replacement", async () => {
  const image = file("snapshot", "Reference.png");
  const reply = (
    state: Availability["state"],
    progress: number | null = null,
  ) => [{ id: image.id, state, progress }];
  const signal = fakeChangeSignal();
  function Files() {
    const replace = useReplaced();
    return (
      <>
        <button onClick={() => void replace()}>Replace Workspace</button>
        <AttachmentLibrary />
      </>
    );
  }
  const bridge = vi.mocked(invoke);
  const served = bridge.getMockImplementation()!;
  bridge.mockImplementation(async (command, args) =>
    command === "browse_attachments"
      ? [attachmentBrowseFixture(image, "file")]
      : served(command, args),
  );
  const storage = vi.mocked(syncReview.availability);
  const previews = () =>
    bridge.mock.calls.filter(([command]) => command === "attachment_preview");
  storage.mockRejectedValue(new Error("unavailable"));
  render(
    <TestReads signal={signal}>
      <Files />
    </TestReads>,
  );
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: image.display_name });
  await waitFor(() => expect(storage).toHaveBeenCalledWith([image.id]));
  await act(async () => {});
  expect(previews()).toEqual([]);
  expect(syncReview.download).not.toHaveBeenCalled();

  storage.mockResolvedValue(reply("not_downloaded"));
  act(() => signal.change());
  await screen.findByText(/Not downloaded/);

  storage.mockResolvedValue(reply("downloading", 32));
  act(() => signal.change());
  const progress = await screen.findByRole("progressbar", {
    name: `Downloading ${image.display_name}`,
  });
  expect(progress.getAttribute("aria-valuenow")).toBe("32");

  let resolveOld!: (value: Availability[]) => void;
  storage.mockImplementationOnce(
    () => new Promise((resolve) => (resolveOld = resolve)),
  );
  const before = storage.mock.calls.length;
  act(() => signal.change());
  await waitFor(() => expect(storage).toHaveBeenCalledTimes(before + 1));

  storage.mockRejectedValue(new Error("replacement unavailable"));
  fireEvent.click(screen.getByRole("button", { name: "Replace Workspace" }));
  await waitFor(() =>
    expect(storage.mock.calls.length).toBeGreaterThan(before + 1),
  );
  await screen.findByRole("button", { name: image.display_name });
  await act(async () => resolveOld(reply("downloaded")));
  expect(screen.queryByRole("progressbar")).toBeNull();
  expect(previews()).toEqual([]);
  expect(syncReview.download).not.toHaveBeenCalled();

  storage.mockResolvedValue(reply("not_downloaded"));
  act(() => signal.change());
  await screen.findByText(/Not downloaded/);
  expect(previews()).toEqual([]);
});

test("opening a File with a failed storage check offers Retry before reading any payload", async () => {
  const storage = vi.mocked(syncReview.availability);
  storage.mockRejectedValue(new Error("Storage lookup failed"));
  mode = "on_open";
  vi.mocked(syncReview.download).mockReturnValue(new Promise(() => {}));
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  fireEvent.click(await screen.findByRole("button", { name: "recording.mp4" }));
  const title = await screen.findByText(
    /couldn.t check where the file is stored/i,
    { selector: "p" },
  );
  const failure = title.closest<HTMLElement>('[role="alert"]')!;
  expect(failure).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_preview",
    expect.anything(),
  );
  expect(syncReview.download).not.toHaveBeenCalled();

  storage.mockResolvedValue([
    { id: "a", state: "not_downloaded", progress: null },
  ]);
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(syncReview.download).toHaveBeenCalledWith("a"));
  expect(
    await screen.findByRole("heading", { name: "Downloading…" }),
  ).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_preview",
    expect.anything(),
  );
});
