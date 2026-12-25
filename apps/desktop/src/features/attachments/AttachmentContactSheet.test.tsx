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
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { DocumentNavigation } from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import type {
  AttachmentBrowseRow,
  AttachmentHome,
} from "@/lib/api/attachments";
import { Visibility } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  bridgeDefault,
  mockFileViewReads,
  registeredFileAvailability,
} from "@/test/bridge-defaults";
import { AttachmentContactSheet } from "./AttachmentContactSheet";
import {
  AttachmentLibrary,
  type AttachmentCommands,
} from "./AttachmentLibrary";
import { AttachmentPreview } from "./AttachmentPreview";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string) => path,
}));

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

const ticket: AttachmentHome = {
  kind: "ticket",
  id: "ticket-id",
  reference: "T-KQ12",
  title: "Compare release evidence",
  status: "In review",
  plan: null,
};
const rows = [
  "Before light",
  "After light",
  "Before dark",
  "After dark",
  "Release notes",
].map((name, index): AttachmentBrowseRow => ({
  attachment: {
    id: String(index),
    display_name: name,
    original_filename: index === 4 ? "notes.pdf" : `${index}.png`,
    size_bytes: 1024,
    kind: "local_snapshot",
    locator: `${index}/bytes/${index}.png`,
  },
  family: index === 4 ? "pdf" : "image",
  home: ticket,
  used_in: 1,
  pdf_pages: null,
  missing: false,
  opened: false,
  last_opened_at: null,
  legacy_drafts_pending: false,
}));

function compactCurrentGroup(
  files: AttachmentBrowseRow[],
  source: AttachmentHome,
) {
  return {
    plan: null,
    files: files.length < 4 ? files : files.slice(0, 3),
    stacks:
      files.length < 4
        ? []
        : [
            {
              source,
              members: files.map(({ attachment }) => ({
                id: attachment.id,
                unread: true,
                local: true,
              })),
              newest: null,
              has_tags: files.some(({ tags }) => tags?.length),
            },
          ],
  };
}

function serveFiles(home: AttachmentHome = ticket, compact = false) {
  const homeRows = rows.map((row) => ({ ...row, home }));
  mockFileViewReads(async (command, args) => {
    switch (command) {
      case "current_work_attachments":
        return {
          groups: compact
            ? [compactCurrentGroup(homeRows.slice(0, 4), home)]
            : [{ plan: null, files: homeRows.slice(0, 4).reverse() }],
          current: 4,
          finished: 0,
          unused: 0,
          unused_size_bytes: 0,
        };
      case "search_attachments":
        return [];
      case "search_files": {
        const filter =
          args && "tagFilter" in args
            ? (args.tagFilter as { untagged?: boolean })
            : undefined;
        const matches =
          args && "search" in args && args.search === "release"
            ? homeRows.slice(0, filter?.untagged ? 3 : 4)
            : [];
        return {
          names: [],
          homes: matches.length
            ? [
                {
                  source: {
                    kind: "plan",
                    id: "plan-1",
                    title: "Release checklist",
                  },
                  files: matches,
                },
              ]
            : [],
          names_count: 0,
          work_count: matches.length,
        };
      }
      case "attachment_home_set":
        return homeRows;
      case "attachment_contact_sheet": {
        const members = args && "members" in args ? args.members : null;
        return Array.isArray(members)
          ? homeRows.filter(({ attachment }) => members.includes(attachment.id))
          : homeRows;
      }
      case "attachment_browse_counts":
        return {
          all: 5,
          pictures: 4,
          pdfs: 1,
          reports: 0,
          text: 0,
          archives: 0,
          video: 0,
          quarantined: 0,
        };
      case "attachment_availability":
        return registeredFileAvailability(
          args,
          homeRows.map(({ attachment }) => attachment.id),
        );
      case "record_attachment_open":
        return "2026-11-28T00:00:00.000Z";
      case "attachment_workspace_id":
        return "workspace-id";
      case "attachment_preview": {
        const row = homeRows.find(
          ({ attachment }) => args && "id" in args && attachment.id === args.id,
        );
        if (!row) throw new Error("Unknown file");
        return {
          attachment: row.attachment,
          home: row.home,
          status: "available",
          media_type: "image/png",
          message: null,
          can_open: true,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      }
      default:
        return bridgeDefault(command);
    }
  });
}

test("contact sheet Copy link and Copy file names show visible confirmation", async () => {
  serveFiles();
  const user = userEvent.setup();
  const write = vi.spyOn(navigator.clipboard, "writeText");
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Compare release evidence, 4 files",
    }),
  );
  await screen.findByRole("list", { name: "Contact sheet files" });

  for (const [label, message, value] of [
    ["Copy link", "Copied link", "ticketd://ticket/T-KQ12"],
    [
      "Copy file names",
      "Copied file names",
      rows.map(({ attachment }) => attachment.display_name).join("\n"),
    ],
  ] as const) {
    await user.click(screen.getByRole("button", { name: "More actions" }));
    await user.click(await screen.findByRole("menuitem", { name: label }));
    const confirmation = await screen.findByRole("status", { name: "" });
    expect(confirmation.textContent).toContain(message);
    expect(confirmation.closest(".sr-only")).toBeNull();
    expect(write).toHaveBeenLastCalledWith(value);
  }
});

test("a contact sheet catches up once when shown and keeps its tiles if that read fails", async () => {
  serveFiles();
  const serve = vi.mocked(invoke).getMockImplementation()!;
  const read = vi
    .fn()
    .mockResolvedValueOnce(rows)
    .mockRejectedValueOnce(new Error("The Workspace is busy"))
    .mockResolvedValue(rows.slice(0, 4));
  vi.mocked(invoke).mockImplementation((command, args) =>
    command === "attachment_contact_sheet" ? read() : serve(command, args),
  );
  const signal = fakeChangeSignal();
  const view = (hidden: boolean) => (
    <TestReads signal={signal}>
      <Visibility hidden={hidden}>
        <AttachmentLibrary />
      </Visibility>
    </TestReads>
  );
  const { rerender } = render(view(false));
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Compare release evidence, 4 files",
    }),
  );
  const sheet = screen.getByRole("region", { name: "Contact sheet" });
  await within(sheet).findByRole("button", { name: "Release notes" });
  expect(read).toHaveBeenCalledTimes(1);

  rerender(view(true));
  await act(async () => {
    signal.change();
    signal.change();
  });
  expect(read).toHaveBeenCalledTimes(1);
  rerender(view(false));
  const failure = await within(sheet).findByRole("alert");
  expect(read).toHaveBeenCalledTimes(2);
  expect(
    within(sheet).getByRole("button", { name: "Release notes" }),
  ).toBeTruthy();

  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(within(sheet).queryByRole("alert")).toBeNull());
  expect(
    within(sheet).queryByRole("button", { name: "Release notes" }),
  ).toBeNull();
  expect(read).toHaveBeenCalledTimes(3);
});

test("a stack shows its complete contact sheet in home order and a tile opens its file and stack", async () => {
  serveFiles(ticket, true);
  const openTicket = vi.fn();
  const onCommandsChange =
    vi.fn<(commands: AttachmentCommands | null) => void>();
  render(
    <TicketNavigation.Provider value={openTicket}>
      <AttachmentLibrary onCommandsChange={onCommandsChange} />
    </TicketNavigation.Provider>,
    { wrapper: TestReads },
  );

  const stack = await screen.findByRole("button", {
    name: "Compare release evidence, 4 files",
  });
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_contact_sheet",
    expect.anything(),
  );
  stack.focus();
  await userEvent.setup().keyboard("{Enter}");
  const tiles = await screen.findByRole("list", {
    name: "Contact sheet files",
  });
  expect(stack.getAttribute("aria-expanded")).toBe("false");
  expect(
    within(tiles)
      .getAllByRole("button")
      .map((tile) => tile.getAttribute("aria-label")),
  ).toEqual([
    "Before light",
    "After light",
    "Before dark",
    "After dark",
    "Release notes",
  ]);
  expect(screen.getByText("5 files · 5 KB")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("attachment_contact_sheet", {
    source: { kind: "ticket", id: ticket.id },
  });
  fireEvent.click(screen.getByRole("button", { name: "Open ticket" }));
  expect(openTicket).toHaveBeenCalledWith("T-KQ12");

  fireEvent.click(within(tiles).getByRole("button", { name: "After dark" }));
  expect(
    await screen.findByRole("heading", { name: "After dark" }),
  ).toBeTruthy();
  expect(stack.getAttribute("aria-expanded")).toBe("true");
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "attachment_contact_sheet"),
  ).toHaveLength(1);
  expect(
    screen
      .getByRole("button", { name: "After dark" })
      .getAttribute("aria-current"),
  ).toBe("true");
  const selected = screen.getByRole("button", { name: "After dark" });
  act(() => onCommandsChange.mock.lastCall?.[0]?.back?.());
  expect(document.activeElement).toBe(selected);
  // Search opens a file while Files is already on screen.
  const found = rows.find(
    ({ attachment }) => attachment.display_name === "Before light",
  )!;
  act(() => onCommandsChange.mock.lastCall?.[0]?.show(found.attachment));
  expect(
    await screen.findByRole("heading", { name: "Before light" }),
  ).toBeTruthy();
});

test("the contact sheet keeps the selected ticket when its opening file moves", async () => {
  serveFiles();
  const serve = vi.mocked(invoke).getMockImplementation()!;
  const moved = rows.find(({ attachment }) => attachment.id === "3")!;
  const otherHome = {
    ...ticket,
    id: "another-ticket",
    title: "Another ticket",
    reference: "T-OTHER",
  };
  let remaining = rows.filter((row) => row !== moved);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_contact_sheet") {
      expect(args).toEqual({ source: { kind: "ticket", id: ticket.id } });
      return remaining;
    }
    if (command === "attachment_home_set")
      return [{ ...moved, home: otherHome }];
    return serve(command, args);
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Compare release evidence, 4 files",
    }),
  );
  const sheet = within(screen.getByRole("region", { name: "Contact sheet" }));
  const tiles = await sheet.findByRole("list", { name: "Contact sheet files" });
  expect(
    sheet.getByRole("heading", { name: /Compare release evidence/ }),
  ).toBeTruthy();
  expect(
    within(tiles).queryByRole("button", {
      name: moved.attachment.display_name,
    }),
  ).toBeNull();

  fireEvent.click(sheet.getByRole("button", { name: "Go through all" }));
  const viewer = await screen.findByRole("dialog", { name: "Before light" });
  expect(within(viewer).getByText("1 of 4")).toBeTruthy();
  fireEvent.click(within(viewer).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  remaining = [];
  act(() => signal.change());
  expect(await sheet.findByText("No files in this home")).toBeTruthy();
  expect(
    sheet.getByRole("heading", { name: /Compare release evidence/ }),
  ).toBeTruthy();
});

test("the file crumb opens a contact sheet and Go through all walks its ordered files", async () => {
  serveFiles();
  render(<AttachmentLibrary />, { wrapper: TestReads });

  const stack = await screen.findByRole("button", {
    name: "Compare release evidence, 4 files",
  });
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  fireEvent.click(screen.getByRole("button", { name: "After dark" }));
  const pane = screen.getByRole("region", { name: "File preview" });
  fireEvent.click(await within(pane).findByRole("button", { name: /T-KQ12/ }));
  const go = await screen.findByRole("button", { name: "Go through all" });
  await screen.findByRole("list", { name: "Contact sheet files" });

  go.focus();
  fireEvent.click(go);
  const viewer = await screen.findByRole("dialog", { name: "Before light" });
  expect(within(viewer).getByText("1 of 5")).toBeTruthy();
  fireEvent.keyDown(viewer, { key: "j" });
  expect(
    await within(viewer).findByRole("heading", { name: "After light" }),
  ).toBeTruthy();
  expect(within(viewer).getByText("2 of 5")).toBeTruthy();
  fireEvent.keyDown(viewer, { key: "k" });
  expect(
    await within(viewer).findByRole("heading", { name: "Before light" }),
  ).toBeTruthy();
  fireEvent.click(within(viewer).getByRole("button", { name: "Close" }));
  expect(
    await screen.findByRole("list", { name: "Contact sheet files" }),
  ).toBeTruthy();
  await waitFor(() => expect(document.activeElement).toBe(go));
});

test("the viewer crumb shows the complete Document home and any tile can open in the same viewer", async () => {
  const document: AttachmentHome = {
    kind: "document",
    id: "doc-id",
    title: "Release notes",
    spec: false,
    plan: null,
  };
  serveFiles(document);
  const openDocument = vi.fn();
  const close = vi.fn();
  render(
    <DocumentNavigation.Provider value={openDocument}>
      <AttachmentPreview target={{ id: "1" }} onClose={close} />
    </DocumentNavigation.Provider>,
    { wrapper: TestReads },
  );

  const viewer = await screen.findByRole("dialog", { name: "After light" });
  fireEvent.click(
    await within(viewer).findByRole("button", { name: document.title }),
  );
  const tiles = await within(viewer).findByRole("list", {
    name: "Contact sheet files",
  });
  expect(within(tiles).getAllByRole("button")).toHaveLength(5);
  expect(invoke).toHaveBeenCalledWith("attachment_contact_sheet", {
    source: { kind: "document", id: document.id },
  });
  fireEvent.click(within(tiles).getByRole("button", { name: "Before dark" }));
  expect(
    await within(viewer).findByRole("heading", { name: "Before dark" }),
  ).toBeTruthy();
  expect(within(viewer).getByText("3 of 5")).toBeTruthy();
  expect(close).not.toHaveBeenCalled();

  fireEvent.click(
    await within(viewer).findByRole("button", { name: document.title }),
  );
  fireEvent.click(
    within(viewer).getByRole("button", { name: "Open Document" }),
  );
  expect(openDocument).toHaveBeenCalledWith(document.id);
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
});

function mockNarrowViewport() {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly callback: ResizeObserverCallback) {}
      observe(target: Element) {
        this.callback(
          [
            {
              target,
              contentRect: new DOMRect(0, 0, 360, 640),
              contentBoxSize: [],
              borderBoxSize: [],
              devicePixelContentBoxSize: [],
            },
          ],
          this,
        );
      }
      disconnect() {}
      unobserve() {}
    },
  );
}

test("a narrow contact sheet takes the pane and Back to Files restores its stack focus", async () => {
  mockNarrowViewport();
  serveFiles();
  render(<AttachmentLibrary />, { wrapper: TestReads });

  const stack = await screen.findByRole("button", {
    name: "Compare release evidence, 4 files",
  });
  stack.focus();
  await userEvent.setup().keyboard("{Enter}");
  const sheet = screen.getByRole("region", { name: "Contact sheet" });
  expect(screen.queryByRole("region", { name: "Files" })).toBeNull();
  await within(sheet).findByRole("list", { name: "Contact sheet files" });
  expect(document.activeElement).toBe(
    within(sheet).getByRole("heading", { name: ticket.title }),
  );
  fireEvent.click(within(sheet).getByRole("button", { name: "Back to Files" }));
  expect(screen.queryByRole("region", { name: "Contact sheet" })).toBeNull();
  expect(document.activeElement).toBe(stack);
});

test("Back to Files keeps the original Recent row after visiting tiles beyond the first page", async () => {
  mockNarrowViewport();
  serveFiles();
  const original = rows[0]!;
  const firstPage = [
    original,
    ...Array.from({ length: 49 }, (_, index) => {
      const name = `Other file ${index}.png`;
      return {
        ...original,
        attachment: {
          ...original.attachment,
          id: name,
          display_name: name,
          original_filename: name,
        },
        home: null,
        used_in: 0,
      };
    }),
  ];
  const serve = vi.mocked(invoke).getMockImplementation()!;
  mockFileViewReads(async (command, args) => {
    if (command === "browse_attachments" && args && "offset" in args)
      return args.offset === 0 ? firstPage : rows.slice(1);
    return serve(command, args);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  const row = await screen.findByRole("button", { name: "Before light" });
  expect(screen.queryByRole("button", { name: "Release notes" })).toBeNull();
  fireEvent.click(row);
  for (const name of ["Release notes", "After light"]) {
    const pane = screen.getByRole("region", { name: "File preview" });
    fireEvent.click(
      await within(pane).findByRole("button", { name: /T-KQ12/ }),
    );
    const tiles = await screen.findByRole("list", {
      name: "Contact sheet files",
    });
    fireEvent.click(within(tiles).getByRole("button", { name }));
    await screen.findByRole("heading", { name });
  }

  const preview = screen.getByRole("region", { name: "File preview" });
  fireEvent.click(
    within(preview).getByRole("button", { name: "Back to Files" }),
  );
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Before light" }),
  );
});

test("a filtered Plan stack opens and walks the same files, then returns focus to its row", async () => {
  mockNarrowViewport();
  serveFiles({
    ...ticket,
    plan: { id: "plan-1", name: "Release checklist", archived: false },
  });
  const openPlan = vi.fn();
  render(<AttachmentLibrary onOpenPlan={openPlan} />, { wrapper: TestReads });
  const availabilityRequests = () =>
    vi
      .mocked(invoke)
      .mock.calls.flatMap(([command, args]) =>
        command === "attachment_availability" ? [args] : [],
      );
  await waitFor(() => {
    expect(availabilityRequests()).toEqual([{ ids: ["3", "2", "1"] }]);
  });
  fireEvent.pointerDown(
    await screen.findByRole("button", { name: "More library actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Pictures\s*4$/ }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
    target: { value: "release" },
  });
  const stack = await screen.findByRole("button", {
    name: "Release checklist, 4 files",
  });
  await waitFor(() => {
    expect(availabilityRequests()).toEqual([
      { ids: ["3", "2", "1"] },
      { ids: ["0"] },
    ]);
  });
  fireEvent.click(stack);
  const sheet = screen.getByRole("region", { name: "Contact sheet" });
  const tiles = await within(sheet).findByRole("list", {
    name: "Contact sheet files",
  });
  expect(within(tiles).getAllByRole("button")).toHaveLength(4);
  await act(async () => {});
  expect(availabilityRequests()).toEqual([
    { ids: ["3", "2", "1"] },
    { ids: ["0"] },
  ]);
  expect(invoke).toHaveBeenCalledWith(
    "search_files",
    expect.objectContaining({ fileType: "pictures" }),
  );
  expect(invoke).toHaveBeenCalledWith("attachment_contact_sheet", {
    source: { kind: "plan", id: "plan-1" },
    members: ["0", "1", "2", "3"],
  });
  fireEvent.click(within(sheet).getByRole("button", { name: "Open Plan" }));
  expect(openPlan).toHaveBeenCalledWith("plan-1");

  fireEvent.click(
    within(sheet).getByRole("button", { name: "Go through all" }),
  );
  const viewer = await screen.findByRole("dialog", { name: "Before light" });
  expect(within(viewer).getByText("1 of 4")).toBeTruthy();
  fireEvent.click(within(viewer).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  expect(
    within(tiles).queryByRole("button", { name: "Release notes" }),
  ).toBeNull();
  fireEvent.click(within(tiles).getByRole("button", { name: "Before dark" }));
  const pane = screen.getByRole("region", { name: "File preview" });
  expect(
    await within(pane).findByRole("heading", { name: "Before dark" }),
  ).toBeTruthy();
  fireEvent.click(within(pane).getByRole("button", { name: "Back to Files" }));
  expect(screen.queryByRole("button", { name: "Release notes" })).toBeNull();
  expect(stack.getAttribute("aria-expanded")).toBe("true");
  expect(document.activeElement).toBe(
    within(screen.getByRole("region", { name: "Files" })).getByRole("button", {
      name: "Before dark",
    }),
  );
});

function mockFilterPopupLayout() {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  Element.prototype.scrollIntoView ??= () => {};
}

test("changing filters refreshes an open navigator stack and leaves explicit Home complete", async () => {
  mockFilterPopupLayout();
  serveFiles();
  const serve = vi.mocked(invoke).getMockImplementation()!;
  const tagged = rows.map((row, index) => ({
    ...row,
    tags: index < 4 ? ["release", "review"] : ["release"],
  }));
  let finishMemberRead: (() => void) | undefined;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (
      command === "attachment_contact_sheet" &&
      args &&
      "members" in args &&
      Array.isArray(args.members) &&
      args.members.length === 4 &&
      !args.members.includes("0")
    ) {
      const result = await serve(command, args);
      return new Promise((resolve) => {
        finishMemberRead = () => resolve(result);
      });
    }
    if (command === "ticket_tag_vocabulary") {
      return {
        groups: [],
        tags: ["release", "review"].map((name) => ({
          id: name,
          name,
          group_id: null,
        })),
        read_only: false,
      };
    }
    if (command === "current_work_attachments") {
      const family =
        args && "fileType" in args
          ? args.fileType === "pictures"
            ? "image"
            : args.fileType === "pdfs"
              ? "pdf"
              : null
          : null;
      const filter =
        args && "tagFilter" in args
          ? (args.tagFilter as { tag_ids?: string[] })
          : undefined;
      const files = tagged.filter(
        (row) =>
          (!family || row.family === family) &&
          (filter?.tag_ids?.every((tag) => row.tags.includes(tag)) ?? true),
      );
      return {
        groups: [compactCurrentGroup(files, ticket)],
        current: files.length,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    return serve(command, args);
  });
  const user = userEvent.setup();
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  async function chooseFilter(dimension: string, value: string) {
    await user.click(screen.getByRole("button", { name: "Filters" }));
    const filters = within(
      await screen.findByRole("dialog", { name: "Filters" }),
    );
    const back = filters.queryByRole("button", { name: "All filters" });
    if (back) await user.click(back);
    await user.click(await filters.findByRole("option", { name: dimension }));
    await user.click(await filters.findByRole("option", { name: value }));
    await user.click(filters.getByRole("button", { name: "Done" }));
  }
  const tiles = () =>
    within(screen.getByRole("list", { name: "Contact sheet files" }));

  await user.click(
    await screen.findByRole("button", {
      name: "Compare release evidence, 5 files",
    }),
  );
  await screen.findByRole("list", { name: "Contact sheet files" });
  expect(
    tiles()
      .getAllByRole("button")
      .map((tile) => tile.getAttribute("aria-label")),
  ).toEqual(rows.map(({ attachment }) => attachment.display_name));

  await chooseFilter("File type", "Pictures");
  await screen.findByRole("button", {
    name: "Compare release evidence, 4 files",
  });
  await waitFor(() => expect(tiles().getAllByRole("button")).toHaveLength(4));
  expect(
    tiles()
      .getAllByRole("button")
      .map((tile) => tile.getAttribute("aria-label")),
  ).toEqual(rows.slice(0, 4).map(({ attachment }) => attachment.display_name));
  expect(tiles().queryByRole("button", { name: "Release notes" })).toBeNull();

  await chooseFilter("File type", "All types");
  await waitFor(() => expect(tiles().getAllByRole("button")).toHaveLength(5));
  await chooseFilter("Other tags", "release");
  await user.click(screen.getByRole("button", { name: "Go through all" }));
  const viewer = await screen.findByRole("dialog", { name: "Before light" });
  tagged[0]!.tags = ["review"];
  act(() => signal.change());
  await waitFor(() => expect(finishMemberRead).toBeDefined());
  expect(screen.getByRole("dialog", { name: "Before light" })).toBe(viewer);
  await act(async () => finishMemberRead?.());
  await waitFor(() => expect(viewer.isConnected).toBe(false));
  tagged[0]!.tags = ["release", "review"];
  act(() => signal.change());
  await waitFor(() => expect(tiles().getAllByRole("button")).toHaveLength(5));
  expect(screen.queryByRole("dialog", { name: "Before light" })).toBeNull();

  await chooseFilter("Other tags", "review");
  await waitFor(() => expect(tiles().getAllByRole("button")).toHaveLength(4));

  await chooseFilter("File type", "PDFs");
  await screen.findByText("This stack is no longer in the results");
  expect(
    screen.queryByRole("list", { name: "Contact sheet files" }),
  ).toBeNull();
  await chooseFilter("File type", "All types");
  await waitFor(() => expect(tiles().getAllByRole("button")).toHaveLength(4));

  await user.click(tiles().getByRole("button", { name: "Before light" }));
  const pane = within(screen.getByRole("region", { name: "File preview" }));
  await pane.findByRole("heading", { name: "Before light" });
  expect(await pane.findByText("1 of 4")).toBeTruthy();
  await user.click(
    screen.getByRole("button", { name: "Remove tag filter review" }),
  );
  expect(await pane.findByText("1 of 5")).toBeTruthy();
  expect(pane.getByRole("heading", { name: "Before light" })).toBeTruthy();

  await user.click(await pane.findByRole("button", { name: /T-KQ12/ }));
  await screen.findByRole("list", { name: "Contact sheet files" });
  await chooseFilter("Other tags", "review");
  await screen.findByRole("button", {
    name: "Compare release evidence, 4 files",
  });
  expect(tiles().getAllByRole("button")).toHaveLength(5);
  expect(tiles().getByRole("button", { name: "Release notes" })).toBeTruthy();
});

test("Back focuses the search input when the originating stack is gone", async () => {
  serveFiles();
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  const field = screen.getByRole("searchbox", { name: "Search files" });
  fireEvent.change(field, { target: { value: "release" } });
  const stack = await screen.findByRole("button", {
    name: "Release checklist, 4 files",
  });
  fireEvent.click(stack);
  await screen.findByRole("list", { name: "Contact sheet files" });

  fireEvent.change(field, { target: { value: "new query" } });
  await screen.findByText("No files match “new query”");
  fireEvent.click(
    within(screen.getByRole("region", { name: "Contact sheet" })).getByRole(
      "button",
      { name: "Back to Files" },
    ),
  );
  expect(stack.isConnected).toBe(false);
  expect(document.activeElement).toBe(field);
});

async function searchRelease(user: ReturnType<typeof userEvent.setup>) {
  mockFilterPopupLayout();
  serveFiles();
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await user.click(screen.getByRole("button", { name: "Search files" }));
  await user.type(
    screen.getByRole("searchbox", { name: "Search files" }),
    "release",
  );
  return screen.findByRole("button", { name: "Release checklist, 4 files" });
}

async function filterUntagged(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "Filters" }));
  const filters = within(
    await screen.findByRole("dialog", { name: "Filters" }),
  );
  await user.click(await filters.findByRole("option", { name: "Untagged" }));
  await user.click(filters.getByRole("button", { name: "Done" }));
}

test("a search contact sheet stays open when filtering flattens its stack", async () => {
  const user = userEvent.setup();
  const stack = await searchRelease(user);
  await user.click(stack);
  const sheet = within(screen.getByRole("region", { name: "Contact sheet" }));
  await sheet.findByRole("list", { name: "Contact sheet files" });
  const tiles = () =>
    within(sheet.getByRole("list", { name: "Contact sheet files" }));
  expect(tiles().getAllByRole("button")).toHaveLength(4);

  await filterUntagged(user);
  const work = within(screen.getByRole("list", { name: "Matching work" }));
  await work.findByRole("button", { name: "Before light" });
  expect(stack.isConnected).toBe(false);
  await waitFor(() => expect(tiles().getAllByRole("button")).toHaveLength(3));
  expect(tiles().queryByRole("button", { name: "After dark" })).toBeNull();
  expect(
    sheet.queryByText("This stack is no longer in the results"),
  ).toBeNull();
});

test("a flattened search row previews only the matching files", async () => {
  const user = userEvent.setup();
  await searchRelease(user);
  await filterUntagged(user);
  const work = within(screen.getByRole("list", { name: "Matching work" }));
  await user.click(await work.findByRole("button", { name: "Before light" }));
  const preview = within(screen.getByRole("region", { name: "File preview" }));
  await user.click(
    await preview.findByRole("button", { name: "View full width" }),
  );
  const files = within(await preview.findByRole("group", { name: "File set" }));
  expect(
    files
      .getAllByRole("button")
      .map((button) => button.getAttribute("aria-label")),
  ).toEqual(["Before light", "After light", "Before dark"]);
  await user.click(files.getByRole("button", { name: "Before dark" }));
  expect(await preview.findByText("3 of 3")).toBeTruthy();
});

test("refreshing a contact sheet keeps its scroll while another home opens at the top", () => {
  serveFiles();
  const source = {
    kind: "plan",
    id: "plan-1",
    title: "Release checklist",
  } as const;
  const actions = {
    onRetry: vi.fn(),
    onBrowse: vi.fn(),
    onSelect: vi.fn(),
    onBack: vi.fn(),
  };
  const sheet = (id: string, files: typeof rows) => (
    <AttachmentContactSheet
      source={{ ...source, id }}
      rows={files}
      failure={null}
      backLabel="Back to Files"
      {...actions}
    />
  );
  const view = render(sheet(source.id, rows), { wrapper: TestReads });
  const scroller = () =>
    screen.getByRole("list", { name: "Contact sheet files" }).parentElement!;
  scroller().scrollTop = 240;
  view.rerender(sheet(source.id, rows.slice(1)));
  expect(scroller().scrollTop).toBe(240);
  view.rerender(sheet("plan-2", rows));
  expect(scroller().scrollTop).toBe(0);
});

test("Group by tag shows individual Files, with one count and the selected preview retained", async () => {
  serveFiles();
  const tagged = rows.slice(0, 4).map((row, index) => ({
    ...row,
    tags: index === 0 ? ["screenshot", "review"] : ["screenshot"],
  }));
  const serve = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        groups:
          args && "includeStackMembers" in args && args.includeStackMembers
            ? [{ plan: null, files: tagged }]
            : [compactCurrentGroup(tagged, ticket)],
        current: 4,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    return serve(command, args);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Compare release evidence, 4 files",
    }),
  );
  const tiles = await screen.findByRole("list", {
    name: "Contact sheet files",
  });
  fireEvent.click(within(tiles).getByRole("button", { name: "Before light" }));
  const pane = screen.getByRole("region", { name: "File preview" });
  await within(pane).findByRole("heading", { name: "Before light" });
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "More library actions" }),
    {
      button: 0,
      ctrlKey: false,
    },
  );
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "Group by tag" }),
  );
  const groups = await screen.findByRole("region", {
    name: "Files grouped by tag",
  });
  expect(within(groups).getByRole("status").textContent).toBe("4 files");
  expect(invoke).toHaveBeenCalledWith("current_work_attachments", {
    fileType: "all",
    includeStackMembers: true,
  });
  expect(
    within(groups).getAllByRole("button", { name: "Before light" }),
  ).toHaveLength(2);
  expect(
    groups.querySelectorAll("[data-grouped-list-item][tabindex='0']"),
  ).toHaveLength(1);
  expect(
    within(pane).getByRole("heading", { name: "Before light" }),
  ).toBeTruthy();
  expect(
    within(groups).queryByRole("button", {
      name: "Compare release evidence, 4 files",
    }),
  ).toBeNull();
});
