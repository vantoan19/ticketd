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
import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import {
  bridgeDefault,
  mockFileViewReads,
  registeredFileAvailability,
} from "@/test/bridge-defaults";
import { Visibility } from "@/lib/workspace-reads";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { AttachmentLibrary } from "./AttachmentLibrary";
import { freshFilesPlace } from "./files-place";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

function addedOn(daysAgo: number) {
  const date = new Date();
  date.setDate(date.getDate() - daysAgo);
  date.setHours(12, 0, 0, 0);
  return date;
}

function file(name: string, date: Date, sameHome = false): AttachmentBrowseRow {
  return {
    attachment: {
      id: name,
      display_name: name,
      original_filename: name,
      locator: name,
      kind: "local_snapshot",
      size_bytes: 10,
      added_at: date.toISOString(),
    },
    family: "pdf",
    home: sameHome
      ? {
          kind: "ticket",
          id: "release",
          reference: "T-RELEASE",
          title: "Release evidence",
          status: "Todo",
          plan: null,
        }
      : null,
    used_in: sameHome ? 1 : 0,
    legacy_drafts_pending: false,
    pdf_pages: null,
    missing: false,
    opened: false,
    last_opened_at: null,
  };
}

test("Recent puts same-day files from one home in a stack under local day headings", async () => {
  const weekday = addedOn(2);
  const older = addedOn(12);
  const rows = [
    file("Screenshot 1.pdf", addedOn(0), true),
    ...[2, 3, 4].map((index) => ({
      ...file(`Screenshot ${index}.png`, addedOn(0), true),
      family: "image" as const,
    })),
    file("Older release evidence.pdf", weekday, true),
    file("Manual.pdf", older),
  ];
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_availability")
      return registeredFileAvailability(
        args,
        rows.map(({ attachment }) => attachment.id),
      );
    if (command === "browse_attachments") return rows;
    if (command === "attachment_contact_sheet")
      return rows.filter(({ home }) => home);
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  const today = await screen.findByRole("list", { name: "Today" });
  expect(screen.getByRole("heading", { name: /^Today\s*4$/ })).toBeTruthy();
  const stack = within(today).getByRole("button", {
    name: "Release evidence, 4 files",
  });
  expect(
    within(
      screen.getByRole("list", {
        name: weekday.toLocaleDateString(undefined, { weekday: "long" }),
      }),
    ).getByRole("button", { name: "Older release evidence.pdf" }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Manual.pdf" })).toBeTruthy();
  expect(
    screen.getByRole("heading", {
      name: `${older.toLocaleDateString(undefined, {
        month: "short",
        day: "numeric",
        ...(older.getFullYear() !== new Date().getFullYear()
          ? { year: "numeric" }
          : {}),
      })} 1`,
    }),
  ).toBeTruthy();
  const availabilityRequests = () =>
    vi
      .mocked(invoke)
      .mock.calls.flatMap(([command, args]) =>
        command === "attachment_availability" ? [args] : [],
      );
  const initial = {
    ids: [
      "Screenshot 2.png",
      "Screenshot 3.png",
      "Screenshot 4.png",
      "Older release evidence.pdf",
      "Manual.pdf",
    ],
  };
  await waitFor(() => expect(availabilityRequests()).toEqual([initial]));
  fireEvent.click(stack);
  const tiles = await screen.findByRole("list", {
    name: "Contact sheet files",
  });
  expect(
    within(tiles).getByRole("button", { name: "Older release evidence.pdf" }),
  ).toBeTruthy();
  await waitFor(() => {
    expect(availabilityRequests()).toEqual([
      initial,
      { ids: ["Screenshot 1.pdf"] },
    ]);
  });
  fireEvent.click(
    within(tiles).getByRole("button", { name: "Screenshot 1.pdf" }),
  );
  expect(stack.getAttribute("aria-expanded")).toBe("true");
  expect(
    within(today).getByRole("button", { name: "Screenshot 1.pdf" }),
  ).toHaveProperty("ariaCurrent", "true");
});

async function filesMenu() {
  const trigger = await screen.findByRole("button", {
    name: "More library actions",
  });
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
  return screen.findByRole("menu");
}

async function choose(name: string, option: string | RegExp) {
  const menu = await filesMenu();
  const group = within(menu).getByRole("group", { name });
  fireEvent.click(within(group).getByRole("menuitemradio", { name: option }));
}

test("Recent shows a known page count even for a PDF too large for a still", async () => {
  const large = file("Release report.pdf", addedOn(0));
  large.attachment.id = "large-pdf";
  large.attachment.size_bytes = 16 * 1024 * 1024;
  large.pdf_pages = 25;
  mockFileViewReads(async (command) => {
    if (command === "browse_attachments") return [large];
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", {
    name: "Release report.pdf",
    description: /PDF · 25 pages/,
  });
  expect(invoke).not.toHaveBeenCalledWith("attachment_pdf", expect.anything());
});

test("the Files menu requests each Recent sort", async () => {
  const recent = file("Follow-up plan.pdf", addedOn(0));
  mockFileViewReads(async (command) => {
    if (command === "current_work_attachments")
      return {
        current: 0,
        groups: [],
        finished: 0,
        unused: 1,
        unused_size_bytes: 10,
      };
    if (command === "browse_attachments") return [recent];
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />, { wrapper: TestReads });
  await screen.findByRole("button", { name: /Unused/ });
  for (const [label, sort] of [
    ["Recently opened", "opened"],
    ["Name", "name"],
    ["Largest first", "largest"],
    ["Recently added", "added"],
  ] as const) {
    const firstCall = vi.mocked(invoke).mock.calls.length;
    await choose("Sort by", label);
    await waitFor(() =>
      expect(vi.mocked(invoke).mock.calls.slice(firstCall)).toContainEqual([
        "browse_attachments",
        { fileType: "all", sort, quarantined: false, limit: 50, offset: 0 },
      ]),
    );
  }
});

test("the Files menu counts types and clears its one Type chip", async () => {
  const pdf = file("Report.pdf", addedOn(0));
  const archive = { ...file("Archive.zip", addedOn(0)), family: "archive" };
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts")
      return {
        all: 2,
        pictures: 0,
        pdfs: 1,
        reports: 0,
        text: 0,
        archives: 1,
        video: 0,
        quarantined: 0,
      };
    if (command === "browse_attachments") return [pdf, archive];
    if (
      command === "attachment_stack_page" &&
      args &&
      "fileType" in args &&
      args.fileType === "pdfs"
    )
      return { rows: [pdf], next_offset: null };
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Archive.zip" });
  const menu = await filesMenu();
  const sort = within(menu).getByRole("group", { name: "Sort by" });
  const type = within(menu).getByRole("group", { name: "Type" });
  expect(within(sort).getAllByRole("menuitemradio")).toHaveLength(4);
  expect(within(type).getAllByRole("menuitemradio")).toHaveLength(7);
  expect(
    within(type).getByRole("menuitemradio", {
      name: /^Reports \(HTML\)\s*0$/,
    }),
  ).toBeTruthy();
  fireEvent.click(
    within(type).getByRole("menuitemradio", { name: /^PDFs\s*1$/ }),
  );
  const clear = await screen.findByRole("button", {
    name: "Remove filter PDFs",
  });
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Archive.zip" })).toBeNull(),
  );
  expect(screen.getByRole("button", { name: "Report.pdf" })).toBeTruthy();
  fireEvent.click(clear);
  expect(
    await screen.findByRole("button", { name: "Archive.zip" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Remove filter PDFs" }),
  ).toBeNull();
});

test("Quarantine is reachable from the menu even when it holds the only file", async () => {
  const archived = file("Quarantined.pdf", addedOn(0));
  archived.attachment.quarantined = true;
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts")
      return {
        all: 0,
        pictures: 0,
        pdfs: 0,
        reports: 0,
        text: 0,
        archives: 0,
        video: 0,
        quarantined: 1,
      };
    if (
      command === "browse_attachments" &&
      args &&
      "quarantined" in args &&
      args.quarantined
    )
      return [archived];
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />, { wrapper: TestReads });
  await screen.findByText("No files yet");
  const menu = await filesMenu();
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: /^Quarantine\s*1$/ }),
  );
  expect(
    await screen.findByRole("button", { name: "Quarantined.pdf" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Back to Files" }));
  expect(await screen.findByText("No files yet")).toBeTruthy();
});

test("blank Quarantine search shows its empty state and can clear a specific type", async () => {
  const recent = file("Report.pdf", addedOn(0));
  mockFileViewReads(async (command, args) => {
    if (command === "browse_attachments" && args && "quarantined" in args)
      return args.quarantined ? [] : [recent];
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Report.pdf" });
  fireEvent.click(
    within(await filesMenu()).getByRole("menuitem", { name: /^Quarantine/ }),
  );
  await screen.findByText("Quarantine is empty");

  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  const search = screen.getByRole("searchbox", { name: "Search files" });
  expect(search).toHaveProperty("value", "");
  await screen.findByText("Quarantine is empty");
  expect(screen.queryByRole("button", { name: "Show all types" })).toBeNull();

  fireEvent.keyDown(search, { key: "Escape" });
  await choose("Type", /^PDFs/);
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  await screen.findByText("No files of this type");
  fireEvent.click(screen.getByRole("button", { name: "Show all types" }));
  await screen.findByText("Quarantine is empty");
  expect(
    screen.queryByRole("button", { name: "Remove filter PDFs" }),
  ).toBeNull();
});

test("Quarantine's Recently opened order updates after the navigator releases its hold", async () => {
  const first = file("Previously opened.pdf", addedOn(0));
  const second = file("Open next.pdf", addedOn(1));
  for (const row of [first, second]) row.attachment.quarantined = true;
  first.last_opened_at = addedOn(1).toISOString();
  first.opened = true;
  const openedAt = new Date().toISOString();
  let visited = false;
  const readOpened = vi.fn(() =>
    visited
      ? [{ ...second, opened: true, last_opened_at: openedAt }, first]
      : [first, second],
  );
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts")
      return { ...browseCounts(2), quarantined: 2 };
    if (command === "browse_attachments")
      return args && "sort" in args && args.sort === "opened"
        ? readOpened()
        : [first, second];
    if (command === "attachment_availability")
      return registeredFileAvailability(args, [
        first.attachment.id,
        second.attachment.id,
      ]);
    if (command === "attachment_preview")
      return {
        attachment: second.attachment,
        status: "unsupported",
        home: null,
        message: null,
        media_type: null,
        can_open: false,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    if (command === "record_attachment_open") {
      visited = true;
      return openedAt;
    }
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(
    within(await filesMenu()).getByRole("menuitem", {
      name: /^Quarantine\s*2$/,
    }),
  );
  await choose("Sort by", "Recently opened");
  await waitFor(() => expect(readOpened).toHaveBeenCalledTimes(1));
  const navigator = screen.getByRole("region", { name: "Files" });
  const list = await within(navigator).findByRole("list", {
    name: "Quarantined files",
  });
  const fileOrder = () =>
    within(list)
      .getAllByRole("button", { name: /^(Previously opened|Open next)\.pdf$/ })
      .map((row) => row.getAttribute("aria-label"));

  fireEvent.pointerEnter(navigator);
  fireEvent.click(within(list).getByRole("button", { name: "Open next.pdf" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("record_attachment_open", {
      workspace: "workspace-test",
      id: second.attachment.id,
    }),
  );
  expect(readOpened).toHaveBeenCalledTimes(1);
  expect(fileOrder()).toEqual(["Previously opened.pdf", "Open next.pdf"]);

  fireEvent.pointerLeave(navigator);
  await waitFor(() =>
    expect(fileOrder()).toEqual(["Open next.pdf", "Previously opened.pdf"]),
  );
  expect(readOpened).toHaveBeenCalledTimes(2);
});

test.each([
  { resume: "when Files returns", hoverOnReturn: false },
  { resume: "after the navigator releases its hold", hoverOnReturn: true },
])(
  "Recently opened refreshes $resume after a visit completes while hidden",
  async ({ hoverOnReturn }) => {
    const first = file("Previously opened.pdf", addedOn(0));
    first.opened = true;
    first.last_opened_at = addedOn(1).toISOString();
    const second = file("Open next.pdf", addedOn(1));
    const openedAt = new Date().toISOString();
    let completeVisit!: (time: string) => void;
    const visit = new Promise<string>((resolve) => {
      completeVisit = resolve;
    });
    let visited = false;
    const readOpened = vi.fn(() =>
      visited
        ? [{ ...second, opened: true, last_opened_at: openedAt }, first]
        : [first, second],
    );
    mockFileViewReads(async (command, args) => {
      if (command === "attachment_browse_counts") return browseCounts(2);
      if (command === "browse_attachments")
        return args && "sort" in args && args.sort === "opened"
          ? readOpened()
          : [first, second];
      if (command === "attachment_availability")
        return registeredFileAvailability(args, [
          first.attachment.id,
          second.attachment.id,
        ]);
      if (command === "attachment_preview")
        return {
          attachment: second.attachment,
          status: "unsupported",
          home: null,
          media_type: null,
          message: null,
          can_open: false,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      if (command === "record_attachment_open") return visit;
      return bridgeDefault(command);
    });
    const files = (hidden: boolean) => (
      <Visibility hidden={hidden}>
        <AttachmentLibrary />
      </Visibility>
    );
    const { rerender } = render(files(false), { wrapper: TestReads });
    fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
    await screen.findByRole("button", { name: "Previously opened.pdf" });
    await choose("Sort by", "Recently opened");
    const navigator = screen.getByRole("region", { name: "Files" });
    const list = await within(navigator).findByRole("list", { name: "Files" });
    const row = within(list).getByRole("button", { name: "Open next.pdf" });
    expect(within(row).getByText("Not opened yet")).toBeTruthy();
    fireEvent.click(row);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("record_attachment_open", {
        workspace: "workspace-test",
        id: second.attachment.id,
      }),
    );

    rerender(files(true));
    await act(async () => {
      visited = true;
      completeVisit(openedAt);
    });
    expect(within(row).queryByText("Not opened yet")).toBeNull();
    expect(readOpened).toHaveBeenCalledTimes(1);

    act(() => {
      rerender(files(false));
      if (hoverOnReturn) fireEvent.pointerEnter(navigator);
    });
    if (hoverOnReturn) {
      expect(readOpened).toHaveBeenCalledTimes(1);
      fireEvent.pointerLeave(navigator);
    }
    await waitFor(() => expect(readOpened).toHaveBeenCalledTimes(2));
    await waitFor(() =>
      expect(within(list).getAllByRole("button")[0]).toBe(row),
    );
  },
);

test("a visit refreshes Recently opened after Show more fails", async () => {
  const first = file("Previously opened.pdf", addedOn(0));
  const second = file("Open next.pdf", addedOn(1));
  first.last_opened_at = addedOn(1).toISOString();
  first.opened = true;
  const rest = Array.from({ length: 48 }, (_, index) =>
    file(`Report ${index + 1}.pdf`, addedOn(0)),
  );
  const last = file("Second page.pdf", addedOn(2));
  const openedAt = new Date().toISOString();
  let visited = false;
  let canReadMore = false;
  const offsets: unknown[] = [];
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts") return browseCounts(51);
    if (command === "browse_attachments" && args && "offset" in args) {
      if (!("sort" in args) || args.sort !== "opened") return [first];
      offsets.push(args.offset);
      if (args.offset === 0)
        return visited
          ? [
              { ...second, opened: true, last_opened_at: openedAt },
              first,
              ...rest,
            ]
          : [first, second, ...rest];
      if (!canReadMore) throw new Error("The Workspace is busy");
      return [last];
    }
    if (command === "attachment_availability")
      return registeredFileAvailability(
        args,
        [first, second, ...rest, last].map(({ attachment }) => attachment.id),
      );
    if (command === "attachment_preview")
      return {
        attachment: second.attachment,
        status: "unsupported",
        home: null,
        message: null,
        media_type: null,
        can_open: false,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    if (command === "record_attachment_open") {
      visited = true;
      return openedAt;
    }
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: first.attachment.display_name });
  await choose("Sort by", "Recently opened");
  const navigator = screen.getByRole("region", { name: "Files" });
  const list = await within(navigator).findByRole("list", { name: "Files" });
  const more = await screen.findByRole("button", { name: "Show 1 more files" });
  fireEvent.click(more);
  await screen.findByRole("alert");
  expect(offsets).toEqual([0, 50]);

  fireEvent.pointerEnter(navigator);
  fireEvent.click(within(list).getByRole("button", { name: "Open next.pdf" }));
  await waitFor(() => expect(visited).toBe(true));
  expect(offsets).toEqual([0, 50]);
  canReadMore = true;
  fireEvent.pointerLeave(navigator);
  await waitFor(() => expect(offsets).toHaveLength(3));
  expect(offsets).toEqual([0, 50, 0]);
  await waitFor(() =>
    expect(
      within(list).getAllByRole("button")[0]?.getAttribute("aria-label"),
    ).toBe("Open next.pdf"),
  );
  expect(screen.queryByRole("alert")).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Show 1 more files" }));
  await screen.findByRole("button", { name: "Second page.pdf" });
  expect(offsets).toEqual([0, 50, 0, 50]);
});

test("the cleanup menu omits the inactive Current work count after a change", async () => {
  const signal = fakeChangeSignal();
  let unused = 1;
  mockFileViewReads(async (command) => {
    if (command === "current_work_attachments")
      return {
        current: 0,
        groups: [],
        finished: 0,
        unused,
        unused_size_bytes: 10,
      };
    if (command === "browse_attachments")
      return [file("Evidence.pdf", addedOn(0))];
    return bridgeDefault(command);
  });
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const menu = await filesMenu();
  expect(
    within(menu).getByRole("menuitem", {
      name: /^Clean up unused files…\s*1$/,
    }),
  ).toBeTruthy();
  fireEvent.keyDown(menu, { key: "Escape" });

  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Evidence.pdf" });
  unused = 2;
  await act(async () => signal.change());
  expect(
    within(await filesMenu()).getByRole("menuitem", {
      name: "Clean up unused files…",
    }),
  ).toBeTruthy();
});

test("Recent continues paging when a failed type count is older than the page", async () => {
  const signal = fakeChangeSignal();
  const firstPage = Array.from({ length: 50 }, (_, index) =>
    file(`Report ${index + 1}.pdf`, addedOn(0)),
  );
  let changed = false;
  const readFirst = vi.fn(() => firstPage);
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts") {
      if (changed) throw new Error("The Workspace is busy");
      return browseCounts(50);
    }
    if (command === "browse_attachments" && args && "offset" in args)
      return args.offset === 0
        ? readFirst()
        : [file("New report.pdf", addedOn(0))];
    return bridgeDefault(command);
  });
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Report 1.pdf" });
  changed = true;
  await act(async () => signal.change());
  await screen.findByRole("alert");
  await waitFor(() => expect(readFirst).toHaveBeenCalledTimes(2));
  fireEvent.click(screen.getByRole("button", { name: "Show 50 more files" }));
  await screen.findByRole("button", { name: "New report.pdf" });
});

test.each(["Recent", "Quarantine"] as const)(
  "%s keeps its rows if Show more fails and only requests the next offset",
  async (view) => {
    const quarantined = view === "Quarantine";
    const initial = Array.from({ length: 50 }, (_, index) =>
      file(`Report ${index + 1}.pdf`, addedOn(0)),
    );
    const last = file("Second page.pdf", addedOn(0));
    if (quarantined) {
      for (const row of [...initial, last]) row.attachment.quarantined = true;
    }
    const offsets: number[] = [];
    let canRead = false;
    mockFileViewReads(async (command, args) => {
      if (command === "attachment_browse_counts")
        return { ...browseCounts(51), quarantined: quarantined ? 51 : 0 };
      if (command === "browse_attachments" && args && "offset" in args) {
        const offset = Number(args.offset);
        offsets.push(offset);
        if (offset === 0) return initial;
        if (!canRead) throw new Error("The Workspace is busy");
        return [last];
      }
      return bridgeDefault(command);
    });

    render(
      <TestReads>
        <AttachmentLibrary />
      </TestReads>,
    );
    if (quarantined) {
      const menu = await filesMenu();
      fireEvent.click(
        await within(menu).findByRole("menuitem", {
          name: /^Quarantine\s*51$/,
        }),
      );
    } else {
      fireEvent.click(screen.getByRole("radio", { name: view }));
    }
    await screen.findByRole("button", { name: "Report 1.pdf" });
    fireEvent.click(screen.getByRole("button", { name: "Show 1 more files" }));
    const failure = await screen.findByRole("alert");
    expect(screen.getByRole("button", { name: "Report 1.pdf" })).toBeTruthy();
    expect(offsets).toEqual([0, 50]);

    canRead = true;
    fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
    await screen.findByRole("button", { name: "Second page.pdf" });
    expect(offsets).toEqual([0, 50, 50]);
    expect(screen.queryByRole("alert")).toBeNull();
  },
);

test("Retry for counts reads the first page even after Show more fails", async () => {
  const offsets: number[] = [];
  const first = file("First report.pdf", addedOn(0));
  mockFileViewReads(async (command, args) => {
    if (command === "browse_attachments") {
      const offset = Number(args?.offset);
      offsets.push(offset);
      if (offset) throw new Error("Could not read the next page");
      return {
        rows: [first],
        next_offset: 50,
        counts:
          offsets.length === 1
            ? { Err: "Workspace is busy" }
            : { Ok: browseCounts(51) },
      };
    }
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  const countAlert = await screen.findByRole("alert");
  expect(countAlert.textContent).toContain("type counts");
  fireEvent.click(
    await screen.findByRole("button", { name: "Show 50 more files" }),
  );
  await waitFor(() => expect(screen.getAllByRole("alert")).toHaveLength(2));
  fireEvent.click(within(countAlert).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(offsets.length).toBeGreaterThan(2));
  expect(offsets[2]).toBe(0);
  await waitFor(() => expect(countAlert.isConnected).toBe(false));
});

test("Files waits while the navigator is hovered, then keeps old type counts on a failed refresh", async () => {
  const signal = fakeChangeSignal();
  let count = 4;
  let canRead = true;
  const readCounts = vi.fn(() => {
    if (!canRead) throw new Error("The Workspace is busy");
    return browseCounts(count);
  });
  mockFileViewReads(async (command) => {
    if (command === "attachment_browse_counts") return readCounts();
    if (command === "browse_attachments")
      return [file("Evidence.pdf", addedOn(0))];
    return bridgeDefault(command);
  });
  const user = userEvent.setup();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Evidence.pdf" });
  readCounts.mockClear();

  const navigator = screen.getByRole("region", { name: "Files" });
  fireEvent.pointerEnter(navigator);
  canRead = false;
  await act(async () => signal.change());
  expect(readCounts).not.toHaveBeenCalled();
  fireEvent.pointerLeave(navigator);

  const failure = await within(navigator).findByRole("alert");
  expect(failure.textContent).toContain("type counts");
  let menu = await filesMenu();
  expect(
    within(menu).getByRole("menuitemradio", { name: /^PDFs\s*4$/ }),
  ).toBeTruthy();
  await user.keyboard("{Escape}");

  count = 6;
  canRead = true;
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  menu = await filesMenu();
  expect(
    within(menu).getByRole("menuitemradio", { name: /^PDFs\s*6$/ }),
  ).toBeTruthy();
});

function browseCounts(pdfs: number) {
  return {
    all: pdfs,
    pictures: 0,
    pdfs,
    reports: 0,
    text: 0,
    archives: 0,
    video: 0,
    quarantined: 0,
  };
}

test("Files comes back with the sort it was left on", async () => {
  const stored = new Map<string, unknown>();
  const places = {
    recall: (destination: string, key: string) =>
      stored.get(`${destination}/${key}`),
    remember: (destination: string, key: string, place: unknown) =>
      void stored.set(`${destination}/${key}`, place),
    forget: (destination: string, key: string) =>
      void stored.delete(`${destination}/${key}`),
  } as NonNullable<Parameters<typeof AttachmentLibrary>[0]["places"]>;
  mockFileViewReads(async (command) => {
    if (command === "browse_attachments")
      return [file("Follow-up plan.pdf", addedOn(0))];
    return bridgeDefault(command);
  });

  const first = render(<AttachmentLibrary places={places} />, {
    wrapper: TestReads,
  });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  vi.mocked(invoke).mockClear();
  await choose("Sort by", "Name");
  await waitFor(() =>
    expect(vi.mocked(invoke)).toHaveBeenCalledWith(
      "browse_attachments",
      expect.objectContaining({ sort: "name" }),
    ),
  );
  first.unmount();

  vi.mocked(invoke).mockClear();
  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  await waitFor(() =>
    expect(vi.mocked(invoke)).toHaveBeenCalledWith(
      "browse_attachments",
      expect.objectContaining({ sort: "name" }),
    ),
  );
  expect(vi.mocked(invoke)).not.toHaveBeenCalledWith(
    "browse_attachments",
    expect.objectContaining({ sort: "added" }),
  );
});

test("renaming the open file updates the name its place keeps for Settings' way back", async () => {
  const stored = new Map<string, unknown>();
  const places = {
    recall: (destination: string, key: string) =>
      stored.get(`${destination}/${key}`),
    remember: (destination: string, key: string, place: unknown) =>
      void stored.set(`${destination}/${key}`, place),
    forget: (destination: string, key: string) =>
      void stored.delete(`${destination}/${key}`),
  } as NonNullable<Parameters<typeof AttachmentLibrary>[0]["places"]>;
  const row = file("Old name.pdf", addedOn(0));
  let current = row.attachment;
  mockFileViewReads(async (command, args) => {
    if (command === "browse_attachments") return [row];
    if (command === "rename_attachment") {
      current = { ...current, display_name: "New name.pdf" };
      return current;
    }
    if (command === "attachment_availability")
      return registeredFileAvailability(args, [current.id]);
    if (command === "attachment_preview")
      return {
        attachment: current,
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  fireEvent.click(await screen.findByRole("button", { name: "Old name.pdf" }));
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "More actions" }),
    {
      key: "ArrowDown",
    },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Rename…" }));
  fireEvent.change(
    await screen.findByRole("textbox", { name: "Display name" }),
    { target: { value: "New name.pdf" } },
  );
  fireEvent.click(screen.getByRole("button", { name: "Save name" }));
  await waitFor(() =>
    expect(stored.get("attachments/files")).toMatchObject({
      open: { display_name: "New name.pdf" },
    }),
  );
});

function memoryPlaces() {
  const stored = new Map<string, unknown>();
  const places = {
    recall: (destination: string, key: string) =>
      stored.get(`${destination}/${key}`),
    remember: (destination: string, key: string, place: unknown) =>
      void stored.set(`${destination}/${key}`, place),
    forget: (destination: string, key: string) =>
      void stored.delete(`${destination}/${key}`),
  } as NonNullable<Parameters<typeof AttachmentLibrary>[0]["places"]>;
  return { stored, places };
}

test("Files comes back with the type filter its scroll offset was measured over", async () => {
  const { stored, places } = memoryPlaces();
  const pdf = file("Report.pdf", addedOn(0));
  const archive = file("Archive.zip", addedOn(0));
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts") return browseCounts(1);
    const rows =
      (args as { fileType?: string } | undefined)?.fileType === "pdfs"
        ? [pdf]
        : [pdf, archive];
    if (command === "browse_attachments") return rows;
    if (command === "attachment_stack_page") return { rows, next_offset: null };
    return bridgeDefault(command);
  });

  const first = render(<AttachmentLibrary places={places} />, {
    wrapper: TestReads,
  });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Archive.zip" });
  const menu = await filesMenu();
  fireEvent.click(
    within(within(menu).getByRole("group", { name: "Type" })).getByRole(
      "menuitemradio",
      { name: /^PDFs\s*1$/ },
    ),
  );
  await screen.findByRole("button", { name: "Remove filter PDFs" });
  fireEvent.scroll(document.querySelector(".attachment-list-scroll")!, {
    target: { scrollTop: 120 },
  });
  expect(stored.get("attachments/files")).toMatchObject({
    fileType: "pdfs",
    scroll: 120,
  });
  first.unmount();

  vi.mocked(invoke).mockClear();
  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  await screen.findByRole("button", { name: "Remove filter PDFs" });
  await screen.findByRole("button", { name: "Report.pdf" });
  expect(screen.queryByRole("button", { name: "Archive.zip" })).toBeNull();
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) =>
        ["browse_attachments", "attachment_stack_page"].includes(command),
      )
      .every(([, args]) => (args as { fileType?: string }).fileType === "pdfs"),
  ).toBe(true);
  await waitFor(() =>
    expect(document.querySelector(".attachment-list-scroll")!.scrollTop).toBe(
      120,
    ),
  );
});

test("Files restores Previous and Next preview navigation for a file opened from a filtered stack", async () => {
  const { stored, places } = memoryPlaces();
  const pdfs = [1, 2, 3, 4].map((index) =>
    file(`Shot ${index}.pdf`, addedOn(0), true),
  );
  const archive: AttachmentBrowseRow = {
    ...file("Extra.zip", addedOn(0), true),
    family: "archive",
  };
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts")
      return { ...browseCounts(4), all: 5, archives: 1 };
    if (command === "browse_attachments") {
      return (args as { fileType?: string } | undefined)?.fileType === "pdfs"
        ? pdfs
        : [...pdfs, archive];
    }
    if (command === "attachment_stack_page") {
      const rows =
        (args as { fileType?: string } | undefined)?.fileType === "pdfs"
          ? pdfs
          : [...pdfs, archive];
      return { rows, next_offset: null };
    }
    if (command === "attachment_contact_sheet") {
      const ids = (args as { ids?: string[] } | undefined)?.ids;
      return ids
        ? pdfs.filter((r) => ids.includes(r.attachment.id))
        : [...pdfs, archive];
    }
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      const found = pdfs.find((r) => r.attachment.id === id) ?? pdfs[0]!;
      return {
        attachment: found.attachment,
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    }
    return bridgeDefault(command);
  });

  const first = render(<AttachmentLibrary places={places} />, {
    wrapper: TestReads,
  });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Release evidence, 5 files" });
  const menu = await filesMenu();
  fireEvent.click(
    within(within(menu).getByRole("group", { name: "Type" })).getByRole(
      "menuitemradio",
      { name: /^PDFs\s*4$/ },
    ),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Release evidence, 4 files" }),
  );
  const tiles = await screen.findByRole("list", {
    name: "Contact sheet files",
  });
  fireEvent.click(within(tiles).getByRole("button", { name: "Shot 1.pdf" }));
  await screen.findByRole("button", { name: "Next file" });
  expect(stored.get("attachments/files")).toMatchObject({
    openContactSet: {
      ids: ["Shot 1.pdf", "Shot 2.pdf", "Shot 3.pdf", "Shot 4.pdf"],
    },
  });
  first.unmount();

  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  expect(await screen.findByRole("button", { name: "Next file" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Previous file" })).toBeTruthy();
});

test("Files reloads remembered Recent browse pages on a fresh cache before applying scroll", async () => {
  const { places } = memoryPlaces();
  const page1 = Array.from({ length: 50 }, (_, index) =>
    file(`File-${index + 1}.pdf`, addedOn(0)),
  );
  const page2 = Array.from({ length: 10 }, (_, index) =>
    file(`File-${index + 51}.pdf`, addedOn(2)),
  );
  places.remember("attachments", "files", {
    ...freshFilesPlace,
    view: "recent",
    scroll: 340,
    browsePages: 2,
  });
  let page2Started = false;
  let releasePage2!: () => void;
  const page2Gate = new Promise<void>((resolve) => {
    releasePage2 = resolve;
  });
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts")
      return browseCounts(page1.length + page2.length);
    if (command === "browse_attachments") {
      const { offset = 0 } = (args as { offset?: number } | undefined) ?? {};
      if (offset === 0) return page1;
      page2Started = true;
      await page2Gate;
      return page2;
    }
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  const scroller = document.querySelector(".attachment-list-scroll")!;
  let top = 0;
  const writes: number[] = [];
  Object.defineProperty(scroller, "clientHeight", {
    configurable: true,
    get: () => 200,
  });
  Object.defineProperty(scroller, "scrollHeight", {
    configurable: true,
    get: () => (scroller.textContent?.includes("File-51.pdf") ? 900 : 400),
  });
  Object.defineProperty(scroller, "scrollTop", {
    configurable: true,
    get: () => top,
    set: (value: number) => {
      writes.push(value);
      top = Math.min(value, scroller.scrollHeight - scroller.clientHeight);
    },
  });

  await screen.findByRole("button", { name: "File-50.pdf" });
  await waitFor(() => expect(page2Started).toBe(true));
  expect(writes).toEqual([]);
  expect(scroller.scrollTop).toBe(0);

  releasePage2();
  await screen.findByRole("button", { name: "File-51.pdf" });
  await waitFor(() => expect(scroller.scrollTop).toBe(340));
  expect(writes).toEqual([340]);
});

test("leaving Files while a remembered Recent browse page is still loading keeps browsePages for the next return", async () => {
  const { stored, places } = memoryPlaces();
  const page1 = Array.from({ length: 50 }, (_, index) =>
    file(`Delayed-${index + 1}.pdf`, addedOn(0)),
  );
  const page2 = Array.from({ length: 10 }, (_, index) =>
    file(`Delayed-${index + 51}.pdf`, addedOn(2)),
  );
  places.remember("attachments", "files", {
    ...freshFilesPlace,
    view: "recent",
    scroll: 340,
    browsePages: 2,
  });
  let delayPage2 = true;
  let page2Started = false;
  const pendingPage2: Array<() => void> = [];
  mockFileViewReads(async (command, args) => {
    if (command === "attachment_browse_counts")
      return browseCounts(page1.length + page2.length);
    if (command === "browse_attachments") {
      const { offset = 0 } = (args as { offset?: number } | undefined) ?? {};
      if (offset === 0) return page1;
      page2Started = true;
      if (delayPage2) {
        await new Promise<void>((resolve) => {
          pendingPage2.push(resolve);
        });
      }
      return page2;
    }
    return bridgeDefault(command);
  });

  const first = render(<AttachmentLibrary places={places} />, {
    wrapper: TestReads,
  });
  await waitFor(() => expect(page2Started).toBe(true));
  // Leaving while page 2 is still in flight must NOT drop browsePages from the place.
  expect(stored.get("attachments/files")).toMatchObject({ browsePages: 2 });
  first.unmount();
  pendingPage2.forEach((resolve) => resolve());

  // Returning on a fresh cache still reloads page 2 and restores the scroll offset.
  delayPage2 = false;
  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  await screen.findByRole("button", { name: "Delayed-51.pdf" });
  await waitFor(() =>
    expect(document.querySelector(".attachment-list-scroll")!.scrollTop).toBe(
      340,
    ),
  );
});

test("Files restores focus to the tag group occurrence that opened the file after returning", async () => {
  const { places } = memoryPlaces();
  const tagged: AttachmentBrowseRow = {
    ...file("dual-tag.pdf", addedOn(0)),
    tags: ["alpha", "beta"],
  };
  mockFileViewReads(async (command) => {
    if (command === "attachment_browse_counts") return browseCounts(1);
    if (command === "browse_attachments") return [tagged];
    if (command === "attachment_preview")
      return {
        attachment: tagged.attachment,
        status: "unsupported",
        home: null,
        message: null,
        media_type: "application/pdf",
        can_open: false,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return bridgeDefault(command);
  });

  const first = render(<AttachmentLibrary places={places} />, {
    wrapper: TestReads,
  });
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "dual-tag.pdf" });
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
  const rows = await screen.findAllByRole("button", { name: "dual-tag.pdf" });
  expect(rows).toHaveLength(2);
  // Open from the second tag group ("beta").
  fireEvent.click(rows[1]!);
  await within(screen.getByRole("region", { name: "File preview" })).findByRole(
    "heading",
    { name: "dual-tag.pdf" },
  );
  expect(places.recall("attachments", "files")?.openOpeningRow).toBeTruthy();
  first.unmount();

  // Remount from saved Place and close preview: focus must return to the second occurrence.
  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  const heading = await within(
    await screen.findByRole("region", { name: "File preview" }),
  ).findByRole("heading", { name: "dual-tag.pdf" });
  fireEvent.keyDown(heading, { key: "Escape" });
  await waitFor(() => {
    const restoredRows = screen.getAllByRole("button", {
      name: "dual-tag.pdf",
    });
    expect(restoredRows).toHaveLength(2);
    expect(document.activeElement).toBe(restoredRows[1]);
  });
});

test("Current work and Recent refresh their rows and totals without a standalone count read", async () => {
  const signal = fakeChangeSignal();
  const names = ["Before upload.pdf"];
  vi.mocked(invoke).mockImplementation(async (command) => {
    const rows = names.map((name) => file(name, addedOn(0)));
    const counts = browseCounts(rows.length);
    if (command === "current_work_attachments") {
      return {
        groups: [{ plan: null, files: rows }],
        current: rows.length,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
        counts: { Ok: counts },
      };
    }
    if (command === "browse_attachments")
      return { rows, next_offset: null, counts: { Ok: counts } };
    if (command === "attachment_browse_counts") return counts;
    return bridgeDefault(command);
  });
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );

  await screen.findByRole("button", { name: "Before upload.pdf" });
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_browse_counts",
    expect.anything(),
  );
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("list", { name: "Today" });
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_browse_counts",
    expect.anything(),
  );

  names.push("After upload.pdf");
  await act(async () => signal.change());
  await screen.findByRole("button", { name: "After upload.pdf" });
  expect(
    within(await filesMenu()).getByRole("menuitemradio", {
      name: /^PDFs\s*2$/,
    }),
  ).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_browse_counts",
    expect.anything(),
  );
});
