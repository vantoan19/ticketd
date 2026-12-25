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
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import {
  bridgeDefault,
  mockFileViewReads,
  registeredFileAvailability,
} from "@/test/bridge-defaults";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

const home = {
  kind: "ticket",
  id: "ticket-1",
  reference: "T-TR1",
  title: "Daily trace review",
  status: "Todo",
  plan: null,
} as const;

function fileRow(
  id: string,
  displayName: string,
  home: AttachmentBrowseRow["home"],
) {
  return {
    attachment: {
      id,
      display_name: displayName,
      original_filename: `${id}.log`,
      size_bytes: 125,
      kind: "local_snapshot",
      locator: `${id}/bytes/${id}.log`,
    },
    family: "text",
    home,
    used_in: Number(Boolean(home)),
    legacy_drafts_pending: false,
    pdf_pages: null,
    missing: false,
    opened: false,
    last_opened_at: null,
  } satisfies AttachmentBrowseRow;
}

test("Files search shows name matches and matching work with file counts", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "search_files")
      return {
        names: [fileRow("trace", "Live trace.log", null)],
        homes: [
          { source: home, files: [fileRow("before", "before.log", home)] },
          {
            source: { kind: "plan", id: "plan-1", title: "Trace rollout" },
            files: [fileRow("review", "review.log", null)],
          },
        ],
        names_count: 1,
        work_count: 2,
      };
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
    target: { value: "trace" },
  });

  const names = await screen.findByRole("heading", { name: "Names 1" });
  const work = screen.getByRole("heading", { name: "In tickets and Plans 2" });
  expect(
    names.compareDocumentPosition(work) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(screen.getByText("3")).toBeTruthy();

  const name = screen.getByRole("button", { name: "Live trace.log" });
  expect(within(name).getByRole("mark").textContent).toBe("trace");
  const ticket = screen.getByRole("button", {
    name: "Daily trace review, 1 file",
  });
  expect(within(ticket).getByRole("mark").textContent).toBe("trace");
  const plan = screen.getByRole("button", { name: "Trace rollout, 1 file" });
  expect(within(plan).getByRole("mark").textContent).toBe("Trace");
  expect(screen.queryByRole("button", { name: "before.log" })).toBeNull();
  fireEvent.keyDown(ticket, { key: "ArrowRight" });
  expect(ticket.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("button", { name: "before.log" })).toBeTruthy();
});

test("a hidden Files page does not search again until it is back", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "search_files"
      ? {
          names: [fileRow("trace", "Live trace.log", null)],
          homes: [],
          names_count: 1,
          work_count: 0,
        }
      : bridgeDefault(command),
  );
  const searches = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(
        ([command, args]) =>
          command === "search_files" &&
          JSON.stringify(args).includes('"trace"'),
      ).length;
  const signal = fakeChangeSignal();
  const files = (active: boolean) => (
    <TestReads signal={signal}>
      <AttachmentLibrary active={active} />
    </TestReads>
  );
  const view = render(files(true));
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
    target: { value: "trace" },
  });
  await screen.findByRole("heading", { name: "Names 1" });
  const asked = searches();

  view.rerender(files(false));
  await act(async () => signal.change());
  await act(async () => signal.change());
  expect(searches()).toBe(asked);

  view.rerender(files(true));
  await waitFor(() => expect(searches()).toBe(asked + 1));
});

test.each([
  { mode: "narrow", width: 360 },
  { mode: "wide", width: 1100 },
])(
  "the Search shortcut from a $mode preview focuses the existing query",
  async ({ mode, width }) => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(private readonly onResize: ResizeObserverCallback) {}
        observe(target: Element) {
          this.onResize(
            [
              {
                target,
                contentRect: new DOMRect(0, 0, width, 640),
                contentBoxSize: [],
                borderBoxSize: [],
                devicePixelContentBoxSize: [],
              },
            ],
            this,
          );
        }
        unobserve() {}
        disconnect() {}
      },
    );
    const match = fileRow("trace", "Live trace.log", null);
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "search_files")
        return { names: [match], homes: [], names_count: 1, work_count: 0 };
      if (command === "attachment_preview")
        return {
          attachment: match.attachment,
          status: "unsupported",
          home: null,
          media_type: null,
          message: null,
          can_open: false,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      return bridgeDefault(command);
    });
    render(<AttachmentLibrary />, { wrapper: TestReads });
    fireEvent.click(screen.getByRole("button", { name: "Search files" }));
    const search = screen.getByRole("searchbox", { name: "Search files" });
    fireEvent.change(search, { target: { value: "trace" } });
    const row = await screen.findByRole("button", { name: "Live trace.log" });
    fireEvent.click(row);
    expect(screen.queryByRole("searchbox")).toBe(
      mode === "narrow" ? null : search,
    );
    const pane = screen.getByRole("region", { name: "File preview" });
    const stage = within(pane).getByRole("group", { name: /Live trace\.log/ });
    stage.focus();
    expect(document.activeElement).toBe(stage);
    fireEvent.keyDown(stage, { key: "/" });

    expect(search).toHaveProperty("value", "trace");
    expect(document.activeElement).toBe(search);
    if (mode === "narrow") {
      fireEvent.click(row);
      fireEvent.click(screen.getByRole("button", { name: "Back to Files" }));
      expect(document.activeElement).toBe(row);
    } else {
      expect(stage.isConnected).toBe(true);
    }
  },
);

test.each([
  {
    name: "a filename search from Quarantine",
    search: "trace.log",
    term: "trace.log",
    state: "quarantined",
  },
  {
    name: "a pasted link from Files",
    search: "<ticketd://attachment/workspace-test/trace>",
    term: "trace",
    state: "all",
  },
])(
  "$name shows and clears the local unread indicator",
  async ({ search, term, state }) => {
    const browseRow = fileRow("trace", "Trace log", null);
    const file = { ...browseRow.attachment, quarantined: true };
    const flatRead = vi.fn();
    mockFileViewReads(async (command, args) => {
      if (command === "attachment_browse_counts")
        return {
          all: 1,
          pictures: 0,
          pdfs: 0,
          reports: 0,
          text: 1,
          archives: 0,
          video: 0,
          quarantined: 1,
        };
      if (command === "browse_attachments")
        return [{ ...browseRow, attachment: file }];
      if (command === "search_attachments") {
        flatRead(args);
        if (
          args &&
          "query" in args &&
          (args.query as { search: string }).search === term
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
              last_opened_at: null,
            },
          ];
      }
      if (command === "attachment_availability")
        return registeredFileAvailability(args, [file.id]);
      if (command === "attachment_preview")
        return {
          attachment: file,
          status: "available",
          media_type: null,
          message: null,
          can_open: true,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      return bridgeDefault(command);
    });
    render(<AttachmentLibrary />, { wrapper: TestReads });
    if (state === "quarantined") {
      fireEvent.pointerDown(
        screen.getByRole("button", {
          name: "More library actions",
        }),
        { button: 0, ctrlKey: false },
      );
      fireEvent.click(
        await screen.findByRole("menuitem", { name: /^Quarantine/ }),
      );
      await screen.findByRole("button", {
        name: file.display_name,
        description: /Not opened yet/,
      });
    }
    fireEvent.click(screen.getByRole("button", { name: "Search files" }));
    fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
      target: { value: search },
    });

    const row = await screen.findByRole("button", {
      name: file.display_name,
      description: /Not opened yet/,
    });
    expect(flatRead).toHaveBeenLastCalledWith({
      query: { search: term, state, ticket: null, offset: 0, limit: 50 },
    });
    const reads = flatRead.mock.calls.length;
    fireEvent.click(row);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("record_attachment_open", {
        workspace: "workspace-test",
        id: file.id,
      });
      expect(within(row).queryByText("Not opened yet")).toBeNull();
    });
    expect(screen.getByRole("button", { name: file.display_name })).toBe(row);
    expect(flatRead).toHaveBeenCalledTimes(reads);
  },
);

// jsdom has no layout, so the file list's height is its rows' and its offset
// is clamped to it, as a browser's is. A clamped offset also fires a scroll.
function modelListLayout(rowHeight = 100, viewport = 300) {
  const inList = (element: Element) =>
    element.classList.contains("attachment-list-scroll");
  const base = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTop")!;
  const offsets = new WeakMap<Element, number>();
  const height = (element: Element) =>
    element.querySelectorAll("li").length * rowHeight;
  Object.defineProperty(HTMLElement.prototype, "scrollTop", {
    configurable: true,
    get(this: HTMLElement) {
      return inList(this) ? (offsets.get(this) ?? 0) : base.get!.call(this);
    },
    set(this: HTMLElement, value: number) {
      if (!inList(this)) return base.set!.call(this, value);
      const clamped = Math.max(0, Math.min(value, height(this) - viewport));
      if (clamped !== (offsets.get(this) ?? 0)) {
        offsets.set(this, clamped);
        this.dispatchEvent(new Event("scroll"));
      }
    },
  });
  Object.defineProperty(HTMLElement.prototype, "scrollHeight", {
    configurable: true,
    get(this: HTMLElement) {
      return inList(this) ? height(this) : 0;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get(this: HTMLElement) {
      return inList(this) ? viewport : 0;
    },
  });
}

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

const NAME_MATCHES = 120;

/** `search_files` answers up to `answers()` of 120 name matches. */
function answerNameSearch(answers: () => number) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command !== "search_files") return bridgeDefault(command);
    const { limit } = args as { limit: number };
    return {
      names: Array.from(
        { length: Math.min(limit, answers(), NAME_MATCHES) },
        (_, index) => fileRow(`f${index}`, `trace-${index}.log`, null),
      ),
      homes: [],
      names_count: NAME_MATCHES,
      work_count: 0,
    };
  });
}

const savedSearch = {
  view: "current",
  searching: true,
  search: "trace",
  open: null,
  sort: "added",
  fileType: "all",
  groupedByTag: false,
  quarantined: false,
  limit: 100,
  scroll: 6000,
} as const;

function listScroll() {
  return document.querySelector<HTMLElement>(".attachment-list-scroll")!;
}

test("a Files search comes back with the pages and offset it was left on", async () => {
  modelListLayout();
  answerNameSearch(() => Infinity);
  const { stored, places } = memoryPlaces();
  const first = render(<AttachmentLibrary places={places} />, {
    wrapper: TestReads,
  });
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
    target: { value: "trace" },
  });
  fireEvent.click(
    await screen.findByRole("button", { name: "Show 50 more files" }),
  );
  await waitFor(() =>
    expect(listScroll().querySelectorAll("li")).toHaveLength(100),
  );
  listScroll().scrollTop = 6000;
  expect(stored.get("attachments/files")).toMatchObject({
    limit: 100,
    scroll: 6000,
  });
  first.unmount();

  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  await waitFor(() => expect(listScroll().scrollTop).toBe(6000));
  expect(stored.get("attachments/files")).toMatchObject({ scroll: 6000 });
});

test("a Files search that answers short waits for its rows before it scrolls back", async () => {
  modelListLayout();
  let answers = 50;
  answerNameSearch(() => answers);
  const { stored, places } = memoryPlaces();
  places.remember("attachments", "files", savedSearch);

  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  await screen.findByRole("button", { name: "Show 50 more files" });
  // Page one cannot reach 6000, so the saved offset is neither applied nor
  // overwritten by a clamped one.
  expect(listScroll().scrollTop).toBe(0);
  expect(stored.get("attachments/files")).toMatchObject({ scroll: 6000 });

  answers = NAME_MATCHES;
  fireEvent.click(screen.getByRole("button", { name: "Show 50 more files" }));
  await waitFor(() => expect(listScroll().scrollTop).toBe(6000));
  expect(stored.get("attachments/files")).toMatchObject({ scroll: 6000 });
});

test("a clamped Files scroll restore when no more rows exist does not overwrite the saved offset", async () => {
  modelListLayout();
  // Only 10 rows exist now (max scroll 700), while the saved offset is 6000.
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command !== "search_files") return bridgeDefault(command);
    return {
      names: Array.from({ length: 10 }, (_, index) =>
        fileRow(`f${index}`, `trace-${index}.log`, null),
      ),
      homes: [],
      names_count: 10,
      work_count: 0,
    };
  });
  const { stored, places } = memoryPlaces();
  places.remember("attachments", "files", savedSearch);

  render(<AttachmentLibrary places={places} />, { wrapper: TestReads });
  await screen.findByRole("button", { name: "trace-0.log" });
  expect(listScroll().scrollTop).toBe(700);
  expect(stored.get("attachments/files")).toMatchObject({ scroll: 6000 });
});
