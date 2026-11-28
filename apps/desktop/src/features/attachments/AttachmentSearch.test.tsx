// @vitest-environment jsdom
import {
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
import { bridgeDefault } from "@/test/bridge-defaults";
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
    vi.mocked(invoke).mockImplementation(async (command, args) => {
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
