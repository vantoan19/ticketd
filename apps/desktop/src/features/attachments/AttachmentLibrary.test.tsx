import {
  attachmentBrowseFixture,
  bridgeDefault,
  mockFileViewReads,
} from "@/test/bridge-defaults";
import { revealFailureDetails } from "@/test/failure-details";
// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { IDBFactory } from "fake-indexeddb";
import { Kept } from "@/components/layout/Kept";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";
import { AttachmentCleanup } from "./AttachmentCleanup";
import { SettingsNavigation } from "@/lib/settings-navigation";

/** Opens a Radix menu the way a pointer does. */
async function openMenu(name: string) {
  const trigger = await screen.findByRole("button", { name });
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
  await screen.findByRole("menu");
}

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

test("opens duplicate review from the library actions without merging on Cancel", async () => {
  const row = attachmentBrowseFixture(
    {
      id: "home",
      display_name: "Retry banner",
      original_filename: "banner.png",
      size_bytes: 22,
      kind: "local_snapshot",
      locator: "home/bytes/banner.png",
    },
    "image",
  );
  mockFileViewReads(async (command) => {
    if (command === "browse_attachments") return [row];
    if (command === "duplicate_attachment_groups") return [];
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Retry banner" });
  await openMenu("More library actions");
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Find duplicate files…" }),
  );
  const dialog = await screen.findByRole("dialog", {
    name: "Possible duplicates",
  });
  await within(dialog).findByText("No possible duplicates.");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(screen.getByRole("button", { name: "Retry banner" })).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "merge_duplicate_attachment_group",
    expect.anything(),
  );
});

test("discovery identifies uploaded copies without opening each preview", async () => {
  mockFileViewReads(async (command) => {
    if (command === "browse_attachments")
      return [
        attachmentBrowseFixture(
          {
            id: "uploaded",
            display_name: "Uploaded trace",
            original_filename: "trace.txt",
            size_bytes: 9,
            kind: "external_reference",
            locator: "drive:account:file",
            uploaded_copy: true,
          },
          "text",
        ),
      ];
    throw new Error(`Unexpected ${command}`);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Uploaded trace" });
  expect(screen.getByText(/Uploaded copy/)).toBeTruthy();
  expect(screen.queryByText(/External reference/)).toBeNull();
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_preview",
    expect.anything(),
  );
});

test("explicit local cleanup reviews protections and restores quarantine", async () => {
  let quarantined = false;
  const file = {
    id: "stable",
    display_name: "Unused trace",
    original_filename: "trace.txt",
    size_bytes: 9,
    kind: "local_snapshot",
    locator: "stable/bytes/trace.txt",
    added_at: "2026-11-04T10:00:00Z",
  };
  mockFileViewReads(async (command, args) => {
    const attachment = { ...file, quarantined };
    if (command === "browse_attachments") {
      const inQuarantine = args && "quarantined" in args && args.quarantined;
      return Boolean(inQuarantine) === quarantined
        ? [attachmentBrowseFixture(attachment, "text")]
        : [];
    }
    if (command === "attachment_browse_counts")
      return {
        all: 1,
        pictures: 0,
        pdfs: 0,
        reports: 0,
        text: 1,
        archives: 0,
        video: 0,
        quarantined: Number(quarantined),
      };
    if (command === "attachment_cleanup_reviews")
      return [
        {
          attachment,
          eligible: true,
          reason: "Unused local snapshot",
          usage: {
            eligible: true,
            legacy_drafts_pending: false,
            protections: [],
          },
        },
        {
          attachment: { ...file, id: "protected", display_name: "Draft trace" },
          eligible: false,
          reason: "Protected by recoverable draft",
          usage: {
            eligible: false,
            legacy_drafts_pending: false,
            protections: [
              {
                kind: "draft",
                owner: "draft",
                ticket_id: null,
                trashed: false,
              },
            ],
          },
        },
      ].reverse();
    if (command === "quarantine_attachment") {
      quarantined = true;
      return { ...file, quarantined };
    }
    if (command === "restore_attachment") {
      quarantined = false;
      return { ...file, quarantined };
    }
    throw new Error(`Unexpected ${command}`);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Unused trace" });
  await openMenu("More library actions");
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Clean up unused files…" }),
  );
  await screen.findByRole("dialog", { name: "Clean up unused files" });
  await screen.findByRole("checkbox", { name: "Select Unused trace" });
  const protections = screen.getByRole("button", {
    name: /^Protected\s*1$/,
  });
  expect(protections.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(protections);
  expect(screen.getByText("In an unsaved draft")).toBeTruthy();
  expect(screen.queryByText("Protected by recoverable draft")).toBeNull();
  expect(
    screen.getByRole("checkbox", { name: "Select Draft trace" }),
  ).toHaveProperty("disabled", true);
  expect(
    screen
      .getByRole("checkbox", { name: "Select Unused trace" })
      .compareDocumentPosition(
        screen.getByRole("checkbox", { name: "Select Draft trace" }),
      ) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  fireEvent.click(
    screen.getByRole("checkbox", { name: "Select Unused trace" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Move to quarantine" }));
  // The status line says what moved and offers Undo.
  await screen.findByText("Moved Unused trace to quarantine");
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  await openMenu("More library actions");
  fireEvent.click(screen.getByRole("menuitem", { name: /^Quarantine\s*1$/ }));
  await screen.findByText("Quarantined");
  await openMenu("More actions for Unused trace");
  fireEvent.click(screen.getByRole("menuitem", { name: "Restore" }));
  await waitFor(() => expect(screen.queryByText("Quarantined")).toBeNull());
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => String(command).includes("delete")),
  ).toBe(false);
});

const attachmentCounts = {
  all: 0,
  pictures: 0,
  pdfs: 0,
  reports: 0,
  text: 0,
  archives: 0,
  video: 0,
  quarantined: 0,
};

test("searching from Quarantine keeps its scope and recovery actions", async () => {
  const file = {
    id: "quarantined",
    display_name: "Quarantined report",
    original_filename: "report.log",
    kind: "local_snapshot",
    locator: "quarantined/bytes/report.log",
    size_bytes: 20,
    quarantined: true,
  };
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts")
      return { ...attachmentCounts, quarantined: 1 };
    if (command === "search_attachments") {
      expect(args).toMatchObject({ query: { state: "quarantined" } });
      if (
        args &&
        "query" in args &&
        (args.query as { search: string }).search === "report.log"
      )
        return [
          {
            attachment: file,
            related: false,
            usage: {
              eligible: false,
              legacy_drafts_pending: false,
              protections: [],
            },
          },
        ];
    }
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />, { wrapper: TestReads });
  await openMenu("More library actions");
  fireEvent.click(screen.getByRole("menuitem", { name: /^Quarantine/ }));
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  const search = screen.getByRole("searchbox", { name: "Search files" });
  fireEvent.change(search, { target: { value: "report.log" } });

  await screen.findByRole("button", { name: "Quarantined report" });
  expect(screen.getByRole("button", { name: "Back to Files" })).toBeTruthy();
  await openMenu("More actions for Quarantined report");
  expect(screen.getByRole("menuitem", { name: "Restore" })).toBeTruthy();
});

function mockActionableTrace() {
  const file = {
    id: "actionable",
    display_name: "Actionable trace",
    original_filename: "trace.log",
    kind: "local_snapshot",
    locator: "actionable/bytes/trace.log",
    size_bytes: 20,
  };
  mockFileViewReads(async (command) => {
    if (command === "browse_attachments")
      return [attachmentBrowseFixture(file, "text")];
    if (command === "attachment_preview")
      return {
        attachment: file,
        status: "available",
        media_type: null,
        message: null,
        can_open: true,
        text_excerpt: { text: "Trace", truncated: false },
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    if (command === "record_attachment_open") return "2026-11-28T12:45:00.000Z";
    return bridgeDefault(command);
  });
}

test.each([
  { action: "Open", role: "heading", name: "Actionable trace" },
  { action: "Rename…", role: "textbox", name: "Display name" },
])(
  "a Files row restores focus on Escape and gives $action focus to the preview",
  async ({ action, role, name }) => {
    mockActionableTrace();

    render(<AttachmentLibrary />, { wrapper: TestReads });
    fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
    const fileRow = await screen.findByRole("button", {
      name: "Actionable trace",
    });
    fileRow.focus();
    expect(fileRow.tabIndex).toBe(0);
    expect(
      screen.getByRole("button", { name: "More actions for Actionable trace" })
        .tabIndex,
    ).toBe(-1);

    fireEvent.keyDown(fileRow, { key: "F10", shiftKey: true });
    expect(
      await screen.findByRole("menuitem", { name: "Rename…" }),
    ).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await waitFor(() => expect(document.activeElement).toBe(fileRow));

    fireEvent.contextMenu(fileRow);
    expect(
      await screen.findByRole("menuitem", { name: "Rename…" }),
    ).toBeTruthy();

    vi.useFakeTimers();
    try {
      fireEvent.click(screen.getByRole("menuitem", { name: action }));
      // Radix returns focus on a timer after the menu unmounts.
      await act(() => vi.advanceTimersByTimeAsync(0));
      expect(document.activeElement).toBe(screen.getByRole(role, { name }));
    } finally {
      vi.useRealTimers();
    }
  },
);

test("Files preserves an in-progress rename draft across hide/show and does not restart a finished rename", async () => {
  mockActionableTrace();
  const files = (shown: boolean) => (
    <div hidden={!shown}>
      <Kept shown={shown} asLeft>
        <AttachmentLibrary active={shown} />
      </Kept>
    </div>
  );
  const { rerender } = render(files(true), { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  const row = await screen.findByRole("button", { name: "Actionable trace" });
  fireEvent.contextMenu(row);
  fireEvent.click(await screen.findByRole("menuitem", { name: "Rename…" }));
  const input = await screen.findByRole<HTMLInputElement>("textbox", {
    name: "Display name",
  });
  fireEvent.change(input, { target: { value: "Draft trace name" } });
  expect(input.value).toBe("Draft trace name");

  // Leaving and returning while renaming preserves the mounted input and typed draft.
  rerender(files(false));
  rerender(files(true));
  const afterReturn = await screen.findByRole<HTMLInputElement>("textbox", {
    name: "Display name",
  });
  expect(afterReturn).toBe(input);
  expect(afterReturn.value).toBe("Draft trace name");
  expect(screen.getByRole("button", { name: "Actionable trace" })).toBe(row);

  // Once the rename ends, leaving and returning does not restart it.
  fireEvent.keyDown(afterReturn, { key: "Escape" });
  expect(screen.queryByRole("textbox", { name: "Display name" })).toBeNull();
  rerender(files(false));
  rerender(files(true));
  await screen.findByRole("heading", { name: "Actionable trace" });
  expect(screen.queryByRole("textbox", { name: "Display name" })).toBeNull();
  expect(screen.getByRole("button", { name: "Actionable trace" })).toBe(row);
});

test("a rejected cleanup keeps its review and original request identity for explicit retry", async () => {
  const file = {
    id: "retry",
    display_name: "Trace",
    original_filename: "trace.txt",
    size_bytes: 3,
    kind: "local_snapshot",
    locator: "retry/bytes/trace.txt",
  };
  const close = vi.fn();
  let fail = true;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_cleanup_reviews")
      return [
        {
          attachment: file,
          eligible: true,
          reason: "Unused",
          usage: {
            eligible: true,
            legacy_drafts_pending: false,
            protections: [],
          },
        },
      ];
    if (command === "quarantine_attachment") {
      if (fail) throw new Error("A new draft protects this file");
      return { ...file, quarantined: true };
    }
    throw new Error(`Unexpected ${command}`);
  });
  render(<AttachmentCleanup onClose={close} onChanged={() => {}} />);
  fireEvent.click(
    await screen.findByRole("checkbox", { name: "Select Trace" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Move to quarantine" }));
  await revealFailureDetails();
  expect(screen.getByRole("alert").textContent).toContain(
    "A new draft protects this file",
  );
  expect(close).not.toHaveBeenCalled();
  fail = false;
  fireEvent.click(screen.getByRole("button", { name: "Move to quarantine" }));
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  const requests = vi
    .mocked(invoke)
    .mock.calls.filter(([command]) => command === "quarantine_attachment");
  expect(requests[0]?.[1]).toEqual(requests[1]?.[1]);
});

test("external references with unknown size stay external and are not fetched for thumbnails", async () => {
  mockFileViewReads(async (command) =>
    command === "browse_attachments"
      ? [
          attachmentBrowseFixture(
            {
              id: "native-doc",
              display_name: "Current plan",
              original_filename: "Current plan",
              size_bytes: null,
              kind: "external_reference",
              locator: "drive:connection:native-doc",
            },
            "file",
          ),
        ]
      : bridgeDefault(command),
  );
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Current plan" });
  expect(screen.getByText(/Google Drive/)).toBeTruthy();
  expect(screen.queryByText(/0 B/)).toBeNull();
  expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).toEqual([
    "current_work_attachments",
    "browse_attachments",
  ]);
});

test("library searches core metadata and Type and opens the chosen stable file", async () => {
  const file = {
    id: "stable",
    display_name: "Trace",
    original_filename: "trace.log",
    size_bytes: 9,
    kind: "local_snapshot",
    locator: "stable/bytes/trace.log",
  };
  mockFileViewReads(async (command, args) => {
    if (command === "browse_attachments")
      return [attachmentBrowseFixture(file, "text")];
    if (command === "attachment_stack_page")
      return {
        rows: [attachmentBrowseFixture(file, "text")],
        next_offset: null,
      };
    if (command === "search_files") {
      expect(args).toEqual({
        search: "no match",
        state: "all",
        limit: 50,
        fileType: "text",
      });
      return bridgeDefault(command);
    }
    if (command === "search_attachments")
      return [
        {
          attachment: file,
          related: false,
          usage: {
            eligible: true,
            legacy_drafts_pending: false,
            protections: [],
          },
        },
      ];
    throw new Error(`Unexpected ${command}`);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  fireEvent.click(await screen.findByRole("button", { name: "Trace" }));
  // The file opens in the detail pane beside the list.
  expect(await screen.findByRole("region", { name: "Trace" })).toBeTruthy();
  await openMenu("More library actions");
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Text and logs/ }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
    target: { value: "no match" },
  });
  await screen.findByText("No files match “no match”");
  expect(screen.queryByRole("list", { name: "Files" })).toBeNull();
  // The empty state's Clear search, not the search field's own clear button.
  const empty = screen
    .getByText("No files match “no match”")
    .closest<HTMLElement>('[data-slot="empty-state"]')!;
  fireEvent.click(within(empty).getByRole("button", { name: "Clear search" }));
  expect(await screen.findByRole("button", { name: "Trace" })).toBeTruthy();
});

test("adding files to the library offers storage without an insertion into nowhere", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "search_attachments"
      ? []
      : command === "attachment_workspace_id"
        ? "workspace"
        : 104857600,
  );
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("button", { name: "Add files" }));
  expect(screen.getByRole("dialog", { name: "Add files" })).toBeTruthy();
  expect(screen.queryByRole("radio", { name: "Existing files" })).toBeNull();
  expect(screen.getByRole("button", { name: "Choose files" })).toBeTruthy();
});

test("Recent shows each file once its upload commits, even after the Add files picker closes", async () => {
  vi.stubGlobal("indexedDB", new IDBFactory());
  const file = (name: string) => ({
    id: name,
    display_name: name,
    original_filename: name,
    kind: "local_snapshot",
    locator: `${name}/bytes/${name}`,
    size_bytes: 7,
  });
  const stored: ReturnType<typeof file>[] = [];
  let finishLast: (() => void) | undefined;
  const lastUpload = new Promise<void>((resolve) => {
    finishLast = resolve;
  });
  const browse = vi.fn(() =>
    stored.map((attachment) => attachmentBrowseFixture(attachment, "text")),
  );
  vi.mocked(open).mockResolvedValue(["/tmp/first.txt", "/tmp/last.txt"]);
  mockFileViewReads(async (command, args) => {
    if (command === "browse_attachments") return browse();
    if (command === "begin_attachment_upload") return { kind: "local" };
    if (command === "import_attachment") {
      const last = args && "source" in args && args.source === "/tmp/last.txt";
      if (last) await lastUpload;
      const attachment = file(last ? "last.txt" : "first.txt");
      stored.push(attachment);
      return attachment;
    }
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByText("No files yet");
  const initialReads = browse.mock.calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Add files" }));
  const picker = within(screen.getByRole("dialog", { name: "Add files" }));
  fireEvent.click(picker.getByRole("button", { name: "Choose files" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(
      "import_attachment",
      expect.objectContaining({ source: "/tmp/last.txt" }),
    ),
  );

  fireEvent.click(picker.getByRole("button", { name: "Close" }));
  await screen.findByRole("button", { name: "first.txt" });
  expect(browse).toHaveBeenCalledTimes(initialReads + 1);
  expect(screen.queryByRole("button", { name: "last.txt" })).toBeNull();

  await act(async () => finishLast?.());
  await screen.findByRole("button", { name: "last.txt" });
  expect(browse).toHaveBeenCalledTimes(initialReads + 2);
});

test("the library opens Storage settings from the header menu", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    bridgeDefault(command),
  );
  const settings = vi.fn();
  render(
    <SettingsNavigation.Provider value={settings}>
      <AttachmentLibrary />
    </SettingsNavigation.Provider>,
    { wrapper: TestReads },
  );
  await screen.findByText("No files yet");
  await openMenu("More library actions");
  fireEvent.click(screen.getByRole("menuitem", { name: "Storage settings" }));
  expect(settings).toHaveBeenCalledWith("files");
});

test("usage stays compact in the row without labeling recovery as unused", async () => {
  const file = {
    id: "protected",
    display_name: "Trace",
    original_filename: "trace.log",
    size_bytes: 9,
    kind: "local_snapshot",
    locator: "protected/bytes/trace.log",
  };
  vi.mocked(invoke).mockResolvedValue([
    {
      attachment: file,
      related: false,
      usage: {
        eligible: false,
        legacy_drafts_pending: false,
        protections: [
          {
            kind: "document_body",
            owner: "document",
            ticket_id: null,
            trashed: false,
          },
          {
            kind: "ticket_attachment",
            owner: "ticket",
            ticket_id: "ticket",
            trashed: false,
          },
        ],
      },
    },
    {
      attachment: { ...file, id: "pending", display_name: "Recovery file" },
      related: false,
      usage: { eligible: false, legacy_drafts_pending: true, protections: [] },
    },
  ]);
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  expect(await screen.findByText(/Used in 2/)).toBeTruthy();
  expect(screen.queryByText(/not a direct ticket attachment/)).toBeNull();
  expect(screen.queryByText(/Unused/)).toBeNull();
  expect(screen.getByText(/Kept for recovery/)).toBeTruthy();
});

test("an empty library says so, with no table, paging or Clean up over nothing", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    bridgeDefault(command),
  );
  render(<AttachmentLibrary />, { wrapper: TestReads });
  expect(await screen.findByText("No files yet")).toBeTruthy();
  expect(screen.queryByText(/No files match/)).toBeNull();
  expect(screen.queryByRole("list", { name: "Files" })).toBeNull();
  expect(screen.queryByRole("button", { name: /Show \d+ more/ })).toBeNull();
  expect(screen.getByRole("button", { name: "Search files" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Filters" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: "More library actions" }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: "Add files" })).toBeTruthy();
});

test("typing a search keeps the rows in place until the new answer arrives", async () => {
  const row = (id: string) => ({
    attachment: {
      id,
      display_name: id,
      original_filename: `${id}.txt`,
      size_bytes: 1,
      kind: "local_snapshot",
      locator: `${id}/bytes/${id}.txt`,
    },
    related: false,
    usage: { eligible: true, legacy_drafts_pending: false, protections: [] },
  });
  let answer: (result: unknown) => void = () => {};
  mockFileViewReads(async (command, args) => {
    if (command === "browse_attachments")
      return [row("Trace"), row("Notes")].map(({ attachment }) =>
        attachmentBrowseFixture(attachment, "text"),
      );
    if (command === "search_attachments") return [row("Trace"), row("Notes")];
    if (command === "search_files") {
      expect(args).toEqual({ search: "no", state: "all", limit: 50 });
      return new Promise((done) => {
        answer = done;
      });
    }
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Trace" });
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
    target: { value: "no" },
  });
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("search_files", {
      search: "no",
      state: "all",
      limit: 50,
    }),
  );
  // No blank "Loading files…" between keystrokes: the old rows stay.
  expect(screen.queryByText("Loading files…")).toBeNull();
  expect(screen.getByRole("button", { name: "Trace" })).toBeTruthy();
  answer({
    names: [
      {
        attachment: row("Notes").attachment,
        family: "text",
        home: null,
        used_in: 0,
        legacy_drafts_pending: false,
        pdf_pages: null,
        missing: false,
        opened: false,
        last_opened_at: null,
      },
    ],
    homes: [],
    names_count: 1,
    work_count: 0,
  });
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Trace" })).toBeNull(),
  );
  expect(screen.getByRole("button", { name: "Notes" })).toBeTruthy();
});

test("a damaged upload names itself in the library instead of an unconfirmed result", async () => {
  const id = "65a3bce1-9fda-46ba-8624-d37d2cf26ca4";
  // The exact error the core returns for a malformed recovery record.
  const message = `attachment: damaged upload ${id} (its recovery record is not valid: key must be a string at line 1 column 2). Its files were kept; repair or remove the folder named ${id} in the Workspace's attachments folder, then try again`;
  mockFileViewReads(async (command) => {
    if (command === "browse_attachments" || command === "search_attachments")
      throw { code: "damaged_upload", message };
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't load Recent files");
  expect(alert.textContent).toContain(
    `A damaged upload (ID ${id}) stopped this. Its files were kept; repair or remove its folder in the Workspace's attachments folder, then try again.`,
  );
  expect(alert.textContent).not.toContain("couldn't be confirmed");
  expect(within(alert).getByRole("button", { name: "Retry" })).toBeTruthy();
});
