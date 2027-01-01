// @vitest-environment jsdom
import { IDBFactory } from "fake-indexeddb";
import { renderWithReads as render } from "@/test/render-with-reads";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { Visibility } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";
import { AttachmentPicker } from "./AttachmentPicker";
import { AttachmentPreview } from "./AttachmentPreview";
import { formatSize } from "./format-size";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${path}`,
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

const notes = {
  id: "notes",
  display_name: "notes.txt",
  original_filename: "notes.txt",
  size_bytes: 17,
  kind: "local_snapshot" as const,
  locator: "notes/bytes/notes.txt",
};
const usage = { eligible: true, legacy_drafts_pending: false, protections: [] };
const preview = (status: string, extra: object = {}) => ({
  attachment: notes,
  status,
  media_type: null,
  message: null,
  can_open: status !== "missing",
  usage: { total: 0, entries: [], legacy_drafts_pending: false },
  ...extra,
});

test("a viewer replaces the stable file and shows the previous image in History", async () => {
  const image = { ...notes, original_filename: "preview.png" };
  const payload = "87c28922-2fc8-4c0f-b079-63668e6ea2f0";
  const current = {
    ...image,
    locator: `revision-notes-${payload}/bytes/preview.png`,
  };
  const item = {
    id: "original",
    filename: "preview.png",
    size_bytes: 17,
    first_saved_at: "2026-01-01T01:00:00Z",
    saved_at: "2026-01-01T01:00:00Z",
    author: "Person",
    label: "v1",
    current: true,
  };
  let updated = false;
  let updateAttempts = 0;
  vi.mocked(open).mockResolvedValue("replacement.png");
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_history")
      return updated
        ? [
            { ...item, id: "new", label: null },
            { ...item, current: false },
          ]
        : [item];
    if (command === "update_attachment_content") {
      if (++updateAttempts === 1) throw new Error("The disk is busy");
      updated = true;
      return { attachment: current, changed: true };
    }
    if (command === "attachment_preview")
      return preview("available", {
        attachment:
          (args as { id: string }).id.includes("~") || !updated
            ? image
            : current,
        media_type: "image/png",
      });
    return null;
  });
  render(<AttachmentPreview target={{ id: image.id }} onClose={() => {}} />);
  const compare = await screen.findByRole<HTMLButtonElement>("button", {
    name: "Compare",
  });
  expect(compare.disabled).toBe(true);
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "More actions" }),
    {
      key: "ArrowDown",
    },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Replace…" }));
  await screen.findByText("Couldn’t replace notes.txt");
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByText("Replaced notes.txt");
  expect(open).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("update_attachment_content", {
    id: image.id,
    path: "replacement.png",
  });
  await waitFor(() =>
    expect(
      screen.getByRole("img", { name: image.display_name }).getAttribute("src"),
    ).toContain(`payload=${payload}`),
  );
  if (!screen.queryByRole("button", { name: /v1/ }))
    fireEvent.click(screen.getByRole("button", { name: "History" }));
  fireEvent.click(await screen.findByRole("button", { name: /v1/ }));
  await waitFor(() =>
    expect(
      screen.getByRole("img", { name: image.display_name }).getAttribute("src"),
    ).toContain("notes~original"),
  );
  fireEvent.click(screen.getByRole("button", { name: "Compare" }));
  const comparison = await screen.findByRole("group", {
    name: "Image comparison",
  });
  expect(
    within(comparison)
      .getAllByRole("img")
      .map((img) => img.getAttribute("src")),
  ).toEqual([
    expect.stringContaining("notes~original"),
    expect.stringContaining("payload=" + payload),
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
  expect(screen.getByText("110%")).toBeTruthy();
});

test.each(["available", "unsupported"])(
  "the viewer keeps before copying and offers Undo after restoring %s bytes",
  async (status) => {
    const image =
      status === "available"
        ? { ...notes, original_filename: "preview.png" }
        : notes;
    const kept = {
      id: "kept",
      filename: image.original_filename,
      size_bytes: image.size_bytes,
      first_saved_at: null,
      saved_at: null,
      author: null,
      label: "Before countdown",
      current: false,
    };
    const writeText = vi.fn().mockResolvedValue(undefined);
    const clipboard = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "attachment_workspace_id") return "workspace";
      if (command === "attachment_availability")
        return (args as { ids: string[] }).ids.map((id) => ({
          id,
          state: "downloaded",
          progress: null,
        }));
      if (command === "attachment_history") return [kept];
      if (command === "attachment_preview")
        return preview(status, {
          attachment: image,
          media_type: status === "available" ? "image/png" : null,
        });
      if (command === "keep_attachment_version") return kept;
      if (command === "attachment_version_uri")
        return "ticketd://attachment/workspace/notes~kept";
      if (command === "restore_attachment_version")
        return { attachment: image, changed: true, undo_token: "undo-restore" };
      if (command === "undo_attachment_content") return image;
      return null;
    });
    try {
      render(
        <AttachmentPreview target={{ id: image.id }} onClose={() => {}} />,
      );
      fireEvent.keyDown(
        await screen.findByRole("button", { name: "More actions" }),
        {
          key: "ArrowDown",
        },
      );
      fireEvent.click(
        await screen.findByRole("menuitem", { name: "Keep this version…" }),
      );
      fireEvent.change(await screen.findByRole("textbox", { name: "Name" }), {
        target: { value: kept.label },
      });
      fireEvent.click(screen.getByRole("button", { name: "Keep" }));
      const saved = await screen.findByText("Kept “Before countdown”");
      expect(writeText).not.toHaveBeenCalled();
      fireEvent.click(
        within(saved.closest("[role=status]") as HTMLElement).getByRole(
          "button",
          { name: "Copy link" },
        ),
      );
      await waitFor(() =>
        expect(writeText).toHaveBeenCalledWith(
          "<ticketd://attachment/workspace/notes~kept>",
        ),
      );

      fireEvent.click(screen.getByRole("button", { name: "History" }));
      const history = screen.getByRole("complementary", {
        name: "File history",
      });
      fireEvent.click(
        await within(history).findByRole("button", { name: "Restore" }),
      );
      const restored = await screen.findByText("Restored “Before countdown”");
      const statusLine = within(
        restored.closest("[role=status]") as HTMLElement,
      );
      const more = screen.getByRole("button", { name: "More actions" });
      await userEvent.click(more);
      await userEvent.click(
        await screen.findByRole("menuitem", { name: "Copy link" }),
      );
      await screen.findByText("Copied link");
      expect(more.getAttribute("aria-expanded")).toBe("false");
      expect(screen.getByRole("dialog").contains(document.activeElement)).toBe(
        true,
      );
      expect(writeText).toHaveBeenLastCalledWith(
        "<ticketd://attachment/workspace/notes>",
      );
      expect(screen.getByText("Restored “Before countdown”")).toBe(restored);
      fireEvent.click(statusLine.getByRole("button", { name: "Undo" }));
      await waitFor(() =>
        expect(invoke).toHaveBeenCalledWith("undo_attachment_content", {
          token: "undo-restore",
        }),
      );
    } finally {
      if (clipboard) Object.defineProperty(navigator, "clipboard", clipboard);
      else Reflect.deleteProperty(navigator, "clipboard");
    }
  },
);

test("history groups adjacent expired revisions without offering their bytes", async () => {
  const revision = {
    filename: "notes.txt",
    size_bytes: 17,
    first_saved_at: "2026-11-27T13:00:00Z",
    saved_at: "2026-11-27T13:00:00Z",
    author: "Person",
    label: null,
    current: false,
  };
  const expired = (id: string, day: string) => ({
    ...revision,
    id,
    saved_at: `2026-11-${day}T13:00:00Z`,
    expired_at: "2026-12-10T13:00:00Z",
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_preview") return preview("unsupported");
    if (command === "attachment_history")
      return [
        { ...revision, id: "current", current: true },
        expired("r2", "07"),
        expired("r1", "20"),
        { ...revision, id: "kept", label: "v1" },
        { ...expired("r3", "02"), saved_at: "unavailable" },
      ];
    return null;
  });
  render(<AttachmentPreview target={{ id: notes.id }} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "History" }));
  const history = screen.getByRole("complementary", { name: "File history" });
  const gap = await within(history).findByText("2 revisions expired");
  expect(gap.closest("button")).toBeNull();
  expect(
    within(history).getByText("1 revision expired").closest("button"),
  ).toBeNull();
  expect(within(history).getByRole("button", { name: /v1/ })).toBeTruthy();
  expect(within(history).getByRole("tab", { name: "History" })).toBeTruthy();
  expect(within(history).getByRole("tab", { name: "Details" })).toBeTruthy();
  const list = within(history).getByRole("navigation", { name: "Versions" });
  expect(within(list).getAllByRole("button")).toHaveLength(2);
});

test("an available pinned version stays restorable while History cannot load", async () => {
  const kept = {
    id: "kept",
    filename: notes.original_filename,
    size_bytes: notes.size_bytes,
    first_saved_at: null,
    saved_at: null,
    author: null,
    label: "Reviewed",
    current: false,
  };
  const uri = "ticketd://attachment/workspace/notes~kept";
  const snapshot = { ...notes, locator: "revision-notes-kept/bytes/notes.txt" };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "resolve_attachment_uri")
      return { ...notes, kept_version: kept };
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_history")
      throw new Error("History read failed");
    if (command === "attachment_preview")
      return preview("unsupported", {
        attachment:
          (args as { id: string }).id === "notes~kept" ? snapshot : notes,
      });
    if (command === "restore_attachment_version")
      return { attachment: notes, changed: true, undo_token: "undo-restore" };
    return null;
  });

  render(<AttachmentPreview target={{ uri }} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "History" }));
  const history = screen.getByRole("complementary", { name: "File history" });
  await within(history).findByText(/Couldn’t load versions/);
  expect(within(history).getByRole("button", { name: "Retry" })).toBeTruthy();

  fireEvent.click(
    await within(history).findByRole("button", { name: "Restore" }),
  );
  await screen.findByText("Restored “Reviewed”");
  expect(invoke).toHaveBeenCalledWith("restore_attachment_version", {
    id: notes.id,
    revision: kept.id,
    expectedLocator: snapshot.locator,
  });
});

test("sizes read as people say them, without MiB or a trailing .0", () => {
  expect(formatSize(590)).toBe("590 B");
  expect(formatSize(2150)).toBe("2.1 KB");
  expect(formatSize(104857600)).toBe("100 MB");
  expect(formatSize(105906176)).toBe("101 MB");
});

test.each(["Restore", "Back to current"])(
  "pinned links fetch exact bytes on open and fetch current bytes only after %s",
  async (currentAction) => {
    const uri = "ticketd://attachment/workspace/notes~kept";
    const kept = {
      id: "kept",
      filename: "preview.png",
      size_bytes: 17,
      first_saved_at: null,
      saved_at: null,
      author: null,
      label: "Reviewed",
      current: false,
    };
    let downloads = 0;
    let currentDownloaded = false;
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "attachment_workspace_id") return "workspace";
      if (command === "resolve_attachment_uri")
        return { ...notes, kept_version: kept };
      if (command === "attachment_availability")
        return [
          {
            id: notes.id,
            state: currentDownloaded ? "downloaded" : "not_downloaded",
            progress: null,
          },
        ];
      if (command === "attachment_history") return [kept];
      if (command === "sync_settings")
        return {
          attachment_download: "on_open",
          desktop_name: "Laptop",
          device_code: "LT",
          poll_interval_secs: 120,
        };
      if (command === "download_attachment_revision") {
        expect(args).toEqual({ id: "notes", revision: "kept" });
        if (++downloads === 1) throw new Error("Connection interrupted");
        return null;
      }
      if (command === "download_attachment") {
        expect(args).toEqual({ id: notes.id });
        currentDownloaded = true;
        return null;
      }
      if (command === "restore_attachment_version") {
        expect(currentDownloaded).toBe(true);
        return { attachment: notes, changed: true, undo_token: "undo-restore" };
      }
      if (command === "attachment_preview")
        return (args as { id: string }).id === "notes~kept" && downloads > 1
          ? preview("available", { media_type: "image/png" })
          : preview("missing");
      return null;
    });
    render(<AttachmentPreview target={{ uri }} onClose={() => {}} />);
    await waitFor(() => expect(downloads).toBe(1));
    const download = await screen.findByRole("button", {
      name: "Download version",
    });
    fireEvent.click(screen.getByRole("button", { name: "History" }));
    const history = screen.getByRole("complementary", { name: "File history" });
    await within(history).findByRole("button", { name: /Reviewed/ });
    expect(
      within(history).queryByRole("button", { name: "Restore" }),
    ).toBeNull();
    expect(
      within(history).queryByRole("button", { name: "Keep this version…" }),
    ).toBeNull();
    fireEvent.click(download);
    await screen.findByRole("img", { name: notes.display_name });
    expect(downloads).toBe(2);
    expect(
      vi.mocked(invoke).mock.calls.map(([command]) => command),
    ).not.toContain("download_attachment");
    if (currentAction === "Restore") {
      fireEvent.click(
        await within(history).findByRole("button", { name: "Restore" }),
      );
    } else {
      await userEvent.click(
        screen.getByRole("button", { name: "More actions" }),
      );
      await userEvent.click(
        await screen.findByRole("menuitem", { name: "Back to current" }),
      );
    }
    await waitFor(() => expect(currentDownloaded).toBe(true));
    if (currentAction === "Restore") {
      await screen.findByText("Restored “Reviewed”");
      expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
    } else {
      expect(invoke).not.toHaveBeenCalledWith(
        "restore_attachment_version",
        expect.anything(),
      );
    }
  },
);

test("a missing file is flagged in the library and its preview offers a real way back", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        groups: [],
        current: 0,
        finished: 0,
        unused: 1,
        unused_size_bytes: 17,
      };
    if (command === "search_attachments")
      return [{ attachment: notes, usage, related: false }];
    if (command === "missing_attachments") return [notes.id];
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview") return preview("missing");
    throw new Error(`Unexpected ${command}`);
  });
  const openSettings = vi.fn();
  render(
    <SettingsNavigation.Provider value={openSettings}>
      <AttachmentLibrary />
    </SettingsNavigation.Provider>,
    { wrapper: TestReads },
  );
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  const row = await screen.findByRole("button", { name: "notes.txt" });
  expect(await within(row).findByText("Missing")).toBeTruthy();
  fireEvent.click(row);
  const pane = await screen.findByRole("region", { name: "notes.txt" });
  await within(pane).findByText("Missing from this computer");
  // Open can't work, and says why instead of failing.
  expect(
    within(pane).getByRole<HTMLButtonElement>("button", { name: "Open file" })
      .disabled,
  ).toBe(true);
  fireEvent.click(
    within(pane).getByRole("button", { name: "Restore from a backup…" }),
  );
  expect(openSettings).toHaveBeenCalledWith("backups-export");
});

test("plain text previews as text, and other formats say so once without Retry", async () => {
  let answer = preview("unsupported", {
    text_excerpt: { text: "Launch checklist\n- Ship", truncated: true },
  });
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : command === "attachment_availability"
        ? [{ id: notes.id, state: "downloaded", progress: null }]
        : answer,
  );
  const view = render(
    <AttachmentPreview target={{ id: notes.id }} onClose={() => {}} />,
  );
  expect((await screen.findByLabelText("Text of notes.txt")).textContent).toBe(
    "Launch checklist\n- Ship",
  );
  expect(screen.getByText(/Showing the start of the file/)).toBeTruthy();
  view.unmount();
  answer = {
    ...preview("unsupported"),
    attachment: {
      ...notes,
      display_name: "guide.pdf",
      original_filename: "guide.pdf",
    },
  };
  render(<AttachmentPreview target={{ id: notes.id }} onClose={() => {}} />);
  expect(
    await screen.findByText(
      "ticketd can't preview this file. Open it in its app or export a copy.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
});

test("an upload over the limit says its size and the limit, and offers Remove instead of Retry", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "begin_attachment_upload")
      return (args as { explicit?: unknown })?.explicit ?? { kind: "local" };
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_upload_limit") return 104857600;
    throw new Error(`Unexpected ${command}`);
  });
  const openSettings = vi.fn();
  render(
    <SettingsNavigation.Provider value={openSettings}>
      <AttachmentPicker open onOpenChange={vi.fn()} onPick={vi.fn()} />
    </SettingsNavigation.Provider>,
  );
  const big = new File(["x"], "recording.mov");
  Object.defineProperty(big, "size", { value: 105906176 });
  fireEvent.drop(
    screen.getByText("Drop files here, or choose them from your computer."),
    { dataTransfer: { files: [big], types: ["Files"] } },
  );
  const row = await screen.findByRole("listitem", { name: "recording.mov" });
  expect((await within(row).findByRole("alert")).textContent).toBe(
    "Too large: 101 MB. The limit is 100 MB.",
  );
  expect(within(row).queryByRole("button", { name: "Retry" })).toBeNull();
  expect(within(row).getByRole("button", { name: "Remove" })).toBeTruthy();
  // The limit is 100 MB and has no setting to change.
  expect(
    within(row).queryByRole("button", { name: "Change limit" }),
  ).toBeNull();
  expect(openSettings).not.toHaveBeenCalled();
});

const stored = (name: string, size: number) => ({
  ...notes,
  display_name: name,
  original_filename: name,
  size_bytes: size,
});
function previewing(answer: object) {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : command === "attachment_availability"
        ? [{ id: notes.id, state: "downloaded", progress: null }]
        : answer,
  );
  render(<AttachmentPreview target={{ id: notes.id }} onClose={() => {}} />);
}

test("an archive without native Open puts Export and the file facts on the stage", async () => {
  vi.mocked(save).mockResolvedValue("/exports/traces.zip");
  previewing(
    preview("unsupported", {
      attachment: {
        ...stored("traces.zip", 48_000_000),
        display_name: "Run traces",
      },
      can_open: false,
    }),
  );
  const sentence =
    "ticketd can't show what's inside a ZIP archive. Export it to open it in another app.";
  await screen.findByText(sentence);
  expect(
    screen.getByRole("heading", { name: "Run traces", level: 3 }),
  ).toBeTruthy();
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Open file" })
      .disabled,
  ).toBe(true);
  expect(screen.getByText("ZIP")).toBeTruthy();
  expect(screen.getByText("46 MB")).toBeTruthy();
  expect(screen.getByText("ZIP archive")).toBeTruthy();
  expect(screen.getByText("traces.zip")).toBeTruthy();
  expect(screen.getByText("On this computer")).toBeTruthy();
  expect(screen.getByText("Unused")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Export…" }));
  expect(save).toHaveBeenCalledWith({
    title: "Export file",
    defaultPath: "traces.zip",
  });
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("export_attachment", {
      id: notes.id,
      destination: "/exports/traces.zip",
    }),
  );
});

test("a file too large to preview says its size and what to do", async () => {
  previewing(
    preview("too_large", {
      attachment: stored("recording.mov", 1_932_735_283),
    }),
  );
  expect(
    await screen.findByText(
      "This file is too large to preview (1.8 GB). Open it in its app or export a copy.",
    ),
  ).toBeTruthy();
});

test("Open and Export stay disabled for a stored copy that can't be read", async () => {
  previewing(
    preview("unavailable", {
      attachment: stored("scan.pdf", 1200),
      message: "permission denied",
    }),
  );
  expect(await screen.findByText("Couldn’t read this file")).toBeTruthy();
  for (const name of ["Open file", "Export file"])
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name }).disabled,
    ).toBe(true);
});

test("a missing kept version can be downloaded when current storage cannot be checked", async () => {
  const revision = {
    id: "kept",
    filename: "kept.txt",
    size_bytes: 17,
    first_saved_at: null,
    saved_at: null,
    author: null,
    label: "Reviewed",
    current: false,
  };
  let downloaded = false;
  const bridge = vi.mocked(invoke);
  bridge.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "resolve_attachment_uri")
      return { ...notes, kept_version: revision };
    if (command === "attachment_availability")
      throw new Error("Current storage unavailable");
    if (command === "sync_settings")
      return {
        attachment_download: "automatic",
        desktop_name: "Laptop",
        device_code: "LT",
        poll_interval_secs: 120,
      };
    if (command === "download_attachment_revision") {
      expect(args).toEqual({ id: "notes", revision: "kept" });
      downloaded = true;
      return null;
    }
    if (command === "attachment_preview") {
      expect(args).toEqual({ workspace: "workspace", id: "notes~kept" });
      return downloaded
        ? preview("unsupported", {
            text_excerpt: { text: "Kept notes", truncated: false },
          })
        : preview("missing");
    }
    return null;
  });
  render(
    <AttachmentPreview
      target={{ uri: "ticketd://attachment/workspace/notes~kept" }}
      onClose={() => {}}
    />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Download version" }),
  );
  expect(await screen.findByText("Kept notes")).toBeTruthy();
  expect(bridge.mock.calls.map(([command]) => command)).not.toContain(
    "download_attachment",
  );
});

test("a kept version waits for Retry or a Workspace change and keeps readable content during a failed refresh", async () => {
  const revision = {
    id: "kept",
    filename: "kept.txt",
    size_bytes: 17,
    first_saved_at: null,
    saved_at: null,
    author: null,
    label: "Reviewed",
    current: false,
  };
  const signal = fakeChangeSignal();
  let readable = false;
  let attempts = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "resolve_attachment_uri")
      return { ...notes, kept_version: revision };
    if (command === "attachment_availability") return [];
    if (command === "attachment_preview") {
      attempts += 1;
      if (!readable) throw new Error("The read did not finish.");
      return preview("unsupported", {
        text_excerpt: { text: "Kept notes", truncated: false },
      });
    }
    return null;
  });
  const view = (shown: boolean) => (
    <TestReads signal={signal}>
      <Visibility hidden={!shown}>
        <AttachmentPreview
          target={{ uri: "ticketd://attachment/workspace/notes~kept" }}
          onClose={() => {}}
        />
      </Visibility>
    </TestReads>
  );
  const { rerender } = render(view(true));
  await screen.findByRole("button", { name: "Retry" });
  expect(attempts).toBe(1);

  rerender(view(false));
  await act(async () => {});
  rerender(view(true));
  await act(async () => {});
  expect(attempts).toBe(1);

  readable = true;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByText("Kept notes")).toBeTruthy();
  expect(attempts).toBe(2);

  readable = false;
  await act(async () => signal.change());
  expect(await screen.findByRole("button", { name: "Retry" })).toBeTruthy();
  expect(screen.getByText("Kept notes")).toBeTruthy();
  expect(attempts).toBe(3);
});

test("an automatic kept-version download stays busy and reports failure across a Workspace refresh", async () => {
  const { signal, target } = keptReport();
  const download = deferred<void>();
  const refreshed = deferred<unknown>();
  let reads = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "resolve_attachment_uri") return target.link;
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability") return [];
    if (command === "attachment_preview")
      return ++reads === 1 ? preview("missing") : refreshed.promise;
    if (command === "sync_settings")
      return {
        attachment_download: "on_open",
        desktop_name: "Laptop",
        device_code: "LT",
        poll_interval_secs: 120,
      };
    if (command === "download_attachment_revision") return download.promise;
    return null;
  });
  render(
    <TestReads signal={signal}>
      <AttachmentPreview target={{ uri: target.uri }} onClose={() => {}} />
    </TestReads>,
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("download_attachment_revision", {
      id: target.link.id,
      revision: target.link.kept_version.id,
    }),
  );
  const button = screen.getByRole<HTMLButtonElement>("button", {
    name: "Download version",
  });
  expect(button.disabled).toBe(true);

  await act(async () => signal.change());
  await waitFor(() => expect(reads).toBe(2));
  expect(button.disabled).toBe(true);
  await act(async () => download.reject(new Error("Download interrupted.")));
  expect(
    await screen.findByText("Couldn't download this version", { exact: false }),
  ).toBeTruthy();
  expect(button.disabled).toBe(false);
  await act(async () => refreshed.resolve(preview("missing")));
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(
        ([command]) => command === "download_attachment_revision",
      ),
  ).toHaveLength(1);
});

test("a reopened kept report waits for current facts before starting another ZIP session", async () => {
  const { signal, target } = keptReport();
  const token = "a".repeat(64);
  const host = "http://127.0.0.1:43000";
  const refreshing = deferred<unknown>();
  let failFacts = false;
  const facts = preview("unsupported", {
    attachment: target.link,
    html_bundle_pending: true,
  });
  const api = vi.mocked(invoke);
  api.mockImplementation(async (command) => {
    if (command === "resolve_attachment_uri") return target.link;
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability") return [];
    if (command === "attachment_preview")
      return failFacts ? refreshing.promise : facts;
    if (command === "open_html_preview")
      return {
        url: `${host}/p/${token}/index.html`,
        origin: host,
        token,
        nonce: "b".repeat(64),
        linkNonce: "c".repeat(64),
        pages: ["index.html"],
      };
    return null;
  });
  const view = (show: boolean) => (
    <TestReads signal={signal}>
      {show && (
        <AttachmentPreview target={{ uri: target.uri }} onClose={() => {}} />
      )}
    </TestReads>
  );
  const { rerender } = render(view(true));
  expect(await screen.findByLabelText("Report: report.zip")).toBeTruthy();
  const sessions = () =>
    api.mock.calls.filter(([command]) => command === "open_html_preview");
  expect(sessions()).toHaveLength(1);

  rerender(view(false));
  failFacts = true;
  await act(async () => signal.change());
  rerender(view(true));
  await act(async () => refreshing.reject(new Error("ZIP facts unavailable")));
  expect(await screen.findByRole("button", { name: "Retry" })).toBeTruthy();
  expect(sessions()).toHaveLength(1);

  failFacts = false;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByLabelText("Report: report.zip")).toBeTruthy();
  expect(sessions()).toHaveLength(2);
});

function keptReport() {
  const link = {
    ...notes,
    display_name: "report.zip",
    original_filename: "report.zip",
    locator: "notes/bytes/report.zip",
    kept_version: {
      id: "kept",
      filename: "report.zip",
      size_bytes: notes.size_bytes,
      first_saved_at: null,
      saved_at: null,
      author: null,
      label: "Reviewed",
      current: false,
    },
  };
  return {
    signal: fakeChangeSignal(),
    target: {
      uri: `ticketd://attachment/workspace/${link.id}~${link.kept_version.id}`,
      link,
    },
  };
}

test("a keyboard comparison opens exact CSV versions and Escape returns to History", async () => {
  const user = userEvent.setup();
  const onClose = vi.fn();
  const csv = {
    ...notes,
    display_name: "release.csv",
    original_filename: "release.csv",
  };
  const before =
    'Reference,Title,Status\nT-AA1,"Folded card\nFirst edition",Todo\nT-AA2,Removed,Done\nT-AA3,Label,Done\nT-AA4,Envelope,Done';
  const now =
    'Reference,Title,Status\nT-AA1,"Folded card\nSecond edition",Done\nT-AA3,Label,Done\nT-AA4,Envelope,Done';
  const revision = {
    filename: csv.original_filename,
    size_bytes: csv.size_bytes,
    first_saved_at: "2026-12-29T12:00:00Z",
    saved_at: "2026-12-29T12:00:00Z",
    author: null,
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const id = (args as { id?: string } | undefined)?.id;
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return [{ id: csv.id, state: "downloaded", progress: null }];
    if (command === "attachment_history" && id === csv.id)
      return [
        { ...revision, id: "saved-now", label: null, current: true },
        {
          ...revision,
          id: "saved-before",
          label: "Before edits",
          current: false,
        },
      ];
    if (command === "attachment_preview")
      return preview("available", {
        attachment: csv,
        text: { total_bytes: 200, shown_bytes: 200, partial: false },
      });
    if (command === "attachment_text") {
      // The mutable file target has advanced since the History read.
      const source =
        id === csv.id + "~saved-before"
          ? before
          : id === csv.id + "~saved-now"
            ? now
            : "This is a different version";
      return new TextEncoder().encode(source);
    }
    return null;
  });
  render(<AttachmentPreview target={{ id: csv.id }} onClose={onClose} />);
  const history = await screen.findByRole("button", { name: "History" });
  history.focus();
  await user.keyboard("{Enter}");
  const older = await screen.findByRole("button", { name: /Before edits/ });
  older.focus();
  await user.keyboard("{Enter}");
  const compare = await screen.findByRole<HTMLButtonElement>("button", {
    name: "Compare",
  });
  await waitFor(() => expect(compare.disabled).toBe(false));
  compare.focus();
  await user.keyboard("{Enter}");

  const comparison = await screen.findByRole("group", {
    name: "File comparison",
  });
  const beforeTable = await within(comparison).findByRole("table", {
    name: "Before",
  });
  const nowTable = within(comparison).getByRole("table", { name: "Now" });
  expect(
    within(nowTable).getByRole("columnheader", { name: "Status" }),
  ).toBeTruthy();
  expect(beforeTable.querySelector("del")?.textContent).toBe(
    "Folded card\nFirst edition",
  );
  expect(nowTable.querySelector("ins")?.textContent).toBe(
    "Folded card\nSecond edition",
  );
  expect(within(nowTable).getByText("Rows 3 to 4 are the same")).toBeTruthy();
  expect(nowTable.textContent).not.toContain("This is a different version");
  expect(document.activeElement).toBe(comparison);

  await user.keyboard("{Escape}");
  expect(screen.queryByRole("group", { name: "File comparison" })).toBeNull();
  expect(document.activeElement).toBe(compare);
  expect(onClose).not.toHaveBeenCalled();
});
