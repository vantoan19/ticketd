// @vitest-environment jsdom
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
import { afterEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { Attachment, AttachmentHome } from "@/lib/api/attachments";
import { setPreference } from "@/lib/preferences";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { Visibility } from "@/lib/workspace-reads";
import { AttachmentLibrary } from "./AttachmentLibrary";
import { AttachmentPreview, AttachmentPreviewPane } from "./AttachmentPreview";
import { readCardPreview } from "./card-preview";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string) => path,
}));

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
  vi.resetAllMocks();
});

const file = {
  id: "screen",
  display_name: "Preview screenshot",
  original_filename: "screen.png",
  kind: "local_snapshot",
  locator: "screen/bytes/screen.png",
  size_bytes: 1024,
} satisfies Attachment;

const ticket = {
  kind: "ticket",
  id: "ticket",
  reference: "T-KQ12",
  title: "Review this change",
  status: "In review",
  plan: null,
} satisfies AttachmentHome;

const releaseDocument = {
  kind: "document",
  id: "document",
  title: "Release measurements",
  plan: null,
  spec: false,
} satisfies AttachmentHome;

function serveFile(
  home: AttachmentHome,
  attachment: Attachment = file,
  state: {
    family: "image" | "pdf";
    status: string;
    media_type: string | null;
    picture?: { width: number; height: number };
    can_open: boolean;
  } = {
    family: "image",
    status: "available",
    media_type: "image/png",
    can_open: true,
  },
) {
  const row = {
    attachment,
    family: state.family,
    home,
    used_in: 1,
    legacy_drafts_pending: false,
    pdf_pages: null,
    opened: true,
    last_opened_at: "2026-11-28T00:00:00.000Z",
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_tags") return [];
    if (command === "current_work_attachments")
      return {
        groups: [{ plan: null, files: [row] }],
        current: 1,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (
      command === "attachment_home_set" ||
      command === "attachment_contact_sheet"
    )
      return [row];
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "search_attachments")
      return [
        {
          attachment,
          related: true,
          usage: {
            eligible: false,
            protections: [],
            legacy_drafts_pending: false,
          },
        },
      ];
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "record_attachment_open") return "2026-11-28T09:00:00.000Z";
    if (command === "attachment_preview")
      return {
        attachment,
        home,
        ...state,
        message: null,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    if (command === "open_attachment") return;
    throw new Error(`Unexpected ${command}`);
  });
  return row;
}

test.each([
  { home: ticket, label: ticket.reference },
  { home: releaseDocument, label: releaseDocument.title },
])(
  "the wide file pane starts with the $label contact sheet control",
  async ({ home, label }) => {
    setPreference("openFiles", "split");
    serveFile(home);
    render(<AttachmentLibrary />, { wrapper: TestReads });
    fireEvent.click(
      await screen.findByRole("button", { name: file.display_name }),
    );
    const pane = screen.getByRole("region", { name: "File preview" });
    const origin = await within(pane).findByRole("button", { name: label });
    expect(
      within(pane).queryByRole("button", { name: "Back to Files" }),
    ).toBeNull();
    const heading = within(pane).getByRole("heading", {
      name: file.display_name,
    });
    expect(
      origin.compareDocumentPosition(heading) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    if ("status" in home)
      expect(within(pane).getByRole("img", { name: home.status })).toBeTruthy();
    fireEvent.click(origin);
    const sheet = screen.getByRole("region", { name: "Contact sheet" });
    expect(
      await within(sheet).findByRole("heading", { name: home.title }),
    ).toBeTruthy();
    expect(
      await within(sheet).findByRole("button", { name: file.display_name }),
    ).toBeTruthy();
  },
);

test("Open viewer preserves the selected Files row and its scroll position", async () => {
  setPreference("openFiles", "split");
  serveFile(ticket);
  const user = userEvent.setup();
  render(<AttachmentLibrary />, { wrapper: TestReads });
  const files = screen.getByRole("region", { name: "Files" });
  const row = await within(files).findByRole("button", {
    name: file.display_name,
  });
  await user.click(row);
  const scroll = files.querySelector(".attachment-list-scroll")!;
  scroll.scrollTop = 160;
  const pane = screen.getByRole("region", { name: "File preview" });
  expect(
    within(pane).getByRole("button", { name: "View full width" }),
  ).toBeTruthy();
  const opener = within(pane).getByRole("button", { name: "Open viewer" });
  opener.focus();
  await user.keyboard("{Enter}");
  const viewer = await screen.findByRole("dialog", { name: file.display_name });
  await within(viewer).findByRole("img", { name: file.display_name });
  expect(document.activeElement).toBe(
    within(viewer).getByRole("group", { name: /preview screenshot/i }),
  );

  await user.keyboard("{Escape}");

  await waitFor(() => expect(document.activeElement).toBe(opener));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(row.getAttribute("aria-current")).toBe("true");
  expect(scroll.scrollTop).toBe(160);
});

test("the Files split preview can merge its selected file and undo the merge", async () => {
  setPreference("openFiles", "split");
  serveFile(ticket);
  const target = {
    ...file,
    id: "newer",
    display_name: "Newer screenshot",
    locator: "newer/bytes/screen.png",
  } satisfies Attachment;
  const receipt = {
    source_id: file.id,
    target_id: target.id,
    revision_id: "merged-version",
    workspace_generation: "workspace",
  };
  const bridge = vi.mocked(invoke);
  const serve = bridge.getMockImplementation()!;
  let merged = false;
  bridge.mockImplementation(async (command, args) => {
    if (
      command === "search_attachments" &&
      args &&
      "includeOwner" in args &&
      args.includeOwner
    ) {
      return [
        {
          attachment: target,
          related: false,
          usage: {
            eligible: false,
            protections: [],
            legacy_drafts_pending: false,
          },
        },
      ];
    }
    if (command === "merge_attachment") {
      merged = true;
      return receipt;
    }
    if (command === "undo_attachment_merge") {
      merged = false;
      return;
    }
    if (command === "attachment_preview" && merged) {
      const preview = (await serve(command, args)) as object;
      return { ...preview, merged_into: target.id };
    }
    return serve(command, args);
  });
  const user = userEvent.setup();
  render(<AttachmentLibrary />, { wrapper: TestReads });
  const row = await screen.findByRole("button", { name: file.display_name });
  await user.click(row);
  const pane = screen.getByRole("region", { name: "File preview" });
  await within(pane).findByRole("img", { name: file.display_name });
  await user.click(within(pane).getByRole("button", { name: "More actions" }));
  await user.click(
    await screen.findByRole("menuitem", { name: "Merge into another file…" }),
  );
  const dialog = await screen.findByRole("dialog", {
    name: "Merge into another file",
  });
  await user.click(
    await within(dialog).findByRole("radio", { name: /Newer screenshot/ }),
  );
  expect(bridge).not.toHaveBeenCalledWith(
    "merge_attachment",
    expect.anything(),
  );
  await user.click(within(dialog).getByRole("button", { name: "Merge" }));
  await screen.findByText("Merged 1 file into Newer screenshot");
  expect(bridge).toHaveBeenCalledWith("merge_attachment", {
    source: file.id,
    target: target.id,
    requestId: expect.any(String),
  });
  await user.click(screen.getByRole("button", { name: "Undo" }));
  expect(bridge).toHaveBeenCalledWith("undo_attachment_merge", {
    merge: receipt,
  });
  expect(row.getAttribute("aria-current")).toBe("true");
  expect(
    within(pane).getByRole("heading", { name: file.display_name }),
  ).toBeTruthy();
});

test("the split pane viewer can browse the home once a pending file set arrives", async () => {
  setPreference("openFiles", "split");
  const row = serveFile(ticket);
  const second = { ...file, id: "second", display_name: "Second image" };
  const home = deferred<Array<typeof row>>();
  const read = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_home_set") return home.promise;
    const result = await read(command, args);
    if (
      command === "attachment_preview" &&
      args &&
      "id" in args &&
      args.id === second.id
    )
      return { ...(result as object), attachment: second };
    return result;
  });

  const user = userEvent.setup();
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await user.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  const pane = screen.getByRole("region", { name: "File preview" });
  await user.click(within(pane).getByRole("button", { name: "Open viewer" }));
  const viewer = await screen.findByRole("dialog", { name: file.display_name });

  home.resolve([row, { ...row, attachment: second }]);
  await user.click(
    await within(viewer).findByRole("button", { name: "Next file" }),
  );
  expect(
    await screen.findByRole("dialog", { name: second.display_name }),
  ).toBeTruthy();
  await user.keyboard("k");
  expect(
    await screen.findByRole("dialog", { name: file.display_name }),
  ).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(
    within(pane).getByRole("heading", { name: file.display_name }),
  ).toBeTruthy();
});

test("the file pane keeps its accessible name while Rename is open", async () => {
  serveFile(ticket);
  render(
    <AttachmentPreviewPane
      file={file}
      renameRequest={1}
      onClose={() => {}}
      onChanged={() => {}}
    />,
  );
  const pane = await screen.findByRole("region", { name: file.display_name });
  const input = within(pane).getByRole("textbox", { name: "Display name" });
  expect(input.ownerDocument.activeElement).toBe(input);
});

test("a picture its thumbnail showed appears before the file is read again", async () => {
  serveFile(ticket);
  // What the file's row read for its thumbnail.
  await readCardPreview("workspace", file.id, file.locator);
  const bridge = vi.mocked(invoke);
  const answer = bridge.getMockImplementation()!;
  const again = deferred<unknown>();
  bridge.mockImplementation((command, args) =>
    command === "attachment_preview" ? again.promise : answer(command, args),
  );
  render(
    <AttachmentPreviewPane
      file={file}
      onClose={() => {}}
      onChanged={() => {}}
    />,
  );
  const picture = await screen.findByRole("img", { name: file.display_name });
  // The thumbnail's answer only fills the wait: the open still reads the file.
  expect(bridge).toHaveBeenLastCalledWith("attachment_preview", {
    workspace: "workspace",
    id: file.id,
  });
  // Its bytes are gone by now. Only the answer knows why, so nothing is said before it.
  fireEvent.error(picture);
  expect(screen.queryByRole("img", { name: file.display_name })).toBeNull();
  expect(screen.queryByText(/^Couldn/)).toBeNull();
  again.resolve({
    attachment: file,
    status: "unavailable",
    media_type: null,
    message: null,
    can_open: false,
    usage: { total: 0, entries: [], legacy_drafts_pending: false },
  });
  await screen.findByText("Couldn’t read this file");
  expect(screen.queryByText(/^Couldn.t show/)).toBeNull();
});

test("a failed check of the Workspace id says nothing over an open file", async () => {
  serveFile(ticket);
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentPreviewPane
        file={file}
        onClose={() => {}}
        onChanged={() => {}}
      />
    </TestReads>,
  );
  await screen.findByRole("img", { name: file.display_name });
  const bridge = vi.mocked(invoke);
  const answer = bridge.getMockImplementation()!;
  bridge.mockClear();
  bridge.mockImplementation((command, args) =>
    command === "attachment_workspace_id"
      ? Promise.reject(new Error("The database is busy"))
      : answer(command, args),
  );
  await act(async () => signal.change());
  expect(bridge).toHaveBeenCalledWith("attachment_workspace_id");
  expect(screen.queryByText(/load the preview/)).toBeNull();
  expect(screen.getByRole("img", { name: file.display_name })).toBeTruthy();
});

test("opening another file does not ask again which Workspace it is in", async () => {
  serveFile(ticket);
  const pane = (shown: Attachment) => (
    <AttachmentPreviewPane
      file={shown}
      onClose={() => {}}
      onChanged={() => {}}
    />
  );
  const view = render(pane(file));
  await screen.findByRole("img", { name: file.display_name });
  const other = {
    ...file,
    id: "other",
    display_name: "Another screenshot",
    locator: "other/bytes/screen.png",
  };
  serveFile(ticket, other);
  view.rerender(pane(other));
  await screen.findByRole("img", { name: other.display_name });
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "attachment_workspace_id"),
  ).toHaveLength(1);
});

test("the file pane records one open while retrying the same file", async () => {
  serveFile(ticket, file, {
    family: "image",
    status: "unavailable",
    media_type: null,
    can_open: false,
  });
  render(
    <AttachmentPreviewPane
      file={file}
      onClose={() => {}}
      onChanged={() => {}}
    />,
  );
  const retry = await screen.findByRole("button", { name: "Retry" });
  const open = { workspace: "workspace", id: file.id };
  const bridge = vi.mocked(invoke);
  await waitFor(() => {
    expect(bridge).toHaveBeenCalledWith("record_attachment_open", open);
  });
  const visit = bridge.mock.calls.findIndex(
    ([command]) => command === "record_attachment_open",
  );
  await expect(bridge.mock.results[visit]?.value).resolves.toBe(
    "2026-11-28T09:00:00.000Z",
  );

  retry.focus();
  fireEvent.click(retry);
  await waitFor(() => {
    expect(
      bridge.mock.calls.filter(([command]) => command === "attachment_preview"),
    ).toHaveLength(2);
  });
  await screen.findByRole("button", { name: "Retry" });
  expect(document.activeElement).toBe(
    screen.getByRole("group", { name: /Preview screenshot/ }),
  );
  expect(
    bridge.mock.calls.filter(
      ([command]) => command === "record_attachment_open",
    ),
  ).toEqual([["record_attachment_open", open]]);
});

test("a stale row home stops showing once the loaded preview has no home", async () => {
  let resolvePreview!: (response: unknown) => void;
  const pending = new Promise((resolve) => {
    resolvePreview = resolve;
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_preview") return pending;
    return null;
  });
  render(
    <AttachmentPreviewPane
      file={file}
      initialHome={ticket}
      onOpenHome={() => {}}
      onClose={() => {}}
      onChanged={() => {}}
    />,
  );
  expect(screen.getByRole("button", { name: ticket.reference })).toBeTruthy();
  await act(async () =>
    resolvePreview({
      attachment: file,
      home: null,
      status: "available",
      media_type: "image/png",
      can_open: true,
      message: null,
      usage: { total: 0, entries: [], legacy_drafts_pending: false },
    }),
  );
  expect(
    await screen.findByRole("img", { name: file.display_name }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: ticket.reference })).toBeNull();
});

test("a narrow Files pane folds Details away until it is asked for", async () => {
  setPreference("attachmentDetails", true);
  serveFile(ticket);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(600);
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  const pane = screen.getByRole("region", { name: file.display_name });
  await within(pane).findByRole("img", { name: file.display_name });
  expect(
    within(pane).queryByRole("complementary", { name: "Details" }),
  ).toBeNull();

  fireEvent.keyDown(within(pane).getByRole("heading"), { key: "i" });
  expect(
    within(pane).getByRole("complementary", { name: "Details" }),
  ).toBeTruthy();
});

test("closing Details with its X keeps the keyboard in the file", async () => {
  setPreference("attachmentDetails", true);
  serveFile(ticket);
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  const pane = screen.getByRole("region", { name: file.display_name });
  fireEvent.click(
    await within(pane).findByRole("button", { name: "Close details" }),
  );
  expect(pane.contains(document.activeElement)).toBe(true);
});

test("I opens Details, and Files and the viewer remember the same choice", async () => {
  setPreference("attachmentDetails", false);
  serveFile(ticket);
  const library = render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  const pane = screen.getByRole("region", { name: file.display_name });
  await within(pane).findByRole("img", { name: file.display_name });
  expect(
    within(pane).queryByRole("complementary", { name: "Details" }),
  ).toBeNull();

  fireEvent.keyDown(within(pane).getByRole("heading"), { key: "i" });
  const details = within(pane).getByRole("complementary", { name: "Details" });
  expect(within(details).getByText("screen.png")).toBeTruthy();
  expect(
    within(pane)
      .getByRole("button", { name: "Details" })
      .getAttribute("aria-pressed"),
  ).toBe("true");

  library.unmount();
  const viewer = render(
    <AttachmentPreview target={{ id: file.id }} onClose={() => {}} />,
    { wrapper: TestReads },
  );
  await screen.findByRole("dialog", { name: file.display_name });
  expect(screen.getByRole("complementary", { name: "Details" })).toBeTruthy();
  const detailsTab = screen.getByRole("tab", { name: "Details" });
  detailsTab.focus();
  fireEvent.keyDown(detailsTab, { key: "ArrowLeft" });
  expect(document.activeElement).toBe(
    screen.getByRole("tab", { name: "History" }),
  );
  fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
  expect(document.activeElement).toBe(
    screen.getByRole("tab", { name: "Details" }),
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "More actions" }), {
    key: "ArrowDown",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Hide details" }),
  );
  expect(screen.queryByRole("complementary", { name: "Details" })).toBeNull();

  viewer.unmount();
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  const reopened = await screen.findByRole("region", {
    name: file.display_name,
  });
  await within(reopened).findByRole("img", { name: file.display_name });
  expect(
    within(reopened).queryByRole("complementary", { name: "Details" }),
  ).toBeNull();
});

test("the file pane says what to choose before anything is open", async () => {
  serveFile(ticket);
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await screen.findByRole("button", { name: file.display_name });
  expect(
    screen.getByText("Choose a file, or a stack to see it as a contact sheet."),
  ).toBeTruthy();
});

test("picture Details give the image dimensions with its type", async () => {
  setPreference("attachmentDetails", true);
  serveFile(ticket);
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  const picture = await screen.findByRole("img", { name: file.display_name });
  Object.defineProperties(picture, {
    naturalWidth: { value: 1440 },
    naturalHeight: { value: 900 },
  });
  fireEvent.load(picture);
  const details = screen.getByRole("complementary", { name: "Details" });
  expect(within(details).getByText("PNG image · 1440 × 900 px")).toBeTruthy();
});

test("picture Details give the dimensions of the content that replaced a turned photo", async () => {
  setPreference("attachmentDetails", true);
  const picture = (width: number, height: number) => ({
    family: "image" as const,
    status: "available",
    media_type: "image/png",
    can_open: true,
    picture: { width, height },
  });
  const load = async (width: number, height: number, source = "") => {
    const image = await screen.findByRole("img", { name: file.display_name });
    await waitFor(() => expect(image.getAttribute("src")).toContain(source));
    Object.defineProperties(image, {
      naturalWidth: { value: width, configurable: true },
      naturalHeight: { value: height, configurable: true },
    });
    fireEvent.load(image);
  };
  const page = (hidden: boolean) => (
    <Visibility hidden={hidden}>
      <AttachmentLibrary />
    </Visibility>
  );
  serveFile(ticket, file, picture(1440, 900));
  const { rerender } = render(page(false), { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  await load(900, 1440);
  const details = screen.getByRole("complementary", { name: "Details" });
  expect(within(details).getByText("PNG image · 900 × 1440 px")).toBeTruthy();

  rerender(page(true));
  const payload = "00000000-0000-4000-8000-000000000001";
  const replaced = { ...file, locator: `revision-${payload}/bytes/screen.png` };
  serveFile(ticket, replaced, picture(1200, 800));
  rerender(page(false));
  await load(1200, 800, payload);
  expect(
    await within(details).findByText("PNG image · 1200 × 800 px"),
  ).toBeTruthy();
});

test("Files offers the available Open and Copy link when a file is too large to preview", async () => {
  setPreference("attachmentDetails", false);
  const oversized = {
    ...file,
    display_name: "Release report",
    original_filename: "release.pdf",
    size_bytes: 120 * 1024 * 1024,
  };
  serveFile(ticket, oversized, {
    family: "pdf",
    status: "too_large",
    media_type: null,
    can_open: true,
  });
  const user = userEvent.setup();
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await user.click(
    await screen.findByRole("button", { name: "Release report" }),
  );
  const pane = screen.getByRole("region", { name: "Release report" });
  const card = await within(pane).findByRole("region", {
    name: "File information",
  });
  expect(
    within(card).getByText(
      "This file is too large to preview (120 MB). Open it in its app or export a copy.",
    ),
  ).toBeTruthy();
  expect(within(card).getByText("release.pdf")).toBeTruthy();
  expect(within(card).getByRole("button", { name: "Export…" })).toHaveProperty(
    "disabled",
    false,
  );

  await user.click(within(card).getByRole("button", { name: "Copy link" }));
  expect(await navigator.clipboard.readText()).toBe(
    "<ticketd://attachment/workspace/screen>",
  );

  await user.click(within(pane).getByRole("button", { name: "Open file" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("open_attachment", {
      id: oversized.id,
    }),
  );
});
