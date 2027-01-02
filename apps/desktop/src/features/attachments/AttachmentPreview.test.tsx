import { StrictMode, useState, type ReactElement } from "react";
// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderView,
  type RenderOptions,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { AttachmentPreview } from "./AttachmentPreview";
import { HtmlStage } from "./HtmlStage";
import { ShellSlotProvider } from "@/components/ui/list-header";
import {
  attachments,
  type Attachment,
  type AttachmentHome,
  type HtmlPreviewSession,
} from "@/lib/api/attachments";
import { DocumentNavigation } from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import { setPreference } from "@/lib/preferences";
import type { Availability } from "@/lib/sync-review-api";
import { deferred } from "@/lib/workspace-reads/test-support";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakePdf } from "@/test/fake-pdf";
import { openPdf, PdfUnreadable } from "./pdf-document";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${path}`,
}));
vi.mock("./pdf-document", () => ({
  openPdf: vi.fn(),
  PdfUnreadable: class PdfUnreadable extends Error {},
}));
beforeEach(() => {
  // These tests read the facts with the Details panel open.
  setPreference("attachmentDetails", true);
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function render(
  view: ReactElement,
  options?: RenderOptions & { storage?: "controlled" },
) {
  const { storage, ...renderOptions } = options ?? {};
  const serve = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command, args, options) => {
    if (command === "attachment_tags") return [];
    if (command === "attachment_availability" && storage !== "controlled")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    return serve?.(command, args, options);
  });
  return renderView(view, { wrapper: TestReads, ...renderOptions });
}

test.each([false, true])(
  "Details preserves tags on a merged file reference (%s)",
  async (merged) => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "attachment_workspace_id") return "workspace";
      if (command === "attachment_tags") return ["Review"];
      if (command === "attachment_availability")
        return [{ id: file.id, state: "downloaded", progress: null }];
      if (command === "attachment_preview")
        return {
          attachment: file,
          status: "available",
          media_type: "image/png",
          can_open: true,
          message: null,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
          ...(merged && { merged_into: "target" }),
        };
      return null;
    });
    renderView(
      <AttachmentPreview target={{ id: file.id }} onClose={() => {}} />,
      { wrapper: TestReads },
    );
    const details = await screen.findByRole("complementary", {
      name: "Details",
    });
    const tags = await within(details).findByRole("region", { name: "Tags" });
    await within(tags).findByText("Review");
    const edit = within(tags).queryByRole("button", { name: "Edit tags" });
    expect(Boolean(edit)).toBe(!merged);
  },
);

test("purged Undo references retain their name with unavailable bytes and deliberate recovery", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : {
          attachment: { ...file, quarantined: true, purge_state: "purged" },
          status: "unavailable",
          media_type: null,
          can_open: false,
          message:
            "Local bytes were permanently purged. Restore an older complete backup to a separate workspace, or choose a replacement for this reference.",
          usage: {
            total: 1,
            entries: [
              {
                kind: "undo",
                owner: "recovered",
                label: "Recoverable Undo",
                trashed: false,
              },
            ],
            legacy_drafts_pending: false,
          },
        },
  );
  render(<AttachmentPreview target={{ id: file.id }} onClose={() => {}} />);
  expect(await screen.findByText("Deleted permanently")).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Screenshot" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Restore file" })).toBeNull();
  expect(screen.getByRole("button", { name: "Export file" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(screen.getByText(/older backup/)).toBeTruthy();
  expect(
    screen.queryByText("Quarantined · Restore this file to reuse it."),
  ).toBeNull();
});

test("an unfinished purge points to Files", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : {
          attachment: { ...file, quarantined: true, purge_state: "pending" },
          status: "unavailable",
          media_type: null,
          can_open: false,
          message: null,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        },
  );
  render(<AttachmentPreview target={{ id: file.id }} onClose={() => {}} />);
  expect(
    await screen.findByText(
      "ticketd started deleting its stored copy. Finish deleting it from Files.",
    ),
  ).toBeTruthy();
});

test("closing pending inspection ignores its late response and media close releases playback", async () => {
  let complete: ((value: unknown) => void) | undefined;
  const pending = new Promise((resolve) => {
    complete = resolve;
  });
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id" ? "workspace" : pending,
  );
  const view = render(
    <AttachmentPreview
      target={{ id: file.id, initial: file }}
      onClose={() => {}}
    />,
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_preview", {
      workspace: "workspace",
      id: file.id,
    }),
  );
  view.unmount();
  await act(async () =>
    complete?.({
      attachment: file,
      status: "available",
      media_type: "video/mp4",
      message: null,
      can_open: true,
      usage: { total: 0, entries: [], legacy_drafts_pending: false },
    }),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  const pause = vi
    .spyOn(HTMLMediaElement.prototype, "pause")
    .mockImplementation(() => {});
  const load = vi
    .spyOn(HTMLMediaElement.prototype, "load")
    .mockImplementation(() => {});
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : {
          attachment: file,
          status: "available",
          media_type: "video/mp4",
          message: null,
          can_open: true,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        },
  );
  const set = vi.spyOn(HTMLVideoElement.prototype, "setAttribute");
  const playing = render(
    <AttachmentPreview target={{ id: file.id }} onClose={() => {}} />,
  );
  const video = await screen.findByLabelText("Screenshot", {
    selector: "video",
  });
  // Setting the same source a second time would load the file again.
  expect(set.mock.calls.filter(([name]) => name === "src")).toHaveLength(1);
  expect(video.getAttribute("autoplay")).toBeNull();
  expect(video.getAttribute("preload")).toBe("metadata");
  // The browser draws a film as a small box until it knows its size.
  expect(video.hasAttribute("data-unsized")).toBe(true);
  fireEvent.loadedMetadata(video);
  expect(video.hasAttribute("data-unsized")).toBe(false);
  playing.unmount();
  expect(video.hasAttribute("src")).toBe(false);
  expect(pause).toHaveBeenCalledOnce();
  expect(load).toHaveBeenCalledOnce();
});

const file = {
  id: "file-1",
  display_name: "Screenshot",
  original_filename: "screen.png",
  size_bytes: 32,
  kind: "local_snapshot" as const,
  locator: "file-1/bytes/screen.png",
};

test("preview exposes Added, same-identity rename and a reusable workspace link", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  const clipboard = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  let current = { ...file, added_at: "2026-11-04T10:00:00Z" };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "rename_attachment") {
      current = { ...current, display_name: "Renamed screenshot" };
      return current;
    }
    if (command === "attachment_preview")
      return {
        attachment: current,
        status: "unsupported",
        media_type: null,
        message: "No media preview",
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    throw new Error(`Unexpected ${command}`);
  });
  try {
    render(<AttachmentPreview target={{ id: file.id }} onClose={() => {}} />);
    const card = await screen.findByRole("region", {
      name: "File information",
    });
    expect(
      within(card).getByText("Added").nextElementSibling?.querySelector("time")
        ?.dateTime,
    ).toBe("2026-11-04T10:00:00Z");
    fireEvent.click(within(card).getByRole("button", { name: "Copy link" }));
    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith(
        "<ticketd://attachment/workspace/file-1>",
      ),
    );
    fireEvent.pointerDown(
      screen.getByRole("button", { name: "More actions" }),
      {
        button: 0,
        ctrlKey: false,
      },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "Rename…" }));
    const name = await screen.findByRole("textbox", { name: "Display name" });
    fireEvent.change(name, { target: { value: "Renamed screenshot" } });
    fireEvent.click(screen.getByRole("button", { name: "Save name" }));
    await within(card).findByRole("heading", { name: "Renamed screenshot" });
    expect(invoke).toHaveBeenCalledWith(
      "rename_attachment",
      expect.objectContaining({ id: file.id }),
    );
    expect(current.original_filename).toBe("screen.png");
  } finally {
    if (clipboard) Object.defineProperty(navigator, "clipboard", clipboard);
    else Reflect.deleteProperty(navigator, "clipboard");
  }
});

test.each(["ticket", "document"])(
  "saved %s usage navigates and closes the preview",
  async (kind) => {
    const close = vi.fn();
    const openTicket = vi.fn();
    const openDocument = vi.fn();
    vi.mocked(invoke).mockImplementation(async (command) =>
      command === "attachment_workspace_id"
        ? "workspace"
        : {
            attachment: file,
            status: "unsupported",
            media_type: null,
            message: null,
            can_open: true,
            usage: {
              total: 1,
              legacy_drafts_pending: false,
              entries: [
                {
                  kind: kind === "ticket" ? "ticket_body" : "document_body",
                  owner: "owner-id",
                  label: "Saved context",
                  trashed: false,
                  target: {
                    kind,
                    id: kind === "ticket" ? "T-KQ7" : "document-id",
                  },
                },
              ],
            },
          },
    );
    render(
      <TicketNavigation.Provider value={openTicket}>
        <DocumentNavigation.Provider value={openDocument}>
          <AttachmentPreview target={{ id: file.id }} onClose={close} />
        </DocumentNavigation.Provider>
      </TicketNavigation.Provider>,
    );
    fireEvent.click(
      within(
        await screen.findByRole("region", { name: "File information" }),
      ).getByRole("button", { name: "Saved context" }),
    );
    expect(kind === "ticket" ? openTicket : openDocument).toHaveBeenCalledWith(
      kind === "ticket" ? "T-KQ7" : "document-id",
    );
    await waitFor(() => expect(close).toHaveBeenCalledOnce());
  },
);

test("uploaded copies show changed and unavailable observations with last-known details and explicit retry/export", async () => {
  let status = "changed";
  const uploaded = { ...file, kind: "external_reference", uploaded_copy: true };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "resolve_attachment_uri") return uploaded;
    if (command === "attachment_upload_destination") return { kind: "local" };
    if (command === "attachment_upload_limit") return 104857600;
    if (command === "attachment_preview")
      return {
        attachment: uploaded,
        status: "unavailable",
        media_type: null,
        message: "Open in Drive",
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    const metadata = {
      id: "blob",
      name: "screen.png",
      mime_type: "image/png",
      size_bytes: 32,
      web_url: "https://drive.google.com/file/d/blob/view",
      resource_key: null,
    };
    if (command === "drive_configuration")
      return { configured: false, message: "Setup deferred" };
    if (command === "check_drive_reference")
      return {
        reference: { connection_id: "connection", metadata },
        failure: { kind: "offline", message: "Drive is offline; retry." },
      };
    if (command === "drive_reference")
      return { connection_id: "connection", metadata };
    if (command === "drive_uploaded_copy_status")
      return {
        status,
        message:
          status === "changed"
            ? "This copy has changed in Drive since upload."
            : "Drive is offline; retry.",
        last_known: metadata,
        current: null,
        error_kind: status === "unavailable" ? "offline" : null,
      };
    throw new Error(`Unexpected ${command}`);
  });
  const changeAssociation = vi.fn();
  render(
    <AttachmentPreview
      target={{ uri: `ticketd://attachment/workspace/${file.id}` }}
      onClose={() => {}}
      onReplace={changeAssociation}
    />,
  );
  await screen.findByRole("heading", {
    name: "This copy has changed in Drive",
  });
  expect((await screen.findAllByText(/Uploaded copy/)).length).toBeGreaterThan(
    0,
  );
  expect(screen.getByRole("button", { name: "Open in Drive" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Export" })).toBeTruthy();
  expect(
    screen.getByText(
      "Content is read-only in ticketd. Open it in Drive to edit.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "History" })).toBeNull();
  status = "unavailable";
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByRole("heading", { name: "Uploaded copy unavailable" });
  expect(
    screen.getByText(
      "Content is read-only in ticketd. Open it in Drive to edit.",
    ),
  ).toBeTruthy();
  expect(screen.getByText("Screenshot")).toBeTruthy();
  expect(screen.getByText(/Drive is offline/)).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("button", { name: "More actions" }), {
    key: "ArrowDown",
  });
  const actions = await screen.findByRole("menu");
  expect(
    within(actions).queryByRole("menuitem", { name: /Keep this version/ }),
  ).toBeNull();
  fireEvent.click(within(actions).getByRole("menuitem", { name: "Replace…" }));
  await screen.findByRole("dialog", { name: /Replace Screenshot/ });
  expect(changeAssociation).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalledWith(
    "update_attachment_content",
    expect.anything(),
  );
});

test("Drive access refresh updates displayed metadata while preserving the authored title and open action", async () => {
  let size = 4;
  const remote = {
    ...file,
    kind: "external_reference",
    display_name: "My authored title",
    size_bytes: size,
  };
  const metadata = () => ({
    connection_id: "opaque-account",
    metadata: {
      id: "remote-file",
      name: "Current source name",
      mime_type: "text/plain",
      size_bytes: size,
      web_url: "https://drive.google.com/file/d/remote-file/view",
      resource_key: null,
    },
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return {
        attachment: { ...remote, size_bytes: size },
        status: "unsupported",
        media_type: null,
        message: "No local snapshot",
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    if (command === "drive_reference") return metadata();
    if (command === "drive_uploaded_copy_status") return null;
    if (command === "drive_configuration")
      return { configured: true, message: "Ready" };
    if (command === "check_drive_reference") {
      size = 8;
      return { reference: metadata(), failure: null };
    }
    if (command === "attachment_file_view")
      return { view: { kind: "text", text: "Drive file contents" } };
    if (command === "open_attachment") return;
    throw new Error(`Unexpected command ${command}`);
  });
  render(<AttachmentPreview target={{ id: remote.id }} onClose={() => {}} />);
  await screen.findByText("Current source in Google Drive");
  await screen.findByText("Drive file contents");
  await screen.findByText("Google Drive · External reference");
  expect(screen.queryByText(/read-only in ticketd/)).toBeNull();
  await screen.findByText("8 B");
  expect(
    screen.getByRole("heading", { name: "My authored title" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open in Drive" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("open_attachment", { id: remote.id }),
  );
});

test("quarantined content offers explicit same-identity restore without replacing a reference", async () => {
  let quarantined = true;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "restore_attachment") {
      quarantined = false;
      return { ...file, quarantined };
    }
    if (command === "attachment_preview")
      return {
        attachment: { ...file, quarantined },
        status: "unsupported",
        media_type: null,
        message: "No media preview",
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    throw new Error(`Unexpected ${command}`);
  });
  render(<AttachmentPreview target={{ id: file.id }} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "Restore file" }));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Restore file" })).toBeNull(),
  );
  expect(screen.getByRole("dialog", { name: "Screenshot" })).toBeTruthy();
});

test("usage distinguishes persisted context, recoverable trash and Undo alongside missing metadata", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : {
          attachment: file,
          status: "missing",
          media_type: null,
          message: "Stored bytes are missing",
          can_open: false,
          usage: {
            total: 3,
            legacy_drafts_pending: false,
            entries: [
              {
                kind: "ticket_body",
                owner: "t1",
                label: "T-KQ1 · Checkout failure",
                trashed: false,
              },
              {
                kind: "document_body",
                owner: "d1",
                label: "Incident analysis",
                trashed: true,
              },
              {
                kind: "undo",
                owner: "history",
                label: "Undo history",
                trashed: false,
              },
            ],
          },
        },
  );
  render(
    <AttachmentPreview
      target={{ id: file.id, initial: file }}
      onClose={() => {}}
    />,
  );
  await screen.findByRole("heading", { name: "Used in 3" });
  expect(screen.getByText("T-KQ1 · Checkout failure")).toBeTruthy();
  expect(screen.getByText("Incident analysis")).toBeTruthy();
  expect(screen.getByText(/Document · In Trash/)).toBeTruthy();
  expect(screen.getByText("Undo history")).toBeTruthy();
});

test("a failed image retains metadata and explicit actions, with retry instead of an invented cause", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return {
        attachment: file,
        status: "available",
        media_type: "image/png",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  render(
    <AttachmentPreview
      target={{ id: file.id, initial: file }}
      onClose={() => {}}
    />,
  );
  const image = await screen.findByRole("img", { name: "Screenshot" });
  expect(image.getAttribute("src")).toBe(
    "attachment-media://localhost/workspace/file-1",
  );
  fireEvent.error(image);
  expect(await screen.findByText("Couldn’t show this png image")).toBeTruthy();
  expect(screen.getByText("screen.png")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Export file" })).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("open_attachment", expect.anything());
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByRole("img", { name: "Screenshot" });
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("open_attachment", { id: file.id }),
  );
});

test.each(["image/png", "video/mp4"])(
  "Strict Mode restores %s sources after its effect cleanup rehearsal",
  async (mime) => {
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.mocked(invoke).mockImplementation(async (command) =>
      command === "attachment_workspace_id"
        ? "workspace"
        : {
            attachment: file,
            status: "available",
            media_type: mime,
            message: null,
            can_open: true,
            usage: { total: 0, entries: [], legacy_drafts_pending: false },
          },
    );
    const view = render(
      <StrictMode>
        <AttachmentPreview target={{ id: file.id }} onClose={() => {}} />
      </StrictMode>,
    );
    const element = mime.startsWith("image")
      ? await screen.findByRole("img", { name: "Screenshot" })
      : await screen.findByLabelText("Screenshot", { selector: "video" });
    expect(element.getAttribute("src")).toContain(
      "attachment-media://localhost/workspace/file-1",
    );
    view.unmount();
    expect(element.hasAttribute("src")).toBe(false);
  },
);

test("viewer retains its media and owner until the closing animation completes", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : {
          attachment: file,
          status: "unsupported",
          media_type: null,
          message: null,
          can_open: true,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        },
  );
  vi.stubGlobal("CSS", { escape: (value: string) => value });
  const actualStyle = window.getComputedStyle;
  vi.spyOn(window, "getComputedStyle").mockImplementation((element, pseudo) => {
    const native = actualStyle(element, pseudo);
    if (!element.hasAttribute("data-slot")) return native;
    return new Proxy(native, {
      get(target, key) {
        if (key === "animationName")
          return element.getAttribute("data-state") === "closed"
            ? "test-exit"
            : "test-enter";
        const value: unknown = Reflect.get(target, key, target);
        return typeof value === "function" ? value.bind(target) : value;
      },
    });
  });
  try {
    const close = vi.fn();
    render(<AttachmentPreview target={{ id: file.id }} onClose={close} />);
    await screen.findByRole("heading", { name: "Screenshot", level: 2 });
    const dialog = screen.getByRole("dialog");
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(close).not.toHaveBeenCalled();
    expect(dialog.isConnected).toBe(true);
    expect(dialog.getAttribute("data-state")).toBe("closed");
    const end = new Event("animationend", { bubbles: true });
    Object.defineProperty(end, "animationName", { value: "test-exit" });
    fireEvent(dialog, end);
    await waitFor(() => expect(close).toHaveBeenCalledOnce());
  } finally {
    vi.unstubAllGlobals();
  }
});

const reportFile = {
  ...file,
  id: "report-1",
  display_name: "E2E report",
  original_filename: "e2e-report.html",
  size_bytes: 4320,
};
const reportPreview = {
  attachment: reportFile,
  status: "unsupported",
  media_type: null,
  message: "Preview unavailable for this format.",
  can_open: true,
  html: true,
  text_excerpt: { text: "<!doctype html>", truncated: true },
  usage: { total: 0, entries: [], legacy_drafts_pending: false },
};
function serveReport(
  open: () => HtmlPreviewSession | Promise<HtmlPreviewSession> = () =>
    reportSession,
) {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview") return reportPreview;
    if (command === "open_html_preview") return open();
    return null;
  });
}

const reportSession = {
  url: "http://127.0.0.1:43000/p/" + "a".repeat(64) + "/index.html",
  origin: "http://127.0.0.1:43000",
  token: "a".repeat(64),
  nonce: "b".repeat(64),
  linkNonce: "d".repeat(64),
  pages: [],
};

test("Escape inside either compared report closes comparison and returns to Compare", async () => {
  const version = {
    filename: reportFile.original_filename,
    size_bytes: reportFile.size_bytes,
    saved_at: "2026-12-01T12:00:00Z",
    first_saved_at: "2026-12-01T12:00:00Z",
    author: null,
    label: null,
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview") return reportPreview;
    if (command === "open_html_preview") return reportSession;
    if (command === "attachment_history")
      return [
        { ...version, id: "latest", current: true },
        { ...version, id: "earlier", current: false, label: "Review version" },
      ];
    return null;
  });
  const user = userEvent.setup();
  const onClose = vi.fn();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={onClose} />,
  );
  await screen.findByLabelText("Report: E2E report");
  await user.click(screen.getByRole("button", { name: "History" }));
  await user.click(
    await screen.findByRole("button", { name: /Review version/ }),
  );

  for (const side of ["Before", "Now"]) {
    const compare = screen.getByRole("button", { name: "Compare" });
    await user.click(compare);
    const comparison = screen.getByRole("group", { name: "File comparison" });
    const frame = await within(
      within(comparison).getByRole("region", { name: side }),
    ).findByLabelText("Report: E2E report");
    reportMessage(frame, { type: "location", path: "index.html" });
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    frame.focus();
    reportMessage(frame, { type: "escape" });

    expect(screen.queryByRole("group", { name: "File comparison" })).toBeNull();
    expect(document.activeElement).toBe(compare);
    expect(onClose).not.toHaveBeenCalled();
  }
});

test("replacing the open HTML file in the browse list retires the old report", async () => {
  const next = nextReportSession(reportSession);
  const revised = { ...reportFile, locator: "report-1/bytes/revised.html" };
  let current = reportFile;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return { ...reportPreview, attachment: current };
    if (command === "open_html_preview")
      return current === reportFile ? reportSession : next;
    return null;
  });
  const viewer = () => (
    <AttachmentPreview
      target={{ id: reportFile.id, initial: reportFile }}
      browse={{ files: [current], onSelect: () => {} }}
      onClose={() => {}}
    />
  );
  const view = render(viewer());
  const frame = await screen.findByLabelText("Report: E2E report");
  expect(frame.getAttribute("src")).toBe(reportSession.url);
  current = revised;
  view.rerender(viewer());
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("close_html_preview", {
      token: reportSession.token,
    }),
  );
  expect(
    (await screen.findByLabelText("Report: E2E report")).getAttribute("src"),
  ).toBe(next.url);
});

test("an HTML report opens an interactive sandbox and revokes it on close", async () => {
  serveReport();
  const view = render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  expect(invoke).toHaveBeenCalledWith("open_html_preview", {
    workspace: "workspace",
    id: "report-1",
  });
  expect(frame.getAttribute("sandbox")).toBe(
    "allow-scripts allow-same-origin allow-forms allow-modals",
  );
  expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
  expect(frame.getAttribute("src")).toBe(reportSession.url);
  expect(frame.hasAttribute("srcdoc")).toBe(false);
  expect(
    screen.getByText("Isolated sandbox · Interactive & online"),
  ).toBeTruthy();
  view.unmount();
  expect(invoke).toHaveBeenCalledWith("close_html_preview", {
    token: reportSession.token,
  });
});

test("Full-window and compact sizing keep the same live preview", async () => {
  setPreference("attachmentDetails", false);
  serveReport();
  const user = userEvent.setup();
  const viewport = new EventTarget();
  let compact = false;
  const wideMatch = window.matchMedia.bind(window);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => {
    if (query !== "(max-width: 879px)") return wideMatch(query);
    const media = wideMatch(query);
    Object.defineProperty(media, "matches", { get: () => compact });
    media.addEventListener = viewport.addEventListener.bind(viewport);
    media.removeEventListener = viewport.removeEventListener.bind(viewport);
    return media;
  });
  const resize = (narrow: boolean) => {
    compact = narrow;
    act(() => viewport.dispatchEvent(new Event("change")));
  };
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  const viewer = screen.getByRole("dialog");
  const stage = screen.getByRole("region", { name: "HTML page viewport" });
  stage.scrollLeft = 160;
  const history = screen.getByRole("button", { name: "History" });
  const openFile = screen.getByRole("button", { name: "Open file" });
  expect(history.compareDocumentPosition(openFile)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  for (const name of ["Full-window", "Details", "Copy link"]) {
    expect(screen.queryByRole("button", { name })).toBeNull();
  }
  const more = screen.getByRole("button", { name: "More actions" });
  await user.click(more);
  expect(screen.getByRole("menuitem", { name: /Show details/ })).toBeTruthy();
  expect(screen.getByRole("menuitem", { name: "Copy link" })).toBeTruthy();
  await user.click(screen.getByRole("menuitem", { name: "Full-window" }));
  expect(viewer.hasAttribute("data-expanded")).toBe(true);
  expect(document.activeElement).toBe(more);

  resize(true);
  expect(screen.queryByRole("button", { name: "Open file" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Export file" })).toBeNull();
  await user.click(more);
  expect(screen.getByRole("menuitem", { name: /Open file/ })).toBeTruthy();
  expect(screen.getByRole("menuitem", { name: "Export file" })).toBeTruthy();
  expect(screen.queryByRole("menuitem", { name: "Full-window" })).toBeNull();
  await user.keyboard("{Escape}");

  resize(false);
  expect(viewer.hasAttribute("data-expanded")).toBe(true);
  await user.click(more);
  await user.click(screen.getByRole("menuitem", { name: "Restore size" }));
  expect(viewer.hasAttribute("data-expanded")).toBe(false);
  expect(screen.getByLabelText("Report: E2E report")).toBe(frame);
  expect(stage.scrollLeft).toBe(160);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "open_html_preview"),
  ).toHaveLength(1);
});

test("Escape dismisses an external link confirmation before closing the viewer", async () => {
  serveReport();
  const user = userEvent.setup();
  const onClose = vi.fn();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={onClose} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  if (!(frame instanceof HTMLIFrameElement) || !frame.contentWindow)
    throw new Error("The report frame is unavailable.");
  const source = frame.contentWindow;
  Object.defineProperty(navigator, "userActivation", {
    configurable: true,
    value: { isActive: true, hasBeenActive: true },
  });
  vi.spyOn(document, "hasFocus").mockReturnValue(true);

  const send = (data: object) => {
    fireEvent(
      window,
      new MessageEvent("message", {
        data: { ...data, nonce: reportSession.nonce },
        origin: reportSession.origin,
        source,
      }),
    );
  };

  try {
    frame.focus();
    const url = "https://example.test/preview-reference";
    send({ type: "open-external", url, linkNonce: reportSession.linkNonce });
    const confirmation = await screen.findByRole("region", {
      name: "Open external link?",
    });
    expect(within(confirmation).getByText(url)).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(
      screen.queryByRole("region", { name: "Open external link?" }),
    ).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith(
      "open_html_preview_link",
      expect.anything(),
    );

    send({ type: "escape" });
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  } finally {
    Reflect.deleteProperty(navigator, "userActivation");
  }
});

test("an HTML preview offers a retry when the frame never responds", async () => {
  const refreshed = nextReportSession(reportSession);
  serveReport(
    vi.fn().mockReturnValueOnce(reportSession).mockReturnValueOnce(refreshed),
  );
  vi.useFakeTimers();
  try {
    renderView(
      <HtmlStage
        workspace="workspace"
        file={reportFile}
        attempt={0}
        onRetry={vi.fn()}
      />,
    );
    await act(async () => {});
    expect(screen.getByLabelText("Report: E2E report")).toBeTruthy();
    const viewport = screen.getByRole("region", { name: "HTML page viewport" });

    await act(() => vi.advanceTimersByTimeAsync(45_000));
    expect(within(viewport).getByRole("alert")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await act(async () => {});
    expect(
      within(viewport).getByRole("status", { name: "Loading preview" }),
    ).toBeTruthy();
    const frame = screen.getByLabelText("Report: E2E report");
    expect(frame.getAttribute("src")).toBe(refreshed.url);
    reportMessage(frame, { type: "location", path: "index.html" }, refreshed);
    reportMetrics(frame, refreshed);

    await act(() => vi.advanceTimersByTimeAsync(45_000));
    expect(screen.getByLabelText("Report: E2E report")).toBe(frame);
  } finally {
    vi.useRealTimers();
  }
});

function reportMessage(
  frame: HTMLElement,
  data: Record<string, unknown>,
  session: HtmlPreviewSession = reportSession,
) {
  if (!(frame instanceof HTMLIFrameElement) || !frame.contentWindow)
    throw new Error("The report frame is unavailable.");
  fireEvent(
    window,
    new MessageEvent("message", {
      data: {
        ...((data.type === "location" ||
          data.type === "location-confirmed") && {
          documentId: "e".repeat(32),
        }),
        ...data,
        nonce: session.nonce,
      },
      origin: session.origin,
      source: frame.contentWindow,
    }),
  );
}

function reportMetrics(frame: HTMLElement, session: HtmlPreviewSession) {
  reportMessage(
    frame,
    {
      type: "metrics",
      width: 800,
      height: 600,
      viewportWidth: 800,
      clientWidth: 800,
    },
    session,
  );
}

test.each([
  {
    destination: "a standalone virtual URL",
    pages: [],
    lastPage: "index.html",
    virtualPath: "virtual/dashboard",
  },
  {
    destination: "a standalone location with no session path",
    pages: [],
    lastPage: "index.html",
    virtualPath: undefined,
  },
  {
    destination: "a ZIP virtual URL",
    pages: ["index.html", "boards/overview.html"],
    lastPage: "boards/overview.html",
    virtualPath: "virtual/dashboard",
  },
])(
  "an HTML preview at $destination stays open and reloads its last readable page",
  async ({ pages, lastPage, virtualPath }) => {
    const initial = { ...reportSession, pages };
    const refreshed = nextReportSession(initial);
    serveReport(
      vi.fn().mockReturnValueOnce(initial).mockReturnValueOnce(refreshed),
    );
    vi.useFakeTimers();
    try {
      renderView(
        <HtmlStage
          workspace="workspace"
          file={reportFile}
          attempt={0}
          onRetry={vi.fn()}
        />,
      );
      await act(async () => {});
      const frame = screen.getByLabelText("Report: E2E report");
      if (pages.length)
        reportMessage(frame, { type: "location", path: lastPage }, initial);
      fireEvent.load(frame);
      reportMessage(
        frame,
        {
          type: "location-confirmed",
          requestId: 1,
          ...(virtualPath && { path: virtualPath }),
        },
        initial,
      );
      reportMetrics(frame, initial);

      await act(() => vi.advanceTimersByTimeAsync(45_000));
      expect(screen.getByLabelText("Report: E2E report")).toBe(frame);
      if (pages.length)
        expect(
          screen.getByRole("button", { name: `Page: ${lastPage}` }),
        ).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Reload preview" }));
      await act(async () => {});
      expect(
        screen.getByLabelText("Report: E2E report").getAttribute("src"),
      ).toBe(refreshed.url.replace("index.html", lastPage));
    } finally {
      vi.useRealTimers();
    }
  },
);

function lastReportRequest(calls: readonly (readonly unknown[])[]) {
  return calls
    .filter(
      ([message]) =>
        typeof message === "object" &&
        message !== null &&
        "requestId" in message,
    )
    .at(-1);
}

test("HTML Find refreshes after the same document finishes loading and resets on replacement", async () => {
  serveReport();
  renderView(
    <HtmlStage
      workspace="workspace"
      file={reportFile}
      attempt={0}
      onRetry={vi.fn()}
    />,
  );
  const frame =
    await screen.findByLabelText<HTMLIFrameElement>("Report: E2E report");
  const post = vi.spyOn(frame.contentWindow!, "postMessage");
  const latest = () =>
    lastReportRequest(post.mock.calls)?.[0] as { requestId: number };
  reportMessage(frame, { type: "location", path: "index.html" });
  fireEvent.click(screen.getByRole("button", { name: "Find in page" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Find in page" }), {
    target: { value: "release" },
  });
  reportMessage(frame, {
    type: "find-result",
    requestId: latest().requestId,
    current: 1,
    total: 3,
  });
  fireEvent.click(screen.getByRole("button", { name: "Next match" }));
  reportMessage(frame, {
    type: "find-result",
    requestId: latest().requestId,
    current: 2,
    total: 3,
  });
  expect(screen.getByText("2 of 3")).toBeTruthy();

  fireEvent.load(frame);
  reportMessage(frame, {
    type: "location-confirmed",
    requestId: latest().requestId,
    path: "index.html",
  });
  expect(screen.getByText("2 of 3")).toBeTruthy();
  expect(lastReportRequest(post.mock.calls)).toEqual([
    expect.objectContaining({ type: "find-refresh", query: "release" }),
    reportSession.origin,
  ]);
  reportMessage(frame, {
    type: "find-result",
    requestId: latest().requestId,
    current: 0,
    total: 0,
  });
  expect(screen.getByText("0 matches")).toBeTruthy();

  fireEvent.load(frame);
  reportMessage(frame, {
    type: "location-confirmed",
    requestId: latest().requestId,
    path: "index.html",
    documentId: "f".repeat(32),
  });
  expect(screen.queryByText("0 matches")).toBeNull();
  expect(lastReportRequest(post.mock.calls)).toEqual([
    expect.objectContaining({ type: "find", query: "release", direction: 0 }),
    reportSession.origin,
  ]);
});

test("HTML Find works from the viewer and the frame, and Escape clears it first", async () => {
  serveReport();
  const user = userEvent.setup();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  const viewer = screen.getByRole("dialog");
  const find = within(viewer).getByRole("button", { name: "Find in page" });
  if (!(frame instanceof HTMLIFrameElement) || !frame.contentWindow)
    throw new Error("The report frame is unavailable.");
  const post = vi.spyOn(frame.contentWindow, "postMessage");
  reportMessage(frame, { type: "location", path: "index.html" });

  const header = viewer.querySelector<HTMLElement>(
    'header[data-slot="pane-header"]',
  );
  if (!header) throw new Error("The viewer header is unavailable.");
  const history = within(header).getByRole("button", { name: "History" });
  history.focus();
  await user.keyboard("{Control>}f{/Control}");
  const query = within(viewer).getByRole("textbox", { name: "Find in page" });
  expect(document.activeElement).toBe(query);
  fireEvent.change(query, { target: { value: "release" } });
  const result = (current: number, total: number) => {
    const command = lastReportRequest(post.mock.calls)?.[0] as {
      requestId: number;
    };
    reportMessage(frame, {
      type: "find-result",
      requestId: command.requestId,
      current,
      total,
    });
  };
  expect(lastReportRequest(post.mock.calls)).toEqual([
    expect.objectContaining({ type: "find", query: "release", direction: 0 }),
    reportSession.origin,
  ]);
  result(0, 0);
  const status = within(within(viewer).getByRole("search")).getByRole("status");
  expect(status.textContent).toBe("0 matches");
  expect(
    within(viewer).getByRole("button", { name: "Next match" }),
  ).toHaveProperty("disabled", true);

  fireEvent.change(query, { target: { value: "release notes" } });
  result(1, 3);
  expect(status.textContent).toBe("1 of 3");
  await user.keyboard("{Enter}");
  expect(lastReportRequest(post.mock.calls)).toEqual([
    expect.objectContaining({
      type: "find",
      query: "release notes",
      direction: 1,
    }),
    reportSession.origin,
  ]);
  result(2, 3);
  await user.keyboard("{Shift>}{Enter}{/Shift}");
  expect(lastReportRequest(post.mock.calls)).toEqual([
    expect.objectContaining({
      type: "find",
      query: "release notes",
      direction: -1,
    }),
    reportSession.origin,
  ]);

  await user.keyboard("{Escape}");
  expect(
    within(viewer).queryByRole("textbox", { name: "Find in page" }),
  ).toBeNull();
  expect(document.activeElement).toBe(history);
  expect(lastReportRequest(post.mock.calls)).toEqual([
    expect.objectContaining({ type: "find-clear" }),
    reportSession.origin,
  ]);

  result(0, 0); // The iframe acknowledges find-clear.
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  frame.focus();
  reportMessage(frame, { type: "open-find" });
  expect(document.activeElement).toBe(
    within(viewer).getByRole("textbox", { name: "Find in page" }),
  );
  expect(within(viewer).queryByText("0 matches")).toBeNull();
  await user.click(within(viewer).getByRole("button", { name: "Close find" }));
  expect(document.activeElement).toBe(frame);
  expect(find.getAttribute("aria-pressed")).toBe("false");
  reportMessage(frame, { type: "escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("Find reveals an HTML match beyond the visible edge at Actual size", async () => {
  serveReport();
  const user = userEvent.setup();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path: "index.html" });
  const viewport = screen.getByRole("region", { name: "HTML page viewport" });
  vi.spyOn(viewport, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 1200, 690),
  );
  vi.spyOn(frame, "getBoundingClientRect").mockReturnValue(
    new DOMRect(16, 16, 1680, 670),
  );
  if (!(frame instanceof HTMLIFrameElement) || !frame.contentWindow)
    throw new Error("The report frame is unavailable.");
  const post = vi.spyOn(frame.contentWindow, "postMessage");

  await user.click(screen.getByRole("button", { name: "Actual size (100%)" }));
  await user.click(screen.getByRole("button", { name: "Find in page" }));
  const query = screen.getByRole("textbox", { name: "Find in page" });
  fireEvent.change(query, { target: { value: "release" } });
  const command = lastReportRequest(post.mock.calls)?.[0] as {
    requestId: number;
  };
  reportMessage(frame, {
    type: "find-result",
    requestId: command.requestId,
    total: 1,
    current: 1,
    rect: { left: 1440, top: 60, right: 1515, bottom: 84 },
  });
  expect(viewport.scrollLeft).toBe(347);
  expect(document.activeElement).toBe(query);
});

test("HTML zoom steps from Fit and Actual size without replacing the frame", async () => {
  serveReport();
  const user = userEvent.setup();
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1200);
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path: "index.html" });
  reportMessage(frame, {
    type: "metrics",
    width: 1680,
    height: 1100,
    viewportWidth: 1168,
    clientWidth: 1168,
  });
  const actual = screen.getByRole("button", { name: "Actual size (100%)" });
  const fit = screen.getByRole("button", { name: "Fit" });
  expect(actual.textContent).toBe("70%");
  expect(fit.getAttribute("aria-pressed")).toBe("true");

  await user.click(screen.getByRole("button", { name: "Zoom in" }));
  expect(actual.textContent).toBe("75%");
  expect(fit.getAttribute("aria-pressed")).toBe("false");
  await user.click(actual);
  expect(actual.textContent).toBe("100%");
  await user.click(screen.getByRole("button", { name: "Zoom out" }));
  expect(actual.textContent).toBe("90%");
  await user.click(fit);
  expect(actual.textContent).toBe("70%");
  expect(screen.getByLabelText("Report: E2E report")).toBe(frame);
});

test("HTML Fit accommodates both scrollbars and follows later growth of a wide page", async () => {
  serveReport();
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1200);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1185);
  renderView(
    <HtmlStage
      workspace="workspace"
      file={reportFile}
      attempt={0}
      onRetry={vi.fn()}
    />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path: "index.html" });
  const metrics = (width: number, viewportWidth: number, clientWidth: number) =>
    reportMessage(frame, {
      type: "metrics",
      height: 1100,
      width,
      viewportWidth,
      clientWidth,
    });

  metrics(1440, 1153, 1138);
  expect(frame.style.width).toBe("1455px");
  expect(
    screen.getByRole("button", { name: "Actual size (100%)" }).textContent,
  ).toBe("79%");
  metrics(1440, 1455, 1440);
  metrics(1680, 1455, 1440);
  expect(frame.style.width).toBe("1695px");
  expect(
    screen.getByRole("button", { name: "Actual size (100%)" }).textContent,
  ).toBe("68%");
});

test("HTML Fit does not keep expanding a page whose overflow follows its viewport", async () => {
  serveReport();
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1200);
  renderView(
    <HtmlStage
      workspace="workspace"
      file={reportFile}
      attempt={0}
      onRetry={vi.fn()}
    />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path: "index.html" });
  reportMessage(frame, {
    type: "metrics",
    width: 1218,
    height: 900,
    viewportWidth: 1168,
    clientWidth: 1168,
  });
  expect(frame.style.width).toBe("1218px");
  reportMessage(frame, {
    type: "metrics",
    width: 1268,
    height: 900,
    viewportWidth: 1218,
    clientWidth: 1218,
  });
  reportMessage(frame, {
    type: "metrics",
    width: 1268,
    height: 1000,
    viewportWidth: 1218,
    clientWidth: 1218,
  });
  expect(frame.style.width).toBe("1218px");
});

test("HTML Fit can cross a breakpoint that widens a fixed board", async () => {
  serveReport();
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1200);
  renderView(
    <HtmlStage
      workspace="workspace"
      file={reportFile}
      attempt={0}
      onRetry={vi.fn()}
    />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path: "index.html" });
  const metrics = (width: number, viewportWidth: number) =>
    reportMessage(frame, {
      type: "metrics",
      width,
      height: 900,
      viewportWidth,
      clientWidth: viewportWidth,
    });
  metrics(1200, 1168);
  expect(frame.style.width).toBe("1200px");
  metrics(1600, 1200);
  metrics(1600, 1600);
  expect(frame.style.width).toBe("1600px");
  expect(
    screen.getByRole("button", { name: "Actual size (100%)" }).textContent,
  ).toBe("73%");
});

test.each([
  {
    page: "a report that closes its wide panel",
    naturalWidth: 1168,
    zoom: "100%",
  },
  {
    page: "a report that closes its wide panel before the first expanded measurement",
    naturalWidth: 1168,
    zoom: "100%",
    measureExpandedWidth: false,
  },
  {
    page: "a fixed wide report that changes its contents",
    naturalWidth: 1680,
    zoom: "70%",
  },
])(
  "HTML Fit remeasures $page once at the available width",
  async ({ naturalWidth, zoom, measureExpandedWidth = true }) => {
    serveReport();
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1200);
    renderView(
      <HtmlStage
        workspace="workspace"
        file={reportFile}
        attempt={0}
        onRetry={vi.fn()}
      />,
    );
    const frame =
      await screen.findByLabelText<HTMLIFrameElement>("Report: E2E report");
    reportMessage(frame, { type: "location", path: "index.html" });
    const post = vi.spyOn(frame.contentWindow!, "postMessage");
    const metrics = (
      width: number,
      viewportWidth: number,
      shrinkRevision: number,
    ) =>
      reportMessage(frame, {
        type: "metrics",
        width,
        height: 900,
        viewportWidth,
        clientWidth: viewportWidth,
        shrinkRevision,
      });
    metrics(1680, 1168, 0);
    if (measureExpandedWidth) metrics(1680, 1680, 0);
    expect(frame.style.width).toBe("1680px");
    const page = frame.parentElement;
    expect(page?.style.width).toBe("1168px");

    metrics(1680, 1680, 1);
    expect(frame.style.width).toBe("1168px");
    expect(frame.style.opacity).toBe("0");
    expect(page?.style.width).toBe("1168px");
    expect(post).toHaveBeenCalledWith(
      { type: "measure-layout", nonce: reportSession.nonce },
      reportSession.origin,
    );
    metrics(naturalWidth, 1168, 1);
    metrics(naturalWidth, naturalWidth, 1);
    expect(frame.style.width).toBe(`${naturalWidth}px`);
    expect(frame.style.opacity).toBe("");
    expect(
      screen.getByRole("button", { name: "Actual size (100%)" }).textContent,
    ).toBe(zoom);
  },
);

test.each([
  { scenario: "waits for the cooldown" },
  {
    scenario: "is discarded when the page changes",
    changePage: true,
  },
  {
    scenario: "catches a collapse while restoring the width",
    restoreChange: "collapse",
  },
  {
    scenario: "settles when restoring the width triggers a resize handler",
    restoreChange: "resize handler",
  },
  {
    scenario: "catches a collapse during the second width restoration",
    restoreChange: "second collapse",
  },
  {
    scenario:
      "catches a panel becoming responsive during the second restoration",
    restoreChange: "responsive panel",
  },
  {
    scenario:
      "settles when the narrower layout hint does not survive a real probe",
    restoreChange: "unconfirmed hint",
  },
])(
  "HTML Fit remeasurement of a wide report $scenario",
  async ({ changePage = false, restoreChange }) => {
    const next = "second.html";
    const session = { ...reportSession, pages: ["index.html", next] };
    serveReport(() => session);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1200);
    vi.useFakeTimers();
    try {
      renderView(
        <HtmlStage
          workspace="workspace"
          file={reportFile}
          attempt={0}
          onRetry={vi.fn()}
        />,
      );
      await act(async () => {});
      const frame = screen.getByLabelText("Report: E2E report");
      const metrics = (
        width: number,
        viewportWidth: number,
        shrinkRevision: number,
        rightEdgeBoxes = 1,
        fitsConstrainedWidth = false,
      ) =>
        reportMessage(
          frame,
          {
            type: "metrics",
            width,
            height: 900,
            viewportWidth,
            clientWidth: viewportWidth,
            shrinkRevision,
            ...(width === viewportWidth && {
              rightEdgeBoxes,
              fitsConstrainedWidth,
            }),
          },
          session,
        );
      reportMessage(frame, { type: "location", path: "index.html" }, session);
      metrics(1680, 1168, 0);
      metrics(1680, 1680, 0);
      metrics(1680, 1680, 1);
      expect(frame.style.width).toBe("1168px");
      metrics(1680, 1168, 1);
      metrics(1680, 1680, restoreChange ? 2 : 1);

      if (restoreChange) {
        await act(() => vi.advanceTimersByTimeAsync(250));
        expect(frame.style.width).toBe("1168px");
        if (restoreChange === "collapse") {
          metrics(1168, 1168, 2);
          expect(
            screen.getByRole("button", { name: "Actual size (100%)" })
              .textContent,
          ).toBe("100%");
          return;
        }
        metrics(1680, 1168, 2);
        metrics(
          1680,
          1680,
          3,
          restoreChange === "second collapse" ? 0 : 1,
          restoreChange === "responsive panel" ||
            restoreChange === "unconfirmed hint",
        );
        await act(() => vi.advanceTimersByTimeAsync(250));
        if (restoreChange === "unconfirmed hint") {
          expect(frame.style.width).toBe("1168px");
          metrics(1680, 1168, 3);
          metrics(1680, 1680, 4, 1, true);
          await act(() => vi.advanceTimersByTimeAsync(250));
          expect(frame.style.width).toBe("1680px");
          expect(
            screen.getByRole("button", { name: "Actual size (100%)" })
              .textContent,
          ).toBe("70%");
          return;
        }
        if (
          restoreChange === "second collapse" ||
          restoreChange === "responsive panel"
        ) {
          expect(frame.style.width).toBe("1168px");
          metrics(1168, 1168, 3);
          expect(
            screen.getByRole("button", { name: "Actual size (100%)" })
              .textContent,
          ).toBe("100%");
          return;
        }
        expect(frame.style.width).toBe("1680px");
        metrics(1680, 1680, 4);
        expect(frame.style.width).toBe("1168px");
        return;
      }

      await act(() => vi.advanceTimersByTimeAsync(100));
      metrics(1680, 1680, 2);
      expect(frame.style.width).toBe("1680px");
      if (changePage) {
        reportMessage(
          frame,
          { type: "location", path: next, documentId: "f".repeat(32) },
          session,
        );
        metrics(1400, 1168, 0);
        metrics(1400, 1400, 0);
      }
      await act(() => vi.advanceTimersByTimeAsync(149));
      expect(frame.style.width).toBe(changePage ? "1400px" : "1680px");
      await act(() => vi.advanceTimersByTimeAsync(1));
      expect(frame.style.width).toBe(changePage ? "1400px" : "1168px");
      if (!changePage) {
        metrics(1168, 1168, 2);
        expect(
          screen.getByRole("button", { name: "Actual size (100%)" })
            .textContent,
        ).toBe("100%");
      }
    } finally {
      vi.useRealTimers();
    }
  },
);

test("the ZIP picker follows links and selects encoded paths by keyboard", async () => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  Element.prototype.scrollIntoView ??= () => {};
  const specialPath = "snapshots/# archive %?/index.html";
  const otherPath = "mocks/index.html";
  const session = {
    ...reportSession,
    pages: ["index.html", otherPath, specialPath],
  };
  serveReport(() => session);
  const user = userEvent.setup();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path: "index.html" });
  reportMessage(frame, { type: "location", path: otherPath });
  const trigger = screen.getByRole("button", { name: `Page: ${otherPath}` });
  expect(frame.getAttribute("src")).toBe(reportSession.url);

  await user.click(trigger);
  const query = screen.getByRole("combobox", { name: "Search pages" });
  expect(document.activeElement).toBe(query);
  await user.type(query, "snapshots");
  expect(screen.getByText("1 of 3 pages")).toBeTruthy();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(frame.getAttribute("src")).toBe(reportSession.url);

  await user.click(trigger);
  const again = screen.getByRole("combobox", { name: "Search pages" });
  await user.type(again, "archive");
  await user.keyboard("{Enter}");
  const changed = await screen.findByLabelText("Report: E2E report");
  expect(changed.getAttribute("src")).toBe(
    reportSession.url.replace(
      "index.html",
      "snapshots/%23%20archive%20%25%3F/index.html",
    ),
  );
  reportMessage(changed, { type: "location", path: specialPath });
  await user.click(
    screen.getByRole("button", { name: `Page: ${specialPath}` }),
  );
  await user.click(screen.getByRole("button", { name: "Go to start page" }));
  expect(screen.getByLabelText("Report: E2E report").getAttribute("src")).toBe(
    reportSession.url,
  );
});

test("Reload refreshes the capability for a linked ZIP page at the current zoom and Find", async () => {
  const path = "localized/help.html";
  const initialSession = { ...reportSession, pages: ["index.html", path] };
  const refreshed = nextReportSession(initialSession);
  const open = vi
    .fn()
    .mockReturnValueOnce(initialSession)
    .mockReturnValueOnce(refreshed);
  serveReport(open);
  const user = userEvent.setup();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path });
  const previousWindow = (frame as HTMLIFrameElement).contentWindow;
  await user.click(screen.getByRole("button", { name: "Zoom in" }));
  const scale = screen.getByRole("button", {
    name: "Actual size (100%)",
  }).textContent;
  await user.click(screen.getByRole("button", { name: "Find in page" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Find in page" }), {
    target: { value: "Help" },
  });
  await user.click(screen.getByRole("button", { name: "Reload preview" }));
  const reloaded = await screen.findByLabelText("Report: E2E report");
  expect(reloaded).not.toBe(frame);
  expect(reloaded.getAttribute("src")).toBe(
    refreshed.url.replace("index.html", path),
  );
  expect(open).toHaveBeenCalledTimes(2);
  expect(invoke).toHaveBeenCalledWith("close_html_preview", {
    token: initialSession.token,
  });
  expect(
    screen.getByRole("button", { name: "Actual size (100%)" }).textContent,
  ).toBe(scale);
  expect(screen.getByRole("textbox", { name: "Find in page" })).toHaveProperty(
    "value",
    "Help",
  );
  if (!(reloaded instanceof HTMLIFrameElement) || !reloaded.contentWindow)
    throw new Error("The reloaded frame is unavailable.");
  const post = vi.spyOn(reloaded.contentWindow, "postMessage");
  reportMessage(reloaded, { type: "location", path }, refreshed);
  expect(lastReportRequest(post.mock.calls)).toEqual([
    expect.objectContaining({ type: "find", query: "Help", direction: 0 }),
    refreshed.origin,
  ]);
  const command = lastReportRequest(post.mock.calls)?.[0] as {
    requestId: number;
  };
  const result = {
    type: "find-result",
    requestId: command.requestId,
    current: 1,
    total: 2,
  };
  fireEvent(
    window,
    new MessageEvent("message", {
      data: { ...result, nonce: initialSession.nonce },
      origin: initialSession.origin,
      source: previousWindow,
    }),
  );
  expect(screen.queryByText("1 of 2")).toBeNull();
  reportMessage(reloaded, result, refreshed);
  expect(screen.getByText("1 of 2")).toBeTruthy();
});

function nextReportSession(session: HtmlPreviewSession): HtmlPreviewSession {
  return {
    ...session,
    origin: "http://127.0.0.1:43001",
    token: "c".repeat(64),
    nonce: "d".repeat(64),
    linkNonce: "f".repeat(64),
    url: session.url
      .replace("43000", "43001")
      .replace(session.token, "c".repeat(64)),
  };
}

test.each([
  { path: "index.html", showsPage: false },
  { path: "index.htm", showsPage: false },
  { path: "mockups/setup.html", showsPage: true },
])(
  "a one-page ZIP selects $path when its path is needed",
  async ({ path, showsPage }) => {
    serveReport(() => ({
      ...reportSession,
      url: reportSession.url.replace("index.html", path),
      pages: [path],
    }));
    render(
      <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
    );
    await screen.findByLabelText("Report: E2E report");
    expect(
      Boolean(screen.queryByRole("combobox", { name: `Page: ${path}` })),
    ).toBe(showsPage);
  },
);

test("retrying a failed ZIP page keeps the page selector and reopens that path", async () => {
  const path = "mockups/setup.html";
  const session = {
    ...reportSession,
    url: reportSession.url.replace("index.html", path),
    pages: [path],
  };
  const refreshed = nextReportSession(session);
  const open = vi
    .fn()
    .mockReturnValueOnce(session)
    .mockReturnValueOnce(refreshed);
  serveReport(open);
  vi.useFakeTimers();
  try {
    renderView(
      <HtmlStage
        workspace="workspace"
        file={reportFile}
        attempt={0}
        onRetry={vi.fn()}
      />,
    );
    await act(async () => {});
    let frame = screen.getByLabelText("Report: E2E report");
    // The iframe finished navigation but no bridge announced this page.
    fireEvent.load(frame);
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    expect(screen.getByText("Couldn't load setup.html")).toBeTruthy();
    expect(
      screen.getByRole("combobox", { name: `Page: ${path}` }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await act(async () => {});
    frame = screen.getByLabelText("Report: E2E report");
    expect(frame.getAttribute("src")).toBe(refreshed.url);
    expect(open).toHaveBeenCalledTimes(2);
    reportMessage(frame, { type: "location", path }, refreshed);
    reportMetrics(frame, refreshed);
    await act(() => vi.advanceTimersByTimeAsync(45_000));
    expect(screen.getByLabelText("Report: E2E report")).toBe(frame);
  } finally {
    vi.useRealTimers();
  }
});

test("a failed relative ZIP navigation selects the affected page and offers Retry", async () => {
  const path = "mockups/setup.html";
  serveReport(() => ({ ...reportSession, pages: ["index.html", path] }));
  renderView(
    <HtmlStage
      workspace="workspace"
      file={reportFile}
      attempt={0}
      onRetry={vi.fn()}
    />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  reportMessage(frame, { type: "location", path: "index.html" });
  reportMessage(frame, { type: "page-failed", path, status: "unavailable" });
  expect(screen.getByRole("button", { name: `Page: ${path}` })).toBeTruthy();
  expect(screen.getByText("Couldn't load setup.html")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
});

test("a relative ZIP link after expiry can retry the destination on a fresh capability", async () => {
  const path = "mockups/setup.html";
  const initial = { ...reportSession, pages: ["index.html", path] };
  const refreshed = nextReportSession(initial);
  serveReport(
    vi.fn().mockReturnValueOnce(initial).mockReturnValueOnce(refreshed),
  );
  vi.useFakeTimers();
  try {
    renderView(
      <HtmlStage
        workspace="workspace"
        file={reportFile}
        attempt={0}
        onRetry={vi.fn()}
      />,
    );
    await act(async () => {});
    const frame = screen.getByLabelText("Report: E2E report");
    reportMessage(frame, { type: "location", path: "index.html" });
    reportMessage(frame, { type: "navigate", path });
    // The network or revoked-token error loaded in the already-ready frame.
    fireEvent.load(frame);
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    expect(screen.getByRole("button", { name: `Page: ${path}` })).toBeTruthy();
    expect(screen.getByText("Couldn't load setup.html")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await act(async () => {});
    expect(
      screen.getByLabelText("Report: E2E report").getAttribute("src"),
    ).toBe(refreshed.url.replace("index.html", path));
  } finally {
    vi.useRealTimers();
  }
});

test("clicking inside the HTML report leaves keyboard focus in the frame", async () => {
  serveReport();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const frame = await screen.findByLabelText("Report: E2E report");
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  // A click inside the frame moves focus there, which the window sees as a blur.
  frame.focus();
  fireEvent.blur(window);
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(document.activeElement).toBe(frame);
});

test("a preview session that opens after the viewer closes is revoked", async () => {
  let proceed!: (session: HtmlPreviewSession) => void;
  const pending = new Promise<HtmlPreviewSession>((resolve) => {
    proceed = resolve;
  });
  serveReport(() => pending);
  const view = render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("open_html_preview", {
      workspace: "workspace",
      id: reportFile.id,
    }),
  );
  view.unmount();
  await act(async () => proceed(reportSession));
  expect(invoke).toHaveBeenCalledWith("close_html_preview", {
    token: reportSession.token,
  });
});

test("a .mov is named the same in the stage, the live region and the description", async () => {
  const clip = {
    ...file,
    id: "clip-1",
    display_name: "clip.mov",
    original_filename: "clip.mov",
  };
  const other = {
    ...file,
    id: "clip-2",
    display_name: "b.mov",
    original_filename: "b.mov",
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return {
        attachment: (args as { id: string }).id === "clip-1" ? clip : other,
        status: "available",
        media_type: "video/mp4",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  render(
    <AttachmentPreview
      target={{ id: clip.id, initial: clip }}
      browse={{ files: [clip, other], onSelect: () => {} }}
      onClose={() => {}}
    />,
  );
  expect(
    await screen.findByRole("group", {
      name: "clip.mov, QuickTime video, 1 of 2",
    }),
  ).toBeTruthy();
  expect(screen.getByText("QuickTime video preview")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  expect(document.querySelector("[aria-live='polite']")?.textContent).toBe(
    "b.mov, QuickTime video, 2 of 2",
  );
});

test("an HTML report over the limit offers Export with native Open disabled", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return {
        ...reportPreview,
        attachment: { ...reportFile, size_bytes: 51 * 1024 * 1024 },
        can_open: false,
        html: false,
        status: "too_large",
      };
    return null;
  });
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  const card = await screen.findByRole("region", { name: "File information" });
  expect(within(card).getByText(/too large to preview/)).toBeTruthy();
  expect(
    within(card).getByText(/Export it to open it in another app/),
  ).toBeTruthy();
  expect(within(card).getByRole("button", { name: "Export…" })).toHaveProperty(
    "disabled",
    false,
  );
  expect(screen.getByRole("button", { name: "Open file" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "open_html_preview",
    expect.anything(),
  );
});

test("a report that can't be read says so and retries", async () => {
  let attempt = 0;
  serveReport(() => {
    attempt += 1;
    if (attempt === 1) throw new Error("This report is not UTF-8 text.");
    return reportSession;
  });
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  expect(await screen.findByLabelText("Report: E2E report")).toBeTruthy();
});

test("I opens Details in the viewer and the choice is kept", async () => {
  setPreference("attachmentDetails", false);
  serveReport();
  const view = render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  await screen.findByLabelText("Report: E2E report");
  expect(screen.queryByRole("complementary", { name: "Details" })).toBeNull();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "i" });
  expect(screen.getByRole("complementary", { name: "Details" })).toBeTruthy();
  view.unmount();
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
  );
  await screen.findByLabelText("Report: E2E report");
  expect(screen.getByRole("complementary", { name: "Details" })).toBeTruthy();
});

test("closing with Escape puts the ticket back where it was", async () => {
  function Ticket() {
    const [open, setOpen] = useState(false);
    return (
      <div data-testid="pane">
        <button onClick={() => setOpen(true)}>Open report</button>
        {open && (
          <AttachmentPreview
            target={{ id: reportFile.id }}
            onClose={() => setOpen(false)}
          />
        )}
      </div>
    );
  }
  serveReport();
  render(<Ticket />);
  // jsdom has no layout: a scroll position the test controls.
  const pane = screen.getByTestId("pane");
  let top = 320;
  Object.defineProperty(pane, "scrollTop", {
    get: () => top,
    set: (value: number) => {
      top = value;
    },
  });
  const opener = screen.getByRole("button", { name: "Open report" });
  opener.focus();
  fireEvent.click(opener);
  const viewer = await screen.findByRole("dialog");
  // The stage takes focus, named by its file and type.
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("group", { name: "E2E report, HTML" }),
    ),
  );
  top = 0; // the page moved while it was open
  fireEvent.keyDown(viewer, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(top).toBe(320);
  expect(document.activeElement).toBe(opener);
});

const pdfFile = {
  ...file,
  id: "pdf-1",
  display_name: "Refunds API",
  original_filename: "refunds.pdf",
  size_bytes: 52_000,
};
const pdfPreview = {
  attachment: pdfFile,
  status: "unsupported",
  media_type: null,
  message: "Preview unavailable for this format.",
  can_open: true,
  pdf: true,
  usage: { total: 0, entries: [], legacy_drafts_pending: false },
};
function servePdf() {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview") return pdfPreview;
    if (command === "attachment_pdf") return new Uint8Array([37, 80, 68, 70]);
    return null;
  });
}

test("a home walk keeps the opening reference's actions on its own file", async () => {
  const home = {
    kind: "document",
    id: "document",
    title: "Release notes",
    spec: false,
    plan: null,
  } satisfies AttachmentHome;
  const renamedHome = { ...home, title: "Release checklist" };
  const other = { ...file, id: "other", display_name: "Other file" };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "resolve_attachment_uri") return file;
    if (command === "attachment_preview")
      return {
        ...pdfPreview,
        pdf: false,
        attachment: args && "id" in args && args.id === file.id ? file : other,
        home,
      };
    if (command === "attachment_contact_sheet")
      return [file, other].map((attachment) => ({
        attachment,
        family: "image",
        pdf_pages: null,
        home: renamedHome,
        used_in: 1,
        opened: false,
        last_opened_at: null,
        legacy_drafts_pending: false,
      }));
    return null;
  });
  render(
    <AttachmentPreview
      target={{ uri: `ticketd://attachment/workspace/${file.id}` }}
      onClose={() => {}}
      onReplace={vi.fn()}
      menuItems={<span>Opening reference action</span>}
      source={{
        content: <span>Plan ticket</span>,
        actionLabel: "Open ticket",
        onAction: vi.fn(),
      }}
    />,
    { wrapper: TestReads },
  );

  fireEvent.click(await screen.findByRole("button", { name: home.title }));
  expect(
    screen.getByRole("dialog", { name: "Release notes contact sheet" }),
  ).toBeTruthy();
  await screen.findByRole("heading", { name: renamedHome.title });
  expect(
    screen.getByRole("dialog", { name: "Release checklist contact sheet" }),
  ).toBeTruthy();
  fireEvent.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  expect(screen.getByText("Plan ticket")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open ticket" })).toBeTruthy();
  function openActions() {
    fireEvent.pointerDown(
      screen.getByRole("button", { name: "More actions" }),
      {
        button: 0,
        ctrlKey: false,
      },
    );
    return screen.findByRole("menu");
  }
  const menu = await openActions();
  expect(within(menu).getByRole("menuitem", { name: "Replace…" })).toBeTruthy();
  expect(
    within(menu).getByRole("menuitem", { name: "Replace linked file…" }),
  ).toBeTruthy();
  expect(within(menu).getByText("Opening reference action")).toBeTruthy();

  fireEvent.keyDown(menu, { key: "Escape" });
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  expect(
    await screen.findByRole("dialog", { name: other.display_name }),
  ).toBeTruthy();
  expect(screen.queryByText("Plan ticket")).toBeNull();
  expect(screen.queryByRole("button", { name: "Open ticket" })).toBeNull();
  const nextMenu = within(await openActions());
  expect(nextMenu.getByRole("menuitem", { name: "Rename…" })).toBeTruthy();
  expect(nextMenu.getByRole("menuitem", { name: "Replace…" })).toBeTruthy();
  expect(
    nextMenu.queryByRole("menuitem", { name: "Replace linked file…" }),
  ).toBeNull();
  expect(nextMenu.queryByText("Opening reference action")).toBeNull();
});

test("the viewer returns from a home sheet to the PDF's reading position and breadcrumb", async () => {
  let stageWidth = 800;
  const clientWidth = Object.getOwnPropertyDescriptor(
    Element.prototype,
    "clientWidth",
  )!.get!;
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(
    function (this: Element) {
      return this.classList.contains("attachment-preview-stage")
        ? stageWidth
        : clientWidth.call(this);
    },
  );
  // jsdom has no layout. As the PDF scrolls, the column moves within the stage.
  const bounds = Element.prototype.getBoundingClientRect;
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
    function (this: Element) {
      if (this.classList.contains("attachment-pdf"))
        return new DOMRect(
          0,
          -(this.closest(".attachment-preview-stage")?.scrollTop ?? 0),
        );
      return bounds.call(this);
    },
  );
  const home = {
    kind: "ticket",
    id: "ticket",
    reference: "T-KQ12",
    title: "Review refunds",
    status: "In review",
    plan: null,
  } satisfies AttachmentHome;
  const otherPdf = {
    ...pdfFile,
    id: "other-pdf",
    display_name: "Other report",
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability") return [];
    if (command === "attachment_preview")
      return {
        ...pdfPreview,
        attachment:
          (args as { id: string }).id === pdfFile.id ? pdfFile : otherPdf,
        home,
      };
    if (command === "attachment_pdf") return new Uint8Array([37, 80, 68, 70]);
    if (command === "attachment_contact_sheet")
      return [pdfFile, otherPdf].map((attachment) => ({
        attachment,
        family: "pdf",
        pdf_pages: 8,
        home,
        used_in: 1,
        opened: true,
        last_opened_at: null,
        legacy_drafts_pending: false,
      }));
    return null;
  });
  vi.mocked(openPdf).mockImplementation(async () => fakePdf(8).document);
  const close = vi.fn();
  render(<AttachmentPreview target={{ id: pdfFile.id }} onClose={close} />, {
    wrapper: TestReads,
  });
  const page = () => screen.findByRole("textbox", { name: "Page" });
  const crumb = () => screen.getByRole("button", { name: home.reference });
  const stage = (name: string) => screen.getByRole("group", { name });
  const sheetName = `${home.title} contact sheet`;
  async function openSheet() {
    fireEvent.click(crumb());
    const sheet = await screen.findByRole("dialog", { name: sheetName });
    expect(screen.getAllByRole("dialog")).toEqual([sheet]);
    expect(screen.queryByRole("textbox", { name: "Page" })).toBeNull();
    return sheet;
  }
  const field = await page();
  const recordedOpens = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "record_attachment_open");
  expect(recordedOpens()).toEqual([
    ["record_attachment_open", { workspace: "workspace", id: pdfFile.id }],
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Zoom out" }));
  fireEvent.change(field, { target: { value: "5" } });
  fireEvent.keyDown(field, { key: "Enter" });
  const top = stage("Refunds API, PDF").scrollTop;
  expect(top).toBeGreaterThan(0);
  expect(screen.getByText("110%")).toBeTruthy();

  const firstSheet = await openSheet();
  fireEvent.click(
    within(firstSheet).getByRole("button", { name: "Back to file" }),
  );
  expect(document.activeElement).toBe(crumb());
  expect(await page()).toHaveProperty("value", "5");
  expect(screen.getByText("110%")).toBeTruthy();
  expect(stage("Refunds API, PDF").scrollTop).toBe(top);
  expect(recordedOpens()).toHaveLength(1);

  await openSheet();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(document.activeElement).toBe(crumb());
  expect(await page()).toHaveProperty("value", "5");
  expect(screen.getByText("110%")).toBeTruthy();
  expect(close).not.toHaveBeenCalled();

  let sheet = await openSheet();
  fireEvent.click(
    await within(sheet).findByRole("button", { name: pdfFile.display_name }),
  );
  expect(await page()).toHaveProperty("value", "5");
  expect(screen.getByText("110%")).toBeTruthy();
  expect(stage("Refunds API, PDF, 1 of 2").scrollTop).toBe(top);

  fireEvent.click(screen.getByRole("button", { name: "Fit" }));
  const fitPage = await page();
  fireEvent.change(fitPage, { target: { value: "5" } });
  fireEvent.keyDown(fitPage, { key: "Enter" });
  // The jump leaves a 16px gap above page 5. Move 100px inside the page,
  // then shrink from 125% to 100% Fit while the sheet is open.
  stage("Refunds API, PDF, 1 of 2").scrollTop += 116;
  sheet = await openSheet();
  stageWidth = 644;
  fireEvent.click(within(sheet).getByRole("button", { name: "Back to file" }));
  expect(await page()).toHaveProperty("value", "5");
  expect(screen.getByText("100%")).toBeTruthy();
  // Four 792px pages plus the gutters precede the 80px scaled offset.
  expect(stage("Refunds API, PDF, 1 of 2").scrollTop).toBe(3328);

  sheet = await openSheet();
  fireEvent.click(
    await within(sheet).findByRole("button", { name: otherPdf.display_name }),
  );
  expect(await page()).toHaveProperty("value", "1");
  expect(
    screen.getByRole("button", { name: "Fit", pressed: true }),
  ).toBeTruthy();
  const otherStage = stage("Other report, PDF, 2 of 2");
  expect(otherStage.scrollTop).toBe(0);
  expect(document.activeElement).toBe(otherStage);
  expect(recordedOpens()).toEqual([
    ["record_attachment_open", { workspace: "workspace", id: pdfFile.id }],
    ["record_attachment_open", { workspace: "workspace", id: otherPdf.id }],
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Previous file" }));
  await page();
  expect(recordedOpens()).toHaveLength(3);
  expect(recordedOpens().at(-1)).toEqual([
    "record_attachment_open",
    { workspace: "workspace", id: pdfFile.id },
  ]);
});

test("a PDF opens as pages with its view bar, and the original stays exportable", async () => {
  servePdf();
  const pdf = fakePdf(4);
  vi.mocked(openPdf).mockResolvedValue(pdf.document);
  render(<AttachmentPreview target={{ id: pdfFile.id }} onClose={() => {}} />);
  expect(await screen.findByRole("img", { name: "Page 4" })).toBeTruthy();
  expect(screen.getByText("of 4")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Fit" })).toBeTruthy();
  // It never goes through the passive-media protocol.
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_media",
    expect.anything(),
  );
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Export file" })
      .disabled,
  ).toBe(false);
  // The stage that holds the pages is the one that takes focus on open.
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("group", { name: "Refunds API, PDF" }),
    ),
  );
});

test("the page number is a text field: its keys type, and Esc leaves it before the viewer", async () => {
  setPreference("attachmentDetails", false);
  servePdf();
  vi.mocked(openPdf).mockResolvedValue(fakePdf(4).document);
  const close = vi.fn();
  render(<AttachmentPreview target={{ id: pdfFile.id }} onClose={close} />);
  const field = await screen.findByRole("textbox", { name: "Page" });
  field.focus();
  // O, I and the zoom keys are letters here, not the viewer's commands.
  fireEvent.keyDown(field, { key: "i" });
  expect(screen.queryByRole("complementary", { name: "Details" })).toBeNull();
  fireEvent.keyDown(field, { key: "Escape" });
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("group", { name: "Refunds API, PDF" }),
    ),
  );
  expect(close).not.toHaveBeenCalled();
  // A second Esc, now outside the field, closes the viewer.
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("a PDF that can't render shows the fallback and keeps Open and Export", async () => {
  servePdf();
  vi.mocked(openPdf).mockRejectedValue(new PdfUnreadable());
  render(<AttachmentPreview target={{ id: pdfFile.id }} onClose={() => {}} />);
  expect(await screen.findByText("Couldn’t show this PDF")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Fit" })).toBeNull();
  for (const name of ["Open file", "Export file"])
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name }).disabled,
    ).toBe(false);
});

test("a PDF that isn't downloaded, missing or too large never reads its bytes", async () => {
  const states = [
    { ...pdfPreview, pdf: false, status: "too_large" },
    { ...pdfPreview, pdf: false, status: "missing" },
  ];
  for (const state of states) {
    vi.mocked(invoke).mockImplementation(async (command) =>
      command === "attachment_workspace_id" ? "workspace" : state,
    );
    const view = render(
      <AttachmentPreview target={{ id: pdfFile.id }} onClose={() => {}} />,
    );
    await screen.findByRole("dialog");
    await act(async () => {});
    expect(invoke).not.toHaveBeenCalledWith(
      "attachment_pdf",
      expect.anything(),
    );
    view.unmount();
  }
  expect(openPdf).not.toHaveBeenCalled();
});

const shot = {
  ...file,
  id: "shot-1",
  display_name: "refund.png",
  original_filename: "refund.png",
  size_bytes: 9_000,
};
const lost = {
  ...file,
  id: "lost-1",
  display_name: "trace.log",
  original_filename: "trace.log",
  size_bytes: 120,
};
const walk: Attachment[] = [shot, reportFile, pdfFile, lost];
const previews: Record<string, unknown> = {
  [shot.id]: {
    attachment: shot,
    status: "available",
    media_type: "image/png",
    message: null,
    can_open: true,
    usage: { total: 0, entries: [], legacy_drafts_pending: false },
  },
  [reportFile.id]: reportPreview,
  [pdfFile.id]: pdfPreview,
  [lost.id]: {
    attachment: lost,
    status: "unavailable",
    media_type: null,
    message: "The stored copy can't be read.",
    can_open: false,
    usage: { total: 0, entries: [], legacy_drafts_pending: false },
  },
};
function serveWalk() {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return previews[(args as { id: string }).id];
    if (command === "open_html_preview") return reportSession;
    if (command === "attachment_pdf") return new Uint8Array([37, 80, 68, 70]);
    return null;
  });
}
/** The ticket that opened the viewer: it picks the shown file, like Ticket Files. */
function Walk({ start, onClose }: { start: number; onClose?: () => void }) {
  const [open, setOpen] = useState(false);
  const [shown, setShown] = useState(walk[start]!);
  return (
    <div data-testid="pane">
      <button onClick={() => setOpen(true)}>Open file</button>
      {open && (
        <AttachmentPreview
          target={{ id: shown.id, initial: shown }}
          browse={{ files: walk, onSelect: setShown }}
          onClose={() => {
            setOpen(false);
            onClose?.();
          }}
        />
      )}
    </div>
  );
}
const header = () => screen.getByRole("group", { name: "Browse files" });

test("Tab reads the reason for unavailable preview controls without opening a tooltip", async () => {
  const user = userEvent.setup();
  serveWalk();
  render(<Walk start={3} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  await screen.findByText("Couldn’t read this file");
  const viewer = within(screen.getByRole("dialog"));
  viewer.getByRole("button", { name: "Previous file" }).focus();
  await user.tab();
  expect(document.activeElement).toBe(
    viewer.getByRole("group", { name: "Next file", description: "Last file" }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    viewer.getByRole("button", { name: "Discussion" }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    viewer.getByRole("button", { name: "History" }),
  );

  for (const [name, description] of [
    ["Open file", "ticketd can’t read the stored copy."],
    ["Export file", "ticketd can’t read the stored copy."],
  ] as const) {
    await user.tab();
    expect(document.activeElement).toBe(
      viewer.getByRole("group", { name, description }),
    );
  }
  expect(screen.queryByRole("tooltip")).toBeNull();
});

test("the Copy link confirmation clears when the viewer steps to another file", async () => {
  const user = userEvent.setup();
  const write = vi.spyOn(navigator.clipboard, "writeText");
  serveWalk();
  render(<Walk start={0} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  const copyLink = async () => {
    await user.click(
      await screen.findByRole("button", { name: "More actions" }),
    );
    await user.click(screen.getByRole("menuitem", { name: "Copy link" }));
  };
  await copyLink();
  await screen.findByText("Copied link");
  expect(write).toHaveBeenLastCalledWith(
    `<ticketd://attachment/workspace/${shot.id}>`,
  );

  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  await screen.findByRole("dialog", { name: reportFile.display_name });
  expect(screen.queryByText("Copied link")).toBeNull();
  await copyLink();
  expect(write).toHaveBeenLastCalledWith(
    `<ticketd://attachment/workspace/${reportFile.id}>`,
  );
});

test("read-ahead waits for the current preview and the neighbors' storage states", async () => {
  serveWalk();
  const served = vi.mocked(invoke).getMockImplementation()!;
  const current = deferred<void>();
  const neighbors = deferred<Availability[]>();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (
      command === "attachment_preview" &&
      (args as { id: string }).id === reportFile.id
    )
      await current.promise;
    if (command === "attachment_availability") {
      const { ids } = args as { ids: string[] };
      if (ids.includes(pdfFile.id)) return neighbors.promise;
      return ids.map((id) => ({ id, state: "downloaded", progress: null }));
    }
    return served(command, args);
  });
  const readAhead = () =>
    vi.mocked(invoke).mock.calls.flatMap(([command, args]) => {
      if (command !== "attachment_preview") return [];
      const { id } = args as { id: string };
      return id === reportFile.id ? [] : [id];
    });

  render(<Walk start={1} />, { storage: "controlled" });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  });
  expect(invoke).toHaveBeenCalledWith("attachment_preview", {
    workspace: "workspace",
    id: reportFile.id,
  });
  expect(readAhead()).toEqual([]);

  await act(async () => current.resolve());
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_availability", {
      ids: expect.arrayContaining([shot.id, pdfFile.id]),
    }),
  );
  expect(readAhead()).toEqual([]);

  await act(async () =>
    neighbors.resolve([
      { id: shot.id, state: "downloaded", progress: null },
      { id: pdfFile.id, state: "not_downloaded", progress: null },
    ]),
  );
  expect(readAhead()).toEqual([shot.id]);
});

// A picture's address names its Workspace. Asked for without it, a healthy picture is
// refused, and the step ended on "Couldn't show this image".
test("a step to a picture read ahead asks for it in its Workspace", async () => {
  serveWalk();
  render(<Walk start={1} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  await screen.findByLabelText("Report: E2E report");
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_preview", {
      workspace: "workspace",
      id: shot.id,
    }),
  );
  await act(async () => {});
  const address = vi.spyOn(attachments, "mediaUrl");
  fireEvent.click(screen.getByRole("button", { name: "Previous file" }));
  await screen.findByRole("img", { name: "refund.png" });
  expect(address).toHaveBeenCalled();
  for (const [workspace] of address.mock.calls)
    expect(workspace).toBe("workspace");
});

test("a neighbor whose preview fails to read does not stop the read-ahead of the next one", async () => {
  serveWalk();
  const served = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (
      command === "attachment_preview" &&
      (args as { id: string }).id === shot.id
    )
      throw new Error("cannot read");
    return served(command, args);
  });
  vi.mocked(openPdf).mockResolvedValue(fakePdf(3).document);
  render(<Walk start={1} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  await screen.findByLabelText("Report: E2E report");
  // The previous file (read first) fails; the next one is still read ahead.
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_preview", {
      workspace: "workspace",
      id: pdfFile.id,
    }),
  );
});

test("an ID-only target shows its prefetched PDF before the live read finishes", async () => {
  serveWalk();
  const served = vi.mocked(invoke).getMockImplementation()!;
  let resolveLive!: (response: unknown) => void;
  const live = new Promise((resolve) => {
    resolveLive = resolve;
  });
  let pdfReads = 0;
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === "attachment_preview" &&
    args &&
    "id" in args &&
    args.id === pdfFile.id &&
    ++pdfReads === 2
      ? live
      : served(command, args),
  );
  vi.mocked(openPdf).mockResolvedValue(fakePdf(3).document);
  const view = render(
    <AttachmentPreview
      target={{ id: reportFile.id }}
      browse={{ files: [reportFile, pdfFile], onSelect: vi.fn() }}
      onClose={() => {}}
    />,
  );
  await screen.findByLabelText("Report: E2E report");
  await waitFor(() => expect(pdfReads).toBe(1));
  view.rerender(
    <AttachmentPreview target={{ id: pdfFile.id }} onClose={() => {}} />,
  );

  expect(await screen.findByRole("img", { name: "Page 3" })).toBeTruthy();
  expect(pdfReads).toBe(2);
  await act(async () =>
    resolveLive({
      ...pdfPreview,
      attachment: { ...pdfFile, display_name: "Updated refunds" },
    }),
  );
  expect(screen.getByRole("dialog", { name: "Updated refunds" })).toBeTruthy();
});

test("browsing a mixed set: each file shows its own state and recovery, J and K step, the ends hold", async () => {
  serveWalk();
  vi.mocked(openPdf).mockResolvedValue(fakePdf(3).document);
  render(<Walk start={1} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  // The report is second of four: its position and both buttons are there.
  await screen.findByLabelText("Report: E2E report");
  expect(header().textContent).toContain("2 of 4");
  // The position comes first, then the two arrows.
  expect(header().firstElementChild?.textContent).toBe("2 of 4");
  expect(
    [...header().querySelectorAll("button")].map((b) =>
      b.getAttribute("aria-label"),
    ),
  ).toEqual(["Previous file", "Next file"]);
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Previous file" })
      .disabled,
  ).toBe(false);
  const viewer = screen.getByRole("dialog");
  // Both neighbors were read ahead, so a step has its state at once.
  await waitFor(() => {
    for (const id of [shot.id, pdfFile.id])
      expect(invoke).toHaveBeenCalledWith("attachment_preview", {
        workspace: "workspace",
        id,
      });
  });
  // J: the PDF, with its pages and bar; the old HTML session is revoked.
  fireEvent.keyDown(viewer, { key: "j" });
  expect(await screen.findByRole("img", { name: "Page 3" })).toBeTruthy();
  expect(screen.queryByLabelText("Report: E2E report")).toBeNull();
  expect(invoke).toHaveBeenCalledWith("close_html_preview", {
    token: reportSession.token,
  });
  expect(header().textContent).toContain("3 of 4");
  expect(screen.getByRole("heading", { name: "Refunds API" })).toBeTruthy();
  // The unavailable file brings its own recovery and none of the PDF's controls.
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  expect(await screen.findByText("Couldn’t read this file")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Fit" })).toBeNull();
  expect(screen.queryByRole("img", { name: "Page 3" })).toBeNull();
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Open file" })
      .disabled,
  ).toBe(true);
  // The last file: Next is disabled and says so, and J does nothing.
  expect(header().textContent).toContain("4 of 4");
  expect(
    within(header()).getByRole<HTMLButtonElement>("button", {
      name: "Next file",
    }).disabled,
  ).toBe(true);
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "j" });
  expect(header().textContent).toContain("4 of 4");
  // Focus did not stay on a button that just stopped working.
  expect(document.activeElement).toBe(
    screen.getByRole("group", { name: "trace.log, Log, 4 of 4" }),
  );
  // K walks back to the screenshot, a clean slate: no failure left over.
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "k" });
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "k" });
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "k" });
  await waitFor(() =>
    expect(screen.getByRole("img", { name: "refund.png" })).toBeTruthy(),
  );
  expect(screen.queryByText("Couldn’t read this file")).toBeNull();
  expect(header().textContent).toContain("1 of 4");
  expect(
    within(header()).getByRole("group", {
      name: "Previous file",
      description: "First file",
    }),
  ).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "k" });
  expect(header().textContent).toContain("1 of 4");
  // Each step was announced politely.
  expect(document.querySelector("[aria-live='polite']")?.textContent).toContain(
    "refund.png, PNG image, 1 of 4",
  );
});

test("J and K are typing in the page number field and never switch files", async () => {
  serveWalk();
  vi.mocked(openPdf).mockResolvedValue(fakePdf(4).document);
  render(<Walk start={2} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  const field = await screen.findByRole("textbox", { name: "Page" });
  field.focus();
  fireEvent.keyDown(field, { key: "j" });
  fireEvent.keyDown(field, { key: "k" });
  expect(header().textContent).toContain("3 of 4");
  // Arrows and the zoom keys stay the stage's: they never change the file.
  const stage = screen.getByRole("group", { name: /^Refunds API, PDF/ });
  fireEvent.keyDown(stage, { key: "ArrowRight" });
  fireEvent.keyDown(stage, { key: "ArrowDown" });
  fireEvent.keyDown(stage, { key: "+" });
  expect(header().textContent).toContain("3 of 4");
});

test("a lone file has no position or buttons, and J does nothing", async () => {
  serveWalk();
  render(
    <AttachmentPreview
      target={{ id: shot.id, initial: shot }}
      browse={{ files: [shot], onSelect: () => {} }}
      onClose={() => {}}
    />,
  );
  await screen.findByRole("img", { name: "refund.png" });
  expect(screen.queryByRole("group", { name: "Browse files" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Next file" })).toBeNull();
});

test("closing after stepping returns focus and scroll to what opened the viewer", async () => {
  serveWalk();
  vi.mocked(openPdf).mockResolvedValue(fakePdf(2).document);
  render(<Walk start={0} />);
  const pane = screen.getByTestId("pane");
  let top = 480;
  Object.defineProperty(pane, "scrollTop", {
    get: () => top,
    set: (value: number) => {
      top = value;
    },
  });
  const opener = screen.getByRole("button", { name: "Open file" });
  opener.focus();
  fireEvent.click(opener);
  await screen.findByRole("img", { name: "refund.png" });
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  await screen.findByLabelText("Report: E2E report");
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  await screen.findByRole("heading", { name: "Refunds API" });
  top = 0;
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(top).toBe(480);
  expect(document.activeElement).toBe(opener);
});

test("closing returns the scroll to the top when the opener sat at the top", async () => {
  serveWalk();
  vi.mocked(openPdf).mockResolvedValue(fakePdf(2).document);
  render(<Walk start={0} />);
  const pane = screen.getByTestId("pane");
  let top = 0;
  Object.defineProperty(pane, "scrollTop", {
    get: () => top,
    set: (value: number) => {
      top = value;
    },
  });
  const opener = screen.getByRole("button", { name: "Open file" });
  opener.focus();
  fireEvent.click(opener);
  await screen.findByRole("img", { name: "refund.png" });
  top = 300; // the page moved while it was open
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(top).toBe(0);
});

test("a neighbor read ahead is not kept when the read of that file itself fails", async () => {
  serveWalk();
  const served = vi.mocked(invoke).getMockImplementation()!;
  let reads = 0;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    // Read ahead once, then the stored copy becomes unreadable.
    if (
      command === "attachment_preview" &&
      (args as { id: string }).id === shot.id &&
      ++reads > 1
    )
      throw new Error("cannot read");
    return served(command, args);
  });
  vi.mocked(openPdf).mockResolvedValue(fakePdf(3).document);
  render(<Walk start={1} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  await screen.findByLabelText("Report: E2E report");
  await waitFor(() => expect(reads).toBe(1));
  fireEvent.click(screen.getByRole("button", { name: "Previous file" }));
  // The warm result shows the picture; the failed read replaces it with Retry.
  expect(await screen.findByRole("button", { name: "Retry" })).toBeTruthy();
  expect(screen.queryByRole("img", { name: "refund.png" })).toBeNull();
});

const held = { ...file, id: "held-1", quarantined: true };
function serveQuarantined(restore: () => Promise<unknown>) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "restore_attachment") return restore();
    if (command === "attachment_preview")
      return (args as { id: string }).id === held.id
        ? {
            attachment: held,
            status: "unsupported",
            media_type: null,
            message: "No media preview",
            can_open: true,
            usage: { total: 0, entries: [], legacy_drafts_pending: false },
          }
        : previews[(args as { id: string }).id];
    return null;
  });
}

test("a Restore that finishes after the viewer stepped to another file does not read that file again", async () => {
  let finish: () => void = () => {};
  const heldFirst: Attachment[] = [held, shot];
  serveQuarantined(
    () => new Promise((resolve) => (finish = () => resolve(held))),
  );
  function Pair() {
    const [at, setAt] = useState(0);
    return (
      <AttachmentPreview
        target={{ id: heldFirst[at]!.id, initial: heldFirst[at]! }}
        browse={{
          files: heldFirst,
          onSelect: (next) => setAt(heldFirst.indexOf(next)),
        }}
        onClose={() => {}}
      />
    );
  }
  render(<Pair />);
  fireEvent.click(await screen.findByRole("button", { name: "Restore file" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(
      "restore_attachment",
      expect.anything(),
    ),
  );
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  await screen.findByRole("img", { name: "refund.png" });
  const reads = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(
        ([command, args]) =>
          command === "attachment_preview" &&
          (args as { id: string }).id === shot.id,
      ).length;
  await waitFor(() => expect(reads()).toBeGreaterThan(0));
  const before = reads();
  await act(async () => finish());
  await act(async () => {});
  expect(reads()).toBe(before);
});

test("an action from an earlier visit to a file does not free the buttons of a later one", async () => {
  const finishes: Array<() => void> = [];
  const pair: Attachment[] = [held, shot];
  serveQuarantined(
    () => new Promise((resolve) => finishes.push(() => resolve(held))),
  );
  function Pair() {
    const [at, setAt] = useState(0);
    return (
      <AttachmentPreview
        target={{ id: pair[at]!.id, initial: pair[at]! }}
        browse={{
          files: pair,
          onSelect: (next) => setAt(pair.indexOf(next)),
        }}
        onClose={() => {}}
      />
    );
  }
  render(<Pair />);
  const restore = () =>
    screen.findByRole<HTMLButtonElement>("button", { name: "Restore file" });
  fireEvent.click(await restore());
  await waitFor(() => expect(finishes).toHaveLength(1));
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  await screen.findByRole("img", { name: "refund.png" });
  fireEvent.click(screen.getByRole("button", { name: "Previous file" }));
  // The same file again, a new visit: its own action starts.
  fireEvent.click(await restore());
  await waitFor(() => expect(finishes).toHaveLength(2));
  expect((await restore()).disabled).toBe(true);
  // The first visit's action ends while the second's is still running.
  await act(async () => finishes[0]!());
  await act(async () => {});
  expect((await restore()).disabled).toBe(true);
  await act(async () => finishes[1]!());
});

const runLog: Attachment = {
  ...file,
  id: "run-1",
  display_name: "e2e-run.log",
  original_filename: "e2e-run.log",
  size_bytes: 40_000_000,
};
const runText = Array.from({ length: 90 }, (_, line) =>
  line % 30 === 4 ? `line ${line} FAIL checkout` : `line ${line} ok`,
).join("\n");
function serveLog(readText = () => new TextEncoder().encode(runText)) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return (args as { id: string }).id === runLog.id
        ? {
            attachment: runLog,
            status: "unsupported",
            media_type: null,
            message: null,
            can_open: true,
            text_excerpt: { text: "line 0 ok", truncated: true },
            text: {
              total_bytes: 240 * 1024 * 1024,
              shown_bytes: 5 * 1024 * 1024,
              partial: true,
            },
            usage: { total: 0, entries: [], legacy_drafts_pending: false },
          }
        : previews[(args as { id: string }).id];
    if (command === "attachment_text") return readText();
    if (command === "attachment_text_first_line") return 1;
    return null;
  });
}

test("retrying a failed text preview keeps keyboard focus in the same file", async () => {
  const user = userEvent.setup();
  const readText = vi.fn(() => new TextEncoder().encode(runText));
  readText.mockImplementationOnce(() => {
    throw new Error("Synthetic preview read interrupted");
  });
  serveLog(readText);
  render(<AttachmentPreview target={{ id: runLog.id }} onClose={() => {}} />);

  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(screen.queryByText("Synthetic preview read interrupted")).toBeNull();
  retry.focus();
  await user.keyboard("{Enter}");
  await screen.findByRole("document", { name: "Text of e2e-run.log" });
  expect(readText).toHaveBeenCalledTimes(2);
  expect(document.activeElement).toBe(
    screen.getByRole("group", { name: "e2e-run.log, Log" }),
  );
});

test("a long log shows its scope and keeps Open and Export, and Find leaves browsing and Esc alone", async () => {
  const user = userEvent.setup();
  setPreference("attachmentDetails", false);
  serveLog();
  const files = [runLog, shot];
  const closed = vi.fn();
  function Browse() {
    const [shown, setShown] = useState(runLog);
    return (
      <AttachmentPreview
        target={{ id: shown.id, initial: shown }}
        browse={{ files, onSelect: setShown }}
        onClose={closed}
      />
    );
  }
  render(<Browse />);
  expect(
    await screen.findByText(
      "Showing the last 5 MB of 240 MB. Open it in its app for the rest.",
    ),
  ).toBeTruthy();
  // The original stays one action away.
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Open file" })
      .disabled,
  ).toBe(false);
  expect(screen.getByRole("button", { name: "Export file" })).toBeTruthy();
  const viewer = screen.getByRole("dialog");
  const stage = await screen.findByRole("group", {
    name: "e2e-run.log, Log, 1 of 2",
  });
  await waitFor(() => expect(document.activeElement).toBe(stage));

  // The scrolling text stage has one stop between the header and its controls.
  screen.getByRole("button", { name: "Close" }).focus();
  await user.tab();
  expect(document.activeElement).toBe(stage);
  await user.tab();
  expect(document.activeElement).toBe(
    within(stage).getByRole("button", { name: "Find" }),
  );
  await user.tab({ shift: true });
  expect(document.activeElement).toBe(stage);

  // ⌘F-style find: J and K are letters in the field, not file steps.
  fireEvent.keyDown(stage, { key: "/" });
  const field = await screen.findByRole("textbox", {
    name: "Find in the text",
  });
  fireEvent.change(field, { target: { value: "fail" } });
  await waitFor(() =>
    expect(within(stage).getByRole("status").textContent).toBe("1 of 3"),
  );
  fireEvent.keyDown(field, { key: "j" });
  expect(header().textContent).toContain("1 of 2");
  // Esc leaves Find first and keeps the viewer open.
  fireEvent.keyDown(field, { key: "Escape" });
  expect(
    screen.queryByRole("textbox", { name: "Find in the text" }),
  ).toBeNull();
  expect(closed).not.toHaveBeenCalled();
  await waitFor(() => expect(document.activeElement).toBe(stage));
  // Back on the stage, J walks to the next file, and K returns.
  fireEvent.keyDown(viewer, { key: "j" });
  expect(await screen.findByRole("img", { name: "refund.png" })).toBeTruthy();
  expect(header().textContent).toContain("2 of 2");
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "k" });
  expect(
    await screen.findByRole("document", { name: "Text of e2e-run.log" }),
  ).toBeTruthy();
});

test("the viewer's header takes none of the shell's controls", async () => {
  serveReport();
  render(
    <ShellSlotProvider
      nav={<button type="button">Open navigation</button>}
      crumb={<button type="button">Back to the graph</button>}
    >
      <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />
    </ShellSlotProvider>,
  );
  await screen.findByLabelText("Report: E2E report");
  expect(screen.queryByRole("button", { name: "Open navigation" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Back to the graph" }),
  ).toBeNull();
});

test("a selected image version compares without a banner and takes focus when History closes", async () => {
  setPreference("attachmentDetails", false);
  const user = userEvent.setup();
  const saved = "2026-12-01T12:00:00Z";
  const version = {
    filename: shot.original_filename,
    size_bytes: shot.size_bytes,
    saved_at: saved,
    first_saved_at: saved,
    author: null,
    label: null,
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview") return previews[shot.id];
    if (command === "attachment_history")
      return [
        { ...version, id: "latest", current: true },
        { ...version, id: "earlier", current: false, label: "Review version" },
      ];
    return null;
  });
  render(<AttachmentPreview target={{ id: shot.id }} onClose={() => {}} />);
  await screen.findByRole("img", { name: shot.display_name });
  await user.click(screen.getByRole("button", { name: "History" }));
  await user.click(
    await screen.findByRole("button", { name: /Review version/ }),
  );
  const compare = screen.getByRole<HTMLButtonElement>("button", {
    name: "Compare",
  });
  await waitFor(() => expect(compare.disabled).toBe(false));
  expect(screen.queryByText("Viewing Review version")).toBeNull();
  expect(screen.getAllByRole("button", { name: "Restore" })).toHaveLength(1);
  await user.click(compare);
  const comparison = screen.getByRole("group", { name: "Image comparison" });
  expect(within(comparison).getByText("Review version")).toBeTruthy();
  expect(within(comparison).getByText("Current version")).toBeTruthy();
  screen.getByRole("tab", { name: "History" }).focus();
  await user.keyboard("{Escape}");
  expect(
    screen.queryByRole("complementary", { name: "File history" }),
  ).toBeNull();
  expect(document.activeElement).toBe(comparison);
  await user.click(screen.getByRole("button", { name: "More actions" }));
  await user.click(screen.getByRole("menuitem", { name: "Back to current" }));
  expect(screen.queryByRole("group", { name: "Image comparison" })).toBeNull();
  expect(screen.queryByText(/Review version/)).toBeNull();
});

test("narrow managed viewers put file navigation in More", async () => {
  setPreference("attachmentDetails", false);
  const match = window.matchMedia.bind(window);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => ({
    ...match(query),
    matches: query === "(max-width: 879px)" || query === "(max-width: 520px)",
  }));
  serveWalk();
  const user = userEvent.setup();
  render(<Walk start={0} />);
  await user.click(screen.getByRole("button", { name: "Open file" }));
  await screen.findByRole("img", { name: shot.display_name });
  const viewer = within(screen.getByRole("dialog"));
  expect(viewer.queryByRole("group", { name: "Browse files" })).toBeNull();
  expect(viewer.getByRole("button", { name: "History" })).toBeTruthy();
  await user.click(viewer.getByRole("button", { name: "More actions" }));
  expect(
    screen
      .getByRole("menuitem", { name: "Previous file" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  await user.click(screen.getByRole("menuitem", { name: "Next file" }));
  await screen.findByLabelText("Report: E2E report");
});

test("the viewer’s More menu offers Details and the I shortcut switches from History", async () => {
  setPreference("attachmentDetails", false);
  serveWalk();
  const viewer = (id: string) => (
    <AttachmentPreview
      target={{ id }}
      onClose={() => {}}
      onReplace={async () => {}}
    />
  );
  const view = render(viewer(reportFile.id));
  await screen.findByLabelText("Report: E2E report");
  expect(screen.queryByRole("button", { name: "Details" })).toBeNull();
  fireEvent.pointerDown(screen.getByRole("button", { name: "More actions" }), {
    button: 0,
    ctrlKey: false,
  });
  const items = await screen.findAllByRole("menuitem");
  expect(items.length).toBeGreaterThan(1);
  for (const item of items) expect(item.querySelector("svg")).not.toBeNull();
  const detailsAction = screen.getByRole("menuitem", { name: "Show details" });
  expect(detailsAction.getAttribute("aria-keyshortcuts")).toBe("I");
  fireEvent.click(detailsAction);
  expect(screen.getByRole("complementary", { name: "Details" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "History" }));
  expect(screen.queryByRole("complementary", { name: "Details" })).toBeNull();
  fireEvent.keyDown(screen.getByRole("tab", { name: "History" }), { key: "i" });
  expect(
    screen.queryByRole("complementary", { name: "File history" }),
  ).toBeNull();
  expect(screen.getByRole("complementary", { name: "Details" })).toBeTruthy();

  const detailsTab = screen.getByRole("tab", { name: "Details" });
  detailsTab.focus();
  fireEvent.keyDown(detailsTab, { key: "ArrowLeft" });
  const historyTab = screen.getByRole("tab", { name: "History" });
  expect(document.activeElement).toBe(historyTab);
  fireEvent.keyDown(historyTab, { key: "Escape" });

  expect(
    screen.queryByRole("complementary", { name: "File history" }),
  ).toBeNull();
  expect(screen.queryByRole("complementary", { name: "Details" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("group", { name: /^E2E report,/ }),
  );

  view.rerender(viewer(shot.id));
  await screen.findByRole("img", { name: shot.display_name });
  expect(screen.getByRole("complementary", { name: "Details" })).toBeTruthy();

  view.unmount();
  render(viewer(reportFile.id));
  await screen.findByLabelText("Report: E2E report");
  expect(screen.getByRole("complementary", { name: "Details" })).toBeTruthy();
});

test("a damaged PDF sits in the centred block", async () => {
  servePdf();
  vi.mocked(openPdf).mockRejectedValue(new PdfUnreadable());
  render(<AttachmentPreview target={{ id: pdfFile.id }} onClose={() => {}} />);
  const title = await screen.findByText("Couldn’t show this PDF");
  expect(title.closest(".attachment-pdf-state")).not.toBeNull();
});

test("Esc in the Rename field cancels the rename and leaves the viewer open", async () => {
  servePdf();
  vi.mocked(openPdf).mockResolvedValue(fakePdf(2).document);
  const close = vi.fn();
  const user = userEvent.setup();
  render(<AttachmentPreview target={{ id: pdfFile.id }} onClose={close} />);
  await screen.findByRole("textbox", { name: "Page" });
  const more = screen.getByRole("button", { name: "More actions" });
  expect(more.getAttribute("aria-keyshortcuts")).toBe(".");
  more.focus();
  await user.keyboard(".");
  const rename = await screen.findByRole("menuitem", { name: "Rename…" });
  rename.focus();
  await user.keyboard("{Enter}");
  const name = await screen.findByRole("textbox", { name: "Display name" });
  expect(document.activeElement).toBe(name);
  expect(
    screen.getByRole("dialog", { name: pdfFile.display_name }),
  ).toBeTruthy();
  fireEvent.keyDown(name, { key: "j" });
  fireEvent.keyDown(name, { key: "Escape" });
  // The field goes, the viewer stays, and focus has somewhere to be.
  await waitFor(() =>
    expect(screen.queryByRole("textbox", { name: "Display name" })).toBeNull(),
  );
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(close).not.toHaveBeenCalled();
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "More actions" }),
    ),
  );
  // A second Esc, now outside the field, closes the viewer.
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("a report is not read until the storage has said it is on this computer", async () => {
  let answer: (value: unknown) => void = () => {};
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    // Even an existing local payload must wait for the storage answer.
    if (command === "attachment_availability")
      return new Promise((resolve) => (answer = resolve));
    if (command === "attachment_preview") return reportPreview;
    if (command === "open_html_preview") return reportSession;
    return null;
  });
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
    { storage: "controlled" },
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_availability", {
      ids: [reportFile.id],
    }),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_preview",
    expect.anything(),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "open_html_preview",
    expect.anything(),
  );
  expect(screen.queryByLabelText("Report: E2E report")).toBeNull();
  // Once it has, the file reads as it always did.
  await act(async () =>
    answer([{ id: reportFile.id, state: "downloaded", progress: null }]),
  );
  expect(await screen.findByLabelText("Report: E2E report")).toBeTruthy();
});

test("a preview that recovers after a download drops its old read error", async () => {
  let availability = "downloaded";
  let bytesPresent = false;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "sync_settings")
      return {
        desktop_name: "Desktop",
        device_code: "AB",
        poll_interval_secs: 30,
        attachment_download: "automatic",
      };
    if (command === "attachment_availability")
      return [{ id: reportFile.id, state: availability, progress: null }];
    if (command === "attachment_preview") {
      if (!bytesPresent) throw new Error("bytes pending");
      return reportPreview;
    }
    if (command === "open_html_preview") return reportSession;
    return null;
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentPreview
        target={{ id: reportFile.id, initial: reportFile }}
        onClose={() => {}}
      />
    </TestReads>,
    { storage: "controlled" },
  );
  await screen.findByText("Couldn't load the preview");
  availability = "not_downloaded";
  await act(async () => signal.change());
  await screen.findByRole("heading", { name: "Not downloaded" });
  availability = "downloaded";
  bytesPresent = true;
  await act(async () => signal.change());
  await screen.findByLabelText("Report: E2E report");
  expect(screen.queryByText(/Couldn't load the preview/)).toBeNull();
});

test("a successful preview read preserves a newer Open failure", async () => {
  let availability = "downloaded";
  let recovering = false;
  let recoveryRequested = false;
  let resolveRecovery!: (preview: typeof reportPreview) => void;
  const recovery = new Promise<typeof reportPreview>((resolve) => {
    resolveRecovery = resolve;
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return [{ id: reportFile.id, state: availability, progress: null }];
    if (command === "attachment_preview") {
      if (!recovering) return reportPreview;
      recoveryRequested = true;
      return recovery;
    }
    if (command === "open_html_preview") return reportSession;
    if (command === "open_attachment") throw new Error("could not open");
    return null;
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentPreview
        target={{ id: reportFile.id, initial: reportFile }}
        onClose={() => {}}
      />
    </TestReads>,
    { storage: "controlled" },
  );
  await screen.findByLabelText("Report: E2E report");
  availability = "downloading";
  await act(async () => signal.change());
  await screen.findByRole("heading", { name: "Downloading…" });
  availability = "downloaded";
  recovering = true;
  await act(async () => signal.change());
  await waitFor(() => expect(recoveryRequested).toBe(true));
  await screen.findByLabelText("Report: E2E report");
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  await screen.findByText("Couldn't open the file.");
  await act(async () => resolveRecovery(reportPreview));
  expect(screen.getByText("Couldn't open the file.")).toBeTruthy();
});

test("a viewer opened with the mouse returns focus to the card that was pressed, though WebKit never focused it", async () => {
  serveWalk();
  function Card() {
    const [open, setOpen] = useState(false);
    return (
      <main tabIndex={-1} data-testid="panel">
        <button type="button" onClick={() => setOpen(true)}>
          Open the card
        </button>
        {open && (
          <AttachmentPreview
            target={{ id: shot.id }}
            onClose={() => setOpen(false)}
          />
        )}
      </main>
    );
  }
  render(<Card />);
  const card = screen.getByRole("button", { name: "Open the card" });
  // WebKit: the press takes no focus itself; the panel around the card gets it.
  fireEvent.pointerDown(card);
  screen.getByTestId("panel").focus();
  fireEvent.click(card);
  expect(document.activeElement).not.toBe(card);
  await screen.findByRole("img", { name: "refund.png" });
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(document.activeElement).toBe(card);
});

test("after Next is clicked with the mouse the stage has focus again, so the reading keys work", async () => {
  serveWalk();
  render(<Walk start={0} />);
  fireEvent.click(screen.getByRole("button", { name: "Open file" }));
  await screen.findByRole("img", { name: "refund.png" });
  // WebKit does not focus the button it clicks: focus is left on the viewer.
  screen.getByRole("dialog").focus();
  fireEvent.click(screen.getByRole("button", { name: "Next file" }));
  const stage = await screen.findByRole("group", {
    name: /^E2E report, .*2 of 4$/,
  });
  await waitFor(() => expect(document.activeElement).toBe(stage));
});

const bundleFile = {
  ...reportFile,
  id: "bundle-1",
  display_name: "Mock screens",
  original_filename: "screens.zip",
};
const bundlePreview = {
  ...reportPreview,
  attachment: bundleFile,
  html: false,
  text_excerpt: null,
};

test("a ZIP with web pages opens in the HTML sandbox and offers checked archive contents", async () => {
  const pages = ["index.html", "screens/detail.htm"];
  const bundleSession = { ...reportSession, pages };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return {
        ...bundlePreview,
        html_bundle: { default_entry: "index.html", pages },
      };
    if (command === "open_html_preview") return bundleSession;
    if (command === "attachment_file_view") {
      const revision = "1".repeat(64);
      if (args && "entry" in args) {
        expect(args).toMatchObject({ entry: "notes.txt", revision });
        return { view: { kind: "text", text: "Report notes" } };
      }
      return {
        view: { kind: "archive", entries: [{ path: "notes.txt", size: 12 }] },
        archive_revision: revision,
      };
    }
    return null;
  });
  render(
    <AttachmentPreview target={{ id: bundleFile.id }} onClose={() => {}} />,
  );

  const frame = await screen.findByLabelText("Report: Mock screens");
  expect(frame.getAttribute("src")).toBe(bundleSession.url);
  expect(screen.getByText("HTML bundle · 2 pages")).toBeTruthy();
  expect(
    screen.getByText("Isolated sandbox · Interactive & online"),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "View archive" }));
  fireEvent.click(await screen.findByRole("button", { name: /notes.txt/ }));
  expect(await screen.findByText("Report notes")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "View report" }));
  expect(await screen.findByLabelText("Report: Mock screens")).toBeTruthy();
});

test.each([
  {
    status: "unsupported",
    message: null,
    sentence: "ticketd can't show what's inside a ZIP archive.",
  },
  {
    status: "invalid_archive",
    message: "This ZIP archive is damaged or uses an unsupported format.",
    sentence: "This ZIP archive is damaged or uses an unsupported format.",
  },
  {
    status: "too_large",
    message: "This ZIP archive exceeds the 100 MiB uncompressed preview limit.",
    sentence:
      "This ZIP archive exceeds the 100 MiB uncompressed preview limit.",
  },
])(
  "a ZIP in the $status state keeps Open and Export available",
  async ({ status, message, sentence }) => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "attachment_workspace_id") return "workspace";
      if (command === "attachment_preview")
        return {
          ...bundlePreview,
          status,
          message,
        };
      return null;
    });
    render(
      <AttachmentPreview target={{ id: bundleFile.id }} onClose={() => {}} />,
    );
    const card = await screen.findByRole("region", {
      name: "File information",
    });
    expect(
      within(card).getByText((text) => text.startsWith(sentence)),
    ).toBeTruthy();
    expect(
      within(card).getByRole("button", { name: "Export…" }),
    ).toHaveProperty("disabled", false);
    expect(screen.getByRole("button", { name: "Open file" })).toHaveProperty(
      "disabled",
      false,
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "open_html_preview",
      expect.anything(),
    );
  },
);

test.each([
  [
    "invalid_archive",
    "This ZIP archive is damaged or uses an unsupported format.",
    "This ZIP archive is damaged or uses an unsupported format.",
  ],
  [
    "too_large",
    "This ZIP archive exceeds the 100 MiB uncompressed preview limit.",
    "This ZIP archive exceeds the 100 MiB uncompressed preview limit.",
  ],
])(
  "deferred ZIP validation restores the %s file fallback",
  async (status, message, sentence) => {
    const calls = vi.mocked(invoke);
    calls.mockImplementation(async (command) => {
      if (command === "attachment_workspace_id") return "workspace";
      if (command === "attachment_preview")
        return { ...bundlePreview, html_bundle_pending: true };
      if (command === "open_html_preview")
        return { archive_status: status, message };
      return null;
    });
    render(
      <AttachmentPreview target={{ id: bundleFile.id }} onClose={() => {}} />,
    );
    const card = await screen.findByRole("region", {
      name: "File information",
    });
    expect(
      within(card).getByText((text) => text.startsWith(sentence)),
    ).toBeTruthy();
    expect(
      within(card).getByRole("button", { name: "Export…" }),
    ).toHaveProperty("disabled", false);
    expect(screen.getByRole("button", { name: "Open file" })).toHaveProperty(
      "disabled",
      false,
    );
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    expect(screen.queryByLabelText("Report: Mock screens")).toBeNull();
    expect(
      calls.mock.calls.filter(([command]) => command === "open_html_preview"),
    ).toHaveLength(1);
  },
);

test("a ZIP without web pages lists its files and opens a checked member", async () => {
  const revision = "1".repeat(64);
  const calls = vi.mocked(invoke);
  calls.mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return { ...bundlePreview, html_bundle_pending: true };
    if (command === "open_html_preview")
      return { archive_status: "unsupported", message: null };
    if (command === "attachment_file_view") {
      if (args && "entry" in args) {
        expect(args).toEqual({
          workspace: "workspace",
          id: bundleFile.id,
          drive: false,
          entry: "files/notes.txt",
          revision,
        });
        return {
          view: { kind: "text", text: "Read from the checked archive" },
        };
      }
      return {
        view: {
          kind: "archive",
          entries: [{ path: "files/notes.txt", size: 29 }],
        },
        archive_revision: revision,
      };
    }
    return null;
  });
  render(
    <AttachmentPreview target={{ id: bundleFile.id }} onClose={() => {}} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /files\/notes.txt/ }),
  );
  expect(await screen.findByText("Read from the checked archive")).toBeTruthy();
});

test("a deferred ZIP can retry a failed live preview open", async () => {
  const open = vi
    .fn()
    .mockRejectedValueOnce(new Error("Listener unavailable"))
    .mockResolvedValueOnce({ ...reportSession, pages: ["index.html"] });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_preview")
      return { ...bundlePreview, html_bundle_pending: true };
    if (command === "open_html_preview") return open();
    return null;
  });
  render(
    <AttachmentPreview target={{ id: bundleFile.id }} onClose={() => {}} />,
  );

  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(screen.queryByRole("region", { name: "File information" })).toBeNull();
  fireEvent.click(retry);
  const frame = await screen.findByLabelText("Report: Mock screens");
  expect(frame.getAttribute("src")).toBe(reportSession.url);
  expect(open).toHaveBeenCalledTimes(2);
});

test("an omitted File waits for known-ID recovery and a fresh local storage answer", async () => {
  let registered = false;
  const storageReads: string[] = [];
  let finishStorage!: (answer: unknown[]) => void;
  const registeredStorage = new Promise<unknown[]>((resolve) => {
    finishStorage = resolve;
  });
  const calls = vi.mocked(invoke);
  calls.mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability") {
      storageReads.push(registered ? "registered" : "omitted");
      return registered ? registeredStorage : [];
    }
    if (command === "inspect_attachment") {
      registered = true;
      return reportFile;
    }
    if (command === "attachment_preview") return reportPreview;
    if (command === "open_html_preview") return reportSession;
    return null;
  });
  render(
    <AttachmentPreview target={{ id: reportFile.id }} onClose={() => {}} />,
    {
      storage: "controlled",
    },
  );

  await waitFor(() => expect(storageReads).toEqual(["omitted", "registered"]));
  expect(
    calls.mock.calls.some(
      ([command, args]) =>
        command === "inspect_attachment" &&
        (args as { id?: string } | undefined)?.id === reportFile.id,
    ),
  ).toBe(true);
  expect(screen.queryByText("On this computer")).toBeNull();
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Open file" })
      .disabled,
  ).toBe(true);
  expect(
    calls.mock.calls.some(([command]) => command === "attachment_preview"),
  ).toBe(false);
  expect(
    calls.mock.calls.some(([command]) => command === "download_attachment"),
  ).toBe(false);

  await act(async () =>
    finishStorage([{ id: reportFile.id, state: "downloaded", progress: null }]),
  );
  expect(await screen.findByLabelText("Report: E2E report")).toBeTruthy();
  expect(screen.getByText("On this computer")).toBeTruthy();
});
